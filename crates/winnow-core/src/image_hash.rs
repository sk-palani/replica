//! Perceptual image hashing with EXIF orientation.
//!
//! Fingerprints are DoubleGradient + Mean over a **center crop** (not the full
//! frame), so shared UI chrome on screenshots does not dominate. Distance is
//! `max(dg, mean)` — both must agree.
//!
//! Decode path (ARCHITECTURE §4): prefer an EXIF JPEG thumb ≥ 160 px, otherwise
//! full decode → center crop → shrink to ≤ 256 px. The hasher only needs 8×8.
//! Match confirm also gates on original WxH scale/aspect per [`SimilarityTier`].

use std::fs::File;
use std::io::BufReader;
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use image::imageops::FilterType;
use image::{DynamicImage, ImageError, ImageReader};
use image_hasher::{HashAlg, HasherConfig, ImageHash};
use rayon::prelude::*;
use thiserror::Error;

use crate::bktree::{hamming, SimilarityTier};

/// Longest edge fed into the hasher. Far above 8×8; keeps resize cheap.
const HASH_INPUT_MAX: u32 = 256;
/// Minimum short edge for an EXIF thumbnail to be usable (ARCHITECTURE §4).
const EXIF_THUMB_MIN: u32 = 160;
// DECISION: 80% centre crop — separates same-chrome screenshots; colour grades stay ≤ 5.
const CENTER_CROP_FRAC: f32 = 0.80;

#[derive(Debug, Error)]
pub enum ImageHashError {
    #[error("not an image or unsupported format")]
    Unsupported,
    #[error("decode failed: {0}")]
    Decode(#[from] ImageError),
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
}

/// One hashed image ready for BK-tree clustering.
#[derive(Debug, Clone)]
pub struct HashedImage {
    pub path: std::path::PathBuf,
    /// DoubleGradient (primary) fingerprint.
    pub dhash: u64,
    /// Mean hash used to confirm candidates from the BK-tree.
    pub mean_hash: u64,
    pub width: u32,
    pub height: u32,
    pub size: u64,
}

/// True for common photo extensions Winnow supports in Similar mode.
pub fn is_image_path(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        matches!(
            e.to_ascii_lowercase().as_str(),
            "jpg" | "jpeg" | "png" | "webp" | "tif" | "tiff" | "gif"
        )
    })
}

/// Decode (cheap when possible), orient, shrink, and fingerprint.
pub fn hash_image(path: &Path) -> Result<HashedImage, ImageHashError> {
    if !is_image_path(path) {
        return Err(ImageHashError::Unsupported);
    }
    let size = std::fs::metadata(path)?.len();
    let (img, width, height) = load_for_hash(path)?;

    // DECISION: Dual hash over center crop; distance = max(dg, mean).
    let dhash = fingerprint(&img, HashAlg::DoubleGradient);
    let mean_hash = fingerprint(&img, HashAlg::Mean);

    Ok(HashedImage {
        path: path.to_path_buf(),
        dhash,
        mean_hash,
        width,
        height,
        size,
    })
}

/// Hash many images in parallel. `on_progress(done, total, path)` runs on the
/// calling thread via a side channel so the UI can stream updates.
pub fn hash_images_parallel(
    paths: &[std::path::PathBuf],
    mut on_progress: impl FnMut(u64, u64, &Path) + Send,
) -> Vec<HashedImage> {
    let total = paths.len() as u64;
    if total == 0 {
        return Vec::new();
    }
    let done = AtomicU64::new(0);
    let (progress_tx, progress_rx) = std::sync::mpsc::sync_channel::<(u64, std::path::PathBuf)>(64);

    let images = std::thread::scope(|scope| {
        let progress_tx = progress_tx;
        let worker = scope.spawn(move || {
            paths
                .par_iter()
                .filter_map(|path| {
                    let result = hash_image(path).ok();
                    let n = done.fetch_add(1, Ordering::Relaxed) + 1;
                    // Throttle progress; always report completion.
                    if n == total || n % 4 == 0 || n <= 4 {
                        let _ = progress_tx.send((n, path.clone()));
                    }
                    result
                })
                .collect::<Vec<_>>()
        });
        while let Ok((n, path)) = progress_rx.recv() {
            on_progress(n, total, &path);
        }
        worker.join().unwrap_or_default()
    });
    if let Some(last) = paths.last() {
        on_progress(total, total, last);
    }
    images
}

