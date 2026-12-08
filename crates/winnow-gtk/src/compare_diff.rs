//! EXPERIMENT: outline pixels that differ in Compare.
//!
//! The stroke sits on the boundary of a changed region. The inside stays clear
//! so the photo remains visible. Press-and-hold on the view hides the outline.
//!
//! Revert this try-out by deleting this file, removing `mod compare_diff` from
//! `main.rs`, and removing every `window.rs` line marked `EXPERIMENT: compare diff`.

use gtk::gdk_pixbuf::{Colorspace, Pixbuf};

/// Ignore JPEG and resize noise below this per-channel gap (0–255).
const MIN_DIFF: u8 = 28;
// DECISION: amber, not the system accent — the accent disappears on dark blue photos.
// Alpha stays under opaque so the picture shows through the stroke.
const STROKE: [u8; 3] = [255, 176, 0];
const STROKE_ALPHA: u8 = 140;
/// Longest edge of the overlay. Stretched to the widget when painted.
const MAX_EDGE: i32 = 480;

/// Largest per-channel gap between two RGB pixels.
pub fn channel_diff(a: [u8; 3], b: [u8; 3]) -> u8 {
    a[0].abs_diff(b[0])
        .max(a[1].abs_diff(b[1]))
        .max(a[2].abs_diff(b[2]))
}

/// True when the channel gap is large enough to count as a change.
pub fn pixels_differ(diff: u8) -> bool {
    diff >= MIN_DIFF
}

/// Boundary of `changed`, thickened by one pixel so the stroke is readable.
/// The interior of a changed region stays false.
pub fn outline_mask(changed: &[bool], width: i32, height: i32) -> Vec<bool> {
    let w = width.max(0) as usize;
    let h = height.max(0) as usize;
    if w == 0 || h == 0 || changed.len() < w * h {
        return Vec::new();
    }
    let mut edge = vec![false; w * h];
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            if !changed[i] {
                continue;
            }
            let touches_same = (x > 0 && !changed[i - 1])
                || (x + 1 < w && !changed[i + 1])
                || (y > 0 && !changed[i - w])
                || (y + 1 < h && !changed[i + w]);
            let on_frame = x == 0 || y == 0 || x + 1 == w || y + 1 == h;
            if touches_same || on_frame {
                edge[i] = true;
            }
        }
    }
    let mut thick = edge.clone();
    for y in 0..h {
        for x in 0..w {
            if !edge[y * w + x] {
                continue;
            }
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let nx = x as i32 + dx;
                    let ny = y as i32 + dy;
                    if nx >= 0 && ny >= 0 && (nx as usize) < w && (ny as usize) < h {
                        thick[ny as usize * w + nx as usize] = true;
                    }
                }
            }
        }
    }
    thick
}

struct Snapshot {
    width: i32,
    height: i32,
    stride: usize,
    channels: usize,
    data: Vec<u8>,
}

impl Snapshot {
    fn from_pixbuf(pixbuf: &Pixbuf) -> Option<Self> {
        let width = pixbuf.width();
        let height = pixbuf.height();
        let channels = pixbuf.n_channels() as usize;
        let stride = pixbuf.rowstride() as usize;
        if width <= 0 || height <= 0 || (channels != 3 && channels != 4) || stride == 0 {
            return None;
        }
        // SAFETY: pixels() is copied immediately; no other pixbuf use overlaps the borrow.
        let data = unsafe { pixbuf.pixels() }.to_vec();
        if data.len() < stride * height as usize {
            return None;
        }
        Some(Self {
            width,
            height,
            stride,
            channels,
            data,
        })
    }

    fn pixel(&self, x: i32, y: i32) -> [u8; 3] {
        let x = x.clamp(0, self.width - 1) as usize;
        let y = y.clamp(0, self.height - 1) as usize;
        let pos = y * self.stride + x * self.channels;
        [self.data[pos], self.data[pos + 1], self.data[pos + 2]]
    }
}

/// Cover-fit placement, matching the Compare wipe (`paint_pixbuf_cover`).
struct Cover {
    scale: f64,
    ox: f64,
    oy: f64,
}

fn cover(src_w: f64, src_h: f64, dest_w: f64, dest_h: f64) -> Cover {
    let scale = (dest_w / src_w).max(dest_h / src_h);
    let dw = src_w * scale;
    let dh = src_h * scale;
    Cover {
        scale,
        ox: (dest_w - dw) / 2.0,
        oy: (dest_h - dh) / 2.0,
    }
}

