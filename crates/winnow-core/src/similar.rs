//! Similar-images clustering (M5): BK-tree + dual-hash Hamming threshold.

use std::collections::HashSet;
use std::path::Path;

use thiserror::Error;

use crate::bktree::{percent_alike, BkTree, SimilarityTier};
use crate::image_hash::{distance, within_radius, HashedImage};
use crate::model::GroupId;

/// One photo inside a similar group.
#[derive(Debug, Clone)]
pub struct SimilarMember {
    pub image: HashedImage,
    /// Strict distance to the group reference (0 for the reference).
    pub distance: u32,
    pub percent_alike: u32,
    pub selected: bool,
}

/// A cluster of visually similar photos.
#[derive(Debug, Clone)]
pub struct SimilarGroup {
    pub id: GroupId,
    pub members: Vec<SimilarMember>,
    pub reclaimable_bytes: u64,
}

impl SimilarGroup {
    pub fn reference(&self) -> Option<&SimilarMember> {
        self.members.first()
    }

    /// True when the current kept photo is still the auto quality pick.
    pub fn kept_is_best_quality(&self) -> bool {
        let Some(kept) = self.members.first() else {
            return true;
        };
        self.members
            .iter()
            .skip(1)
            .all(|m| quality_better(&kept.image, &m.image))
    }
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum SimilarSelectionError {
    #[error("at least one copy in a group must remain")]
    MustKeepOne,
    #[error("kept photo cannot be selected for Trash")]
    KeptProtected,
    #[error("photo not in this group")]
    NotInGroup,
}

/// Mark `path` as Kept (moves it first, clears its Trash tick, refreshes % alike).
pub fn set_similar_kept(
    group: &mut SimilarGroup,
    path: &Path,
) -> Result<(), SimilarSelectionError> {
    let idx = group
        .members
        .iter()
        .position(|m| m.image.path == path)
        .ok_or(SimilarSelectionError::NotInGroup)?;
    set_similar_kept_at(group, idx)
}

/// Mark member `idx` as Kept (index-based — reliable when paths collide).
pub fn set_similar_kept_at(
    group: &mut SimilarGroup,
    idx: usize,
) -> Result<(), SimilarSelectionError> {
    if idx >= group.members.len() {
        return Err(SimilarSelectionError::NotInGroup);
    }
    if idx == 0 {
        return Ok(());
    }
    let mut member = group.members.remove(idx);
    member.selected = false;
    group.members.insert(0, member);
    refresh_alike_to_kept(group);
    group.reclaimable_bytes = group.members.iter().skip(1).map(|m| m.image.size).sum();
    Ok(())
}

/// Tick / untick a photo for Trash. Kept stays unticked; never select every copy.
pub fn set_similar_selected(
    group: &mut SimilarGroup,
    path: &Path,
    selected: bool,
) -> Result<(), SimilarSelectionError> {
    let idx = group
        .members
        .iter()
        .position(|m| m.image.path == path)
        .ok_or(SimilarSelectionError::NotInGroup)?;
    set_similar_selected_at(group, idx, selected)
}

/// Index-based Trash tick (avoids colliding when two members share a filename/path).
pub fn set_similar_selected_at(
    group: &mut SimilarGroup,
    idx: usize,
    selected: bool,
) -> Result<(), SimilarSelectionError> {
    if idx >= group.members.len() {
        return Err(SimilarSelectionError::NotInGroup);
    }
    if idx == 0 {
        return Err(SimilarSelectionError::KeptProtected);
    }
    if selected {
        let others_remain = group
            .members
            .iter()
            .enumerate()
            .any(|(i, m)| i != idx && !m.selected);
        if !others_remain {
            return Err(SimilarSelectionError::MustKeepOne);
        }
    }
    group.members[idx].selected = selected;
    Ok(())
}

/// Select every photo except Kept. Guarantees at least the kept copy stays.
pub fn select_all_but_kept(group: &mut SimilarGroup) {
    for (i, m) in group.members.iter_mut().enumerate() {
        m.selected = i != 0;
    }
    if !group.members.is_empty() && group.members.iter().all(|m| m.selected) {
        if let Some(first) = group.members.first_mut() {
            first.selected = false;
        }
    }
}

fn refresh_alike_to_kept(group: &mut SimilarGroup) {
    let Some(kept_hash) = group.members.first().map(|m| m.image.clone()) else {
        return;
    };
    for (i, m) in group.members.iter_mut().enumerate() {
        if i == 0 {
            m.distance = 0;
            m.percent_alike = 100;
            continue;
        }
        let dist = distance(&kept_hash, &m.image);
        m.distance = dist;
        m.percent_alike = percent_alike(dist);
    }
}

/// Cluster hashed images. Default radius = Very similar (5).
///
/// Tight pairs are formed first (ascending distance) so a colour-grade match is
/// not stolen by a weaker, higher-resolution distractor.
pub fn group_similar(images: &[HashedImage], radius: u32) -> Vec<SimilarGroup> {
    if images.is_empty() {
        return Vec::new();
    }

    let mut tree = BkTree::new();
    for (i, img) in images.iter().enumerate() {
        tree.insert(img.dhash, i);
    }

    // Candidate edges, closest first.
    let mut pairs: Vec<(u32, usize, usize)> = Vec::new();
    let mut seen_edges = HashSet::new();
    for (i, img) in images.iter().enumerate() {
        for (j, _) in tree.find(img.dhash, radius) {
            if j <= i {
                continue;
            }
            if !within_radius(img, &images[j], radius) {
                continue;
            }
            let edge = (i.min(j), i.max(j));
            if !seen_edges.insert(edge) {
                continue;
            }
            let d = distance(img, &images[j]);
            pairs.push((d, edge.0, edge.1));
        }
    }
    pairs.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then_with(|| a.1.cmp(&b.1))
            .then_with(|| a.2.cmp(&b.2))
    });

    let mut used = HashSet::new();
    let mut groups = Vec::new();
    let mut next_id = 1u64;

    for &(_d, i, j) in &pairs {
        if used.contains(&i) || used.contains(&j) {
            continue;
        }

        let ref_idx = if quality_better(&images[i], &images[j]) {
            i
        } else {
            j
        };

        let mut idxs: Vec<usize> = tree
            .find(images[ref_idx].dhash, radius)
            .into_iter()
            .map(|(k, _)| k)
            .filter(|k| !used.contains(k))
            .filter(|&k| within_radius(&images[ref_idx], &images[k], radius))
            .collect();
        // Ensure the tight pair is included even if tree miss (should not happen).
        for k in [i, j] {
            if !used.contains(&k)
                && within_radius(&images[ref_idx], &images[k], radius)
                && !idxs.contains(&k)
            {
                idxs.push(k);
            }
        }
        if idxs.len() < 2 {
            continue;
        }

        let mut members = Vec::with_capacity(idxs.len());
        for &k in &idxs {
            used.insert(k);
            let dist = distance(&images[ref_idx], &images[k]);
            members.push(SimilarMember {
                image: images[k].clone(),
                distance: dist,
                percent_alike: percent_alike(dist),
                selected: false,
            });
        }
        members.sort_by(|a, b| {
            b.percent_alike
                .cmp(&a.percent_alike)
                .then_with(|| a.image.path.cmp(&b.image.path))
        });
        if let Some(pos) = members
            .iter()
            .position(|m| m.image.path == images[ref_idx].path)
        {
            if pos != 0 {
                let m = members.remove(pos);
                members.insert(0, m);
            }
        }

        let reclaimable_bytes = members.iter().skip(1).map(|m| m.image.size).sum::<u64>();
        groups.push(SimilarGroup {
            id: GroupId(next_id),
            members,
            reclaimable_bytes,
        });
        next_id += 1;
    }

    groups.sort_by(|a, b| {
        b.reclaimable_bytes
            .cmp(&a.reclaimable_bytes)
            .then_with(|| a.id.0.cmp(&b.id.0))
    });
    groups
}