/// Load a small, oriented image for hashing, plus original pixel size.
fn load_for_hash(path: &Path) -> Result<(DynamicImage, u32, u32), ImageHashError> {
    let (orig_w, orig_h) = ImageReader::open(path)?
        .with_guessed_format()?
        .into_dimensions()
        .unwrap_or((0, 0));

    if let Some(thumb) = try_exif_jpeg_thumbnail(path) {
        if thumb.width().min(thumb.height()) >= EXIF_THUMB_MIN {
            let oriented = orient_with_exif(path, thumb);
            let (w, h) = if orig_w > 0 && orig_h > 0 {
                (orig_w, orig_h)
            } else {
                (oriented.width(), oriented.height())
            };
            return Ok((shrink_for_hash(oriented), w, h));
        }
    }

    let mut img = image::open(path)?;
    let width = if orig_w > 0 { orig_w } else { img.width() };
    let height = if orig_h > 0 { orig_h } else { img.height() };
    img = orient_with_exif(path, img);
    Ok((shrink_for_hash(img), width, height))
}

fn shrink_for_hash(img: DynamicImage) -> DynamicImage {
    let cropped = center_crop(img, CENTER_CROP_FRAC);
    if cropped.width() <= HASH_INPUT_MAX && cropped.height() <= HASH_INPUT_MAX {
        cropped
    } else {
        // `thumbnail` preserves aspect and is faster than a full Triangle resize
        // when dropping from multi‑megapixel to a few hundred pixels.
        cropped.thumbnail(HASH_INPUT_MAX, HASH_INPUT_MAX)
    }
}

fn center_crop(img: DynamicImage, frac: f32) -> DynamicImage {
    let frac = frac.clamp(0.5, 1.0);
    if (frac - 1.0).abs() < f32::EPSILON {
        return img;
    }
    let w = img.width();
    let h = img.height();
    let cw = ((w as f32) * frac).round().max(1.0) as u32;
    let ch = ((h as f32) * frac).round().max(1.0) as u32;
    let x = w.saturating_sub(cw) / 2;
    let y = h.saturating_sub(ch) / 2;
    img.crop_imm(x, y, cw.min(w - x), ch.min(h - y))
}

fn fingerprint(img: &DynamicImage, alg: HashAlg) -> u64 {
    let hasher = HasherConfig::with_bytes_type::<[u8; 8]>()
        .hash_size(8, 8)
        .hash_alg(alg)
        .resize_filter(FilterType::Triangle)
        .to_hasher();
    let hash: ImageHash<[u8; 8]> = hasher.hash_image(img);
    let bytes = hash.as_bytes();
    let mut out = 0u64;
    for (i, b) in bytes.iter().take(8).enumerate() {
        out |= u64::from(*b) << (8 * (7 - i));
    }
    out
}

/// Embedded JPEG thumbnail from EXIF, if present (ARCHITECTURE: thumb ≥ 160 px).
fn try_exif_jpeg_thumbnail(path: &Path) -> Option<DynamicImage> {
    let file = File::open(path).ok()?;
    let mut reader = BufReader::new(file);
    let exif = exif::Reader::new().read_from_container(&mut reader).ok()?;
    let offset = exif
        .get_field(exif::Tag::JPEGInterchangeFormat, exif::In::THUMBNAIL)?
        .value
        .get_uint(0)? as usize;
    let len = exif
        .get_field(exif::Tag::JPEGInterchangeFormatLength, exif::In::THUMBNAIL)?
        .value
        .get_uint(0)? as usize;
    let buf = exif.buf();
    let end = offset.checked_add(len)?;
    if end > buf.len() || len == 0 {
        return None;
    }
    image::load_from_memory(&buf[offset..end]).ok()
}