fn overlay_size(width: i32, height: i32) -> (i32, i32) {
    let width = width.max(1);
    let height = height.max(1);
    let scale = (f64::from(MAX_EDGE) / f64::from(width.max(height))).min(1.0);
    let w = (f64::from(width) * scale).round().max(1.0) as i32;
    let h = (f64::from(height) * scale).round().max(1.0) as i32;
    (w, h)
}

/// RGBA overlay in widget space. A translucent amber stroke around changed regions.
/// Matching pixels and the inside of a change stay transparent.
pub fn difference_overlay(
    left: &Pixbuf,
    right: &Pixbuf,
    width: i32,
    height: i32,
) -> Option<Pixbuf> {
    if width <= 1 || height <= 1 {
        return None;
    }
    let left = Snapshot::from_pixbuf(left)?;
    let right = Snapshot::from_pixbuf(right)?;
    let (out_w, out_h) = overlay_size(width, height);
    let out = Pixbuf::new(Colorspace::Rgb, true, 8, out_w, out_h)?;
    let stride = out.rowstride() as usize;
    let channels = out.n_channels() as usize;
    if channels != 4 {
        return None;
    }
    let mut changed = vec![false; (out_w * out_h) as usize];
    let left_cover = cover(
        f64::from(left.width),
        f64::from(left.height),
        f64::from(width),
        f64::from(height),
    );
    let right_cover = cover(
        f64::from(right.width),
        f64::from(right.height),
        f64::from(width),
        f64::from(height),
    );
    let dest_w = f64::from(width);
    let dest_h = f64::from(height);
    for y in 0..out_h {
        for x in 0..out_w {
            let wx = (f64::from(x) + 0.5) * dest_w / f64::from(out_w);
            let wy = (f64::from(y) + 0.5) * dest_h / f64::from(out_h);
            let lp = sample(&left, &left_cover, wx, wy);
            let rp = sample(&right, &right_cover, wx, wy);
            if pixels_differ(channel_diff(lp, rp)) {
                changed[(y * out_w + x) as usize] = true;
            }
        }
    }
    let stroke = outline_mask(&changed, out_w, out_h);
    let mut buf = vec![0u8; stride * out_h as usize];
    for (i, on) in stroke.iter().enumerate() {
        if !on {
            continue;
        }
        let y = i / out_w as usize;
        let x = i % out_w as usize;
        let pos = y * stride + x * channels;
        buf[pos] = STROKE[0];
        buf[pos + 1] = STROKE[1];
        buf[pos + 2] = STROKE[2];
        buf[pos + 3] = STROKE_ALPHA;
    }
    // SAFETY: `buf` matches this pixbuf's stride and no other borrow is live.
    unsafe {
        let pixels = out.pixels();
        let n = buf.len().min(pixels.len());
        pixels[..n].copy_from_slice(&buf[..n]);
    }
    Some(out)
}

fn sample(img: &Snapshot, cover: &Cover, wx: f64, wy: f64) -> [u8; 3] {
    let sx = ((wx - cover.ox) / cover.scale).floor() as i32;
    let sy = ((wy - cover.oy) / cover.scale).floor() as i32;
    img.pixel(sx, sy)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_gaps_stay_clear() {
        assert!(!pixels_differ(0));
        assert!(!pixels_differ(MIN_DIFF - 1));
        assert!(pixels_differ(MIN_DIFF));
        assert!(pixels_differ(255));
    }

    #[test]
    fn outline_traces_the_edge_and_leaves_the_middle_clear() {
        // 9×9, a 5×5 block of changes in the centre.
        let mut changed = vec![false; 81];
        for y in 2..7 {
            for x in 2..7 {
                changed[y * 9 + x] = true;
            }
        }
        let stroke = outline_mask(&changed, 9, 9);
        assert!(!stroke[4 * 9 + 4], "centre of the change stays clear");
        assert!(stroke[2 * 9 + 2], "corner of the change is stroked");
        assert!(
            stroke[1 * 9 + 4],
            "stroke thickens one pixel outside the change"
        );
        assert!(!stroke[0], "far corner is untouched");
    }

    #[test]
    fn channel_diff_is_the_largest_gap() {
        assert_eq!(channel_diff([10, 20, 30], [10, 50, 30]), 30);
        assert_eq!(channel_diff([0, 0, 0], [0, 0, 0]), 0);
    }
}