/// True when `a` should be preferred as reference over `b`.
fn quality_better(a: &HashedImage, b: &HashedImage) -> bool {
    let pa = u64::from(a.width) * u64::from(a.height);
    let pb = u64::from(b.width) * u64::from(b.height);
    match pb.cmp(&pa) {
        std::cmp::Ordering::Less => true, // a has more pixels
        std::cmp::Ordering::Greater => false,
        std::cmp::Ordering::Equal => match b.size.cmp(&a.size) {
            std::cmp::Ordering::Less => true,
            std::cmp::Ordering::Greater => false,
            std::cmp::Ordering::Equal => a.path <= b.path,
        },
    }
}

pub fn default_radius() -> u32 {
    SimilarityTier::VerySimilar.radius()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image_hash::hash_image;
    use image::{Rgb, RgbImage};
    use tempfile::tempdir;

    fn stripes(path: &std::path::Path, horizontal: bool, period: u32) {
        RgbImage::from_fn(64, 64, |x, y| {
            let on = if horizontal {
                y % period < period / 2
            } else {
                x % period < period / 2
            };
            if on {
                Rgb([30, 90, 200])
            } else {
                Rgb([240, 200, 40])
            }
        })
        .save(path)
        .unwrap();
    }

    #[test]
    fn clusters_near_duplicates() {
        let dir = tempdir().unwrap();
        let a = dir.path().join("a.png");
        let b = dir.path().join("b.png");
        let c = dir.path().join("other.png");
        stripes(&a, true, 8);
        stripes(&b, true, 8);
        stripes(&c, false, 16);

        let images = vec![
            hash_image(&a).unwrap(),
            hash_image(&b).unwrap(),
            hash_image(&c).unwrap(),
        ];
        let groups = group_similar(&images, default_radius());
        assert_eq!(groups.len(), 1, "groups={groups:?}");
        assert_eq!(groups[0].members.len(), 2);
        assert_eq!(groups[0].members[0].distance, 0);
        assert!(groups[0].reclaimable_bytes > 0);
    }

    #[test]
    fn singleton_images_form_no_group() {
        let dir = tempdir().unwrap();
        let a = dir.path().join("only.png");
        stripes(&a, true, 8);
        let images = vec![hash_image(&a).unwrap()];
        assert!(group_similar(&images, default_radius()).is_empty());
    }

    #[test]
    fn tight_pair_survives_distractor() {
        let dir = tempdir().unwrap();
        let a = dir.path().join("a.png");
        let b = dir.path().join("b.png");
        let distractor = dir.path().join("zzz_big.png");
        let orig = RgbImage::from_fn(96, 64, |x, y| {
            let band = ((x / 12) + (y / 8)) % 3;
            match band {
                0 => Rgb([40, 120, 200]),
                1 => Rgb([220, 180, 40]),
                _ => Rgb([30, 30, 35]),
            }
        });
        orig.save(&a).unwrap();
        RgbImage::from_fn(96, 64, |x, y| {
            let p = orig.get_pixel(x, y).0;
            Rgb([
                ((u16::from(p[0]) * 5) / 6) as u8,
                ((u16::from(p[1]) * 4) / 5) as u8,
                ((u16::from(p[2]) * 3) / 4) as u8,
            ])
        })
        .save(&b)
        .unwrap();
        RgbImage::from_fn(128, 96, |x, y| {
            if (x + y) % 17 < 8 {
                Rgb([200, 40, 40])
            } else {
                Rgb([20, 180, 80])
            }
        })
        .save(&distractor)
        .unwrap();

        let images = vec![
            hash_image(&a).unwrap(),
            hash_image(&b).unwrap(),
            hash_image(&distractor).unwrap(),
        ];
        let groups = group_similar(&images, SimilarityTier::VerySimilar.radius());
        assert_eq!(groups.len(), 1);
        let paths: HashSet<_> = groups[0]
            .members
            .iter()
            .map(|m| {
                m.image
                    .path
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        assert!(paths.contains("a.png") && paths.contains("b.png"));
        assert!(!paths.contains("zzz_big.png"));
    }

    #[test]
    fn set_kept_moves_member_first_and_protects_it() {
        let dir = tempdir().unwrap();
        let a = dir.path().join("a.png");
        let b = dir.path().join("b.png");
        stripes(&a, true, 8);
        stripes(&b, true, 8);
        let images = vec![hash_image(&a).unwrap(), hash_image(&b).unwrap()];
        let mut groups = group_similar(&images, default_radius());
        assert_eq!(groups.len(), 1);
        let group = &mut groups[0];
        let other = group.members[1].image.path.clone();
        set_similar_kept(group, &other).unwrap();
        assert_eq!(group.members[0].image.path, other);
        assert!(!group.members[0].selected);
        assert_eq!(
            set_similar_selected(group, &other, true),
            Err(SimilarSelectionError::KeptProtected)
        );
    }

    #[test]
    fn refuses_selecting_every_copy() {
        let dir = tempdir().unwrap();
        let a = dir.path().join("a.png");
        let b = dir.path().join("b.png");
        stripes(&a, true, 8);
        stripes(&b, true, 8);
        let images = vec![hash_image(&a).unwrap(), hash_image(&b).unwrap()];
        let mut groups = group_similar(&images, default_radius());
        let group = &mut groups[0];
        let other = group.members[1].image.path.clone();
        // Only one non-kept: selecting it is OK (kept remains).
        set_similar_selected(group, &other, true).unwrap();
        assert!(group.members[1].selected);
        // With two non-kept, selecting the last remaining unselected non-kept fails
        // only when kept is somehow also selected — kept cannot be selected.
        select_all_but_kept(group);
        assert!(!group.members[0].selected);
        assert!(group.members.iter().skip(1).all(|m| m.selected));
    }

    #[test]
    fn identical_tier_groups_a_resized_copy_only() {
        let dir = tempdir().unwrap();
        let orig_path = dir.path().join("orig.png");
        let small_path = dir.path().join("small.png");
        let other_path = dir.path().join("other.png");
        let orig = RgbImage::from_fn(160, 120, |x, y| {
            let band = ((x * 8 / 160) + (y * 6 / 120)) % 3;
            match band {
                0 => Rgb([40, 120, 200]),
                1 => Rgb([220, 180, 40]),
                _ => Rgb([30, 30, 35]),
            }
        });
        orig.save(&orig_path).unwrap();
        image::imageops::resize(&orig, 40, 30, image::imageops::FilterType::Triangle)
            .save(&small_path)
            .unwrap();
        stripes(&other_path, false, 16);
        let images = vec![
            hash_image(&orig_path).unwrap(),
            hash_image(&small_path).unwrap(),
            hash_image(&other_path).unwrap(),
        ];
        let groups = group_similar(&images, SimilarityTier::Identical.radius());
        assert_eq!(groups.len(), 1, "groups={groups:?}");
        assert_eq!(groups[0].members.len(), 2);
    }
}