fn orient_with_exif(path: &Path, img: DynamicImage) -> DynamicImage {
    let Ok(file) = File::open(path) else {
        return img;
    };
    let mut reader = BufReader::new(file);
    let Ok(exif) = exif::Reader::new().read_from_container(&mut reader) else {
        return img;
    };
    let Some(field) = exif.get_field(exif::Tag::Orientation, exif::In::PRIMARY) else {
        return img;
    };
    let orientation = match field.value.get_uint(0) {
        Some(v) => v,
        None => return img,
    };
    // Values follow JEITA CP-3451.
    match orientation {
        2 => img.fliph(),
        3 => img.rotate180(),
        4 => img.flipv(),
        5 => img.rotate90().fliph(),
        6 => img.rotate90(),
        7 => img.rotate270().fliph(),
        8 => img.rotate270(),
        _ => img,
    }
}

/// Strict Hamming distance: max of DoubleGradient and Mean (both must agree).
pub fn distance(a: &HashedImage, b: &HashedImage) -> u32 {
    hamming(a.dhash, b.dhash).max(hamming(a.mean_hash, b.mean_hash))
}

/// Per-tier limits on longest-edge scale and aspect skew (anti false-positive).
///
/// DECISION: Gate by stored pixel size, not re-hash size — slider regroup stays
/// instant while tight tiers reject large resize / aspect mismatches.
fn tier_dimension_limits(tier: SimilarityTier) -> (f64, f64) {
    match tier {
        // DECISION: Identical allows a large resize (same framing) so a thumbnail
        // and a full export of the same picture match. Aspect stays tight so a
        // different crop is not "only size or colour".
        SimilarityTier::Identical => (32.0, 1.05),
        SimilarityTier::NearlyIdentical => (1.35, 1.08),
        SimilarityTier::VerySimilar => (2.5, 1.15),
        SimilarityTier::Similar => (4.0, 1.25),
        SimilarityTier::LooselySimilar => (8.0, 1.40),
    }
}

/// True when resolution scale and aspect ratio fit the similarity tier.
pub fn dimensions_compatible(a: &HashedImage, b: &HashedImage, tier: SimilarityTier) -> bool {
    let aw = f64::from(a.width.max(1));
    let ah = f64::from(a.height.max(1));
    let bw = f64::from(b.width.max(1));
    let bh = f64::from(b.height.max(1));

    let aspect_a = aw / ah;
    let aspect_b = bw / bh;
    let aspect_skew = aspect_a.max(aspect_b) / aspect_a.min(aspect_b);

    let long_a = aw.max(ah);
    let long_b = bw.max(bh);
    let scale = long_a.max(long_b) / long_a.min(long_b);

    let (max_scale, max_aspect) = tier_dimension_limits(tier);
    scale <= max_scale && aspect_skew <= max_aspect
}

/// True when fingerprints are within `radius` and dimensions fit that tier.
///
/// A pair that already qualifies as [`SimilarityTier::Identical`] stays grouped
/// at every looser stop. Those stops have tighter scale caps, and dropping a
/// resized copy when the slider moves right would hide a match the user already saw.
pub fn within_radius(a: &HashedImage, b: &HashedImage, radius: u32) -> bool {
    let d = distance(a, b);
    if d > radius {
        return false;
    }
    let tier = SimilarityTier::from_radius(radius);
    if dimensions_compatible(a, b, tier) {
        return true;
    }
    d <= SimilarityTier::Identical.radius()
        && dimensions_compatible(a, b, SimilarityTier::Identical)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgb, RgbImage};
    use tempfile::tempdir;

    fn write_stripes(path: &Path, horizontal: bool) {
        let img = RgbImage::from_fn(64, 64, |x, y| {
            let on = if horizontal { y % 8 < 4 } else { x % 8 < 4 };
            if on {
                Rgb([20, 80, 180])
            } else {
                Rgb([220, 220, 40])
            }
        });
        img.save(path).unwrap();
    }

    #[test]
    fn identical_pngs_hash_equal() {
        let dir = tempdir().unwrap();
        let a = dir.path().join("a.png");
        let b = dir.path().join("b.png");
        write_stripes(&a, true);
        write_stripes(&b, true);
        let ha = hash_image(&a).unwrap();
        let hb = hash_image(&b).unwrap();
        assert_eq!(ha.dhash, hb.dhash);
        assert_eq!(ha.mean_hash, hb.mean_hash);
        assert_eq!(distance(&ha, &hb), 0);
    }

    #[test]
    fn different_images_are_far() {
        let dir = tempdir().unwrap();
        let a = dir.path().join("h.png");
        let b = dir.path().join("v.png");
        // Edge hashes — solid colours all collide at 0.
        write_stripes(&a, true);
        write_stripes(&b, false);
        let ha = hash_image(&a).unwrap();
        let hb = hash_image(&b).unwrap();
        assert!(distance(&ha, &hb) > 5, "dist={}", distance(&ha, &hb));
    }

    #[test]
    fn colour_grade_stays_near() {
        let dir = tempdir().unwrap();
        let a = dir.path().join("orig.png");
        let b = dir.path().join("graded.png");
        // Structured scene (not flat) so gradients exist.
        let orig = RgbImage::from_fn(128, 96, |x, y| {
            let band = ((x / 16) + (y / 12)) % 3;
            match band {
                0 => Rgb([40, 120, 200]),
                1 => Rgb([220, 180, 40]),
                _ => Rgb([30, 30, 35]),
            }
        });
        orig.save(&a).unwrap();
        // Mild grade: darker + cooler — closer to a real colour-correct pass.
        let graded = RgbImage::from_fn(128, 96, |x, y| {
            let p = orig.get_pixel(x, y).0;
            let r = ((u16::from(p[0]) * 5) / 6) as u8;
            let g = ((u16::from(p[1]) * 4) / 5) as u8;
            let bl = ((u16::from(p[2]) * 3) / 4) as u8;
            Rgb([r, g, bl])
        });
        graded.save(&b).unwrap();
        let ha = hash_image(&a).unwrap();
        let hb = hash_image(&b).unwrap();
        let d = distance(&ha, &hb);
        assert!(
            d <= crate::bktree::SimilarityTier::VerySimilar.radius(),
            "colour-grade pair should be ≤ Very similar, got {d}"
        );
        assert!(
            within_radius(
                &ha,
                &hb,
                crate::bktree::SimilarityTier::VerySimilar.radius()
            ),
            "dual-hash confirm should accept colour-grade pair (dg={d}, mean={})",
            hamming(ha.mean_hash, hb.mean_hash)
        );
    }

    #[test]
    fn large_image_still_hashes() {
        let dir = tempdir().unwrap();
        let p = dir.path().join("big.png");
        RgbImage::from_fn(800, 600, |x, y| {
            if (x / 40 + y / 30) % 2 == 0 {
                Rgb([10, 100, 200])
            } else {
                Rgb([200, 180, 20])
            }
        })
        .save(&p)
        .unwrap();
        let h = hash_image(&p).unwrap();
        assert_eq!(h.width, 800);
        assert_eq!(h.height, 600);
        assert_ne!(h.dhash, 0);
    }

    #[test]
    fn shared_chrome_different_content_stays_apart() {
        let dir = tempdir().unwrap();
        let a = dir.path().join("page_a.png");
        let b = dir.path().join("page_b.png");
        // Identical “chrome” border, different centre content — like two product pages.
        let chrome = Rgb([40, 40, 45]);
        let make = |path: &Path, center: Rgb<u8>| {
            RgbImage::from_fn(320, 240, |x, y| {
                let border = x < 40 || x >= 280 || y < 30 || y >= 210;
                if border {
                    chrome
                } else if ((x / 20) + (y / 15)) % 2 == 0 {
                    center
                } else {
                    Rgb([center[0] / 2, center[1] / 2, center[2] / 2])
                }
            })
            .save(path)
            .unwrap();
        };
        make(&a, Rgb([20, 20, 20]));
        make(&b, Rgb([240, 240, 240]));
        let ha = hash_image(&a).unwrap();
        let hb = hash_image(&b).unwrap();
        let d = distance(&ha, &hb);
        assert!(
            d > crate::bktree::SimilarityTier::VerySimilar.radius(),
            "same-chrome different content should not be Very similar, got {d}"
        );
    }

    #[test]
    fn skips_non_images() {
        let dir = tempdir().unwrap();
        let p = dir.path().join("note.txt");
        std::fs::write(&p, b"hello").unwrap();
        assert!(matches!(hash_image(&p), Err(ImageHashError::Unsupported)));
    }

    fn write_bands(path: &Path, w: u32, h: u32) {
        RgbImage::from_fn(w, h, |x, y| {
            let band = ((x * 8 / w) + (y * 6 / h)) % 3;
            match band {
                0 => Rgb([40, 120, 200]),
                1 => Rgb([220, 180, 40]),
                _ => Rgb([30, 30, 35]),
            }
        })
        .save(path)
        .unwrap();
    }

    #[test]
    fn large_resize_rejected_at_nearly_identical_accepted_when_looser() {
        let dir = tempdir().unwrap();
        let small = dir.path().join("small.png");
        let large = dir.path().join("large.png");
        // Longest-edge scale ≈ 200/128 = 1.56 — above Nearly identical (1.35),
        // under Very similar (2.5).
        write_bands(&small, 128, 96);
        write_bands(&large, 200, 150);
        let ha = hash_image(&small).unwrap();
        let hb = hash_image(&large).unwrap();
        assert_eq!(ha.width, 128);
        assert_eq!(hb.width, 200);
        assert!(
            distance(&ha, &hb) <= SimilarityTier::NearlyIdentical.radius(),
            "same scene should be near in Hamming, got {}",
            distance(&ha, &hb)
        );
        assert!(
            !within_radius(&ha, &hb, SimilarityTier::NearlyIdentical.radius()),
            "Nearly identical must reject ~1.56× resize"
        );
        assert!(
            within_radius(&ha, &hb, SimilarityTier::VerySimilar.radius()),
            "Very similar should still accept moderate resize"
        );
    }

    #[test]
    fn wild_aspect_rejected_at_tight_tiers() {
        let dir = tempdir().unwrap();
        let square = dir.path().join("square.png");
        let wide = dir.path().join("wide.png");
        write_bands(&square, 160, 160);
        write_bands(&wide, 320, 100);
        let ha = hash_image(&square).unwrap();
        let hb = hash_image(&wide).unwrap();
        assert!(!dimensions_compatible(
            &ha,
            &hb,
            SimilarityTier::NearlyIdentical
        ));
        assert!(!dimensions_compatible(
            &ha,
            &hb,
            SimilarityTier::VerySimilar
        ));
        // Loosely similar allows up to 1.40 aspect skew; 320/100 vs 1.0 is ~3.2 — reject.
        assert!(!dimensions_compatible(
            &ha,
            &hb,
            SimilarityTier::LooselySimilar
        ));
    }

    fn scene(w: u32, h: u32) -> RgbImage {
        RgbImage::from_fn(w, h, |x, y| {
            let band = ((x * 8 / w) + (y * 6 / h)) % 3;
            match band {
                0 => Rgb([40, 120, 200]),
                1 => Rgb([220, 180, 40]),
                _ => Rgb([30, 30, 35]),
            }
        })
    }

    #[test]
    fn identical_tier_is_size_or_color_only() {
        let dir = tempdir().unwrap();
        let orig_path = dir.path().join("orig.png");
        let resized_path = dir.path().join("resized.png");
        let graded_path = dir.path().join("graded.png");
        let gray_path = dir.path().join("gray.png");
        let hue_path = dir.path().join("hue.png");
        let wide_path = dir.path().join("wide.png");
        let orig = scene(160, 120);
        orig.save(&orig_path).unwrap();
        image::imageops::resize(&orig, 40, 30, image::imageops::FilterType::Triangle)
            .save(&resized_path)
            .unwrap();
        let graded = RgbImage::from_fn(160, 120, |x, y| {
            let p = orig.get_pixel(x, y).0;
            Rgb([
                ((u16::from(p[0]) * 5) / 6) as u8,
                ((u16::from(p[1]) * 4) / 5) as u8,
                ((u16::from(p[2]) * 3) / 4) as u8,
            ])
        });
        graded.save(&graded_path).unwrap();
        RgbImage::from_fn(160, 120, |x, y| {
            let p = orig.get_pixel(x, y).0;
            let y = ((u16::from(p[0]) * 3 + u16::from(p[1]) * 6 + u16::from(p[2])) / 10) as u8;
            Rgb([y, y, y])
        })
        .save(&gray_path)
        .unwrap();
        RgbImage::from_fn(160, 120, |x, y| {
            let p = orig.get_pixel(x, y).0;
            Rgb([p[2], p[0], p[1]])
        })
        .save(&hue_path)
        .unwrap();
        scene(220, 80).save(&wide_path).unwrap();

        let h0 = hash_image(&orig_path).unwrap();
        let resized = hash_image(&resized_path).unwrap();
        let graded_h = hash_image(&graded_path).unwrap();
        let gray = hash_image(&gray_path).unwrap();
        let hue = hash_image(&hue_path).unwrap();
        let wide = hash_image(&wide_path).unwrap();
        let identical = SimilarityTier::Identical.radius();

        assert!(
            within_radius(&h0, &resized, identical),
            "4× resize of the same picture is Identical, dist={}",
            distance(&h0, &resized)
        );
        assert!(
            within_radius(&h0, &graded_h, identical),
            "colour grade of the same picture is Identical, dist={}",
            distance(&h0, &graded_h)
        );
        assert!(
            within_radius(&h0, &gray, identical),
            "greyscale of the same picture is Identical, dist={}",
            distance(&h0, &gray)
        );
        // Scale 4 exceeds Nearly identical (1.35) and Very similar (2.5). The
        // pair must still stay grouped once the slider moves right.
        assert!(within_radius(
            &h0,
            &resized,
            SimilarityTier::NearlyIdentical.radius()
        ));
        assert!(within_radius(
            &h0,
            &resized,
            SimilarityTier::VerySimilar.radius()
        ));
        assert!(
            !within_radius(&h0, &hue, identical),
            "a channel swap is a different picture, dist={}",
            distance(&h0, &hue)
        );
        assert!(!within_radius(&h0, &wide, identical));
    }

    #[test]
    fn mild_resize_ok_at_nearly_identical() {
        let dir = tempdir().unwrap();
        let a = dir.path().join("a.png");
        let b = dir.path().join("b.png");
        // 160/128 = 1.25 ≤ 1.35
        write_bands(&a, 128, 96);
        write_bands(&b, 160, 120);
        let ha = hash_image(&a).unwrap();
        let hb = hash_image(&b).unwrap();
        assert!(dimensions_compatible(
            &ha,
            &hb,
            SimilarityTier::NearlyIdentical
        ));
        assert!(within_radius(
            &ha,
            &hb,
            SimilarityTier::NearlyIdentical.radius()
        ));
    }
}
