//! Background similar-images scan (hash + cluster) for the GTK UI.

use std::path::{Path, PathBuf};
use std::thread;

use async_channel::Sender;
use winnow_core::{
    group_similar, hash_images_parallel, is_image_path, HashedImage, SimilarGroup, SimilarityTier,
};

#[derive(Debug, Clone)]
pub enum SimilarScanEvent {
    Progress {
        done: u64,
        total: u64,
        path: PathBuf,
    },
    Finished {
        groups: Vec<SimilarGroup>,
        images: Vec<HashedImage>,
        threshold: u32,
    },
    Failed(String),
}

/// Walk `roots`, hash images in parallel, cluster at `threshold`. Progress on `tx`.
pub fn start(roots: Vec<PathBuf>, threshold: u32, tx: Sender<SimilarScanEvent>) {
    thread::spawn(move || {
        if roots.is_empty() {
            let _ = tx.send_blocking(SimilarScanEvent::Failed(
                "Add at least one folder to scan".into(),
            ));
            return;
        }
        let mut paths = Vec::new();
        for root in &roots {
            collect_image_paths(root, &mut paths);
        }
        let images = hash_images_parallel(&paths, |done, total, path| {
            let _ = tx.send_blocking(SimilarScanEvent::Progress {
                done,
                total,
                path: path.to_path_buf(),
            });
        });
        let groups = group_similar(&images, threshold);
        let _ = tx.send_blocking(SimilarScanEvent::Finished {
            groups,
            images,
            threshold,
        });
    });
}

/// Re-cluster already-hashed images when the similarity slider moves.
pub fn regroup(images: &[HashedImage], threshold: u32) -> Vec<SimilarGroup> {
    group_similar(images, threshold)
}

pub fn tier_from_scale(value: f64) -> SimilarityTier {
    match value.round() as i32 {
        0 => SimilarityTier::Identical,
        1 => SimilarityTier::NearlyIdentical,
        2 => SimilarityTier::VerySimilar,
        3 => SimilarityTier::Similar,
        _ => SimilarityTier::LooselySimilar,
    }
}

pub fn scale_from_tier(tier: SimilarityTier) -> f64 {
    match tier {
        SimilarityTier::Identical => 0.0,
        SimilarityTier::NearlyIdentical => 1.0,
        SimilarityTier::VerySimilar => 2.0,
        SimilarityTier::Similar => 3.0,
        SimilarityTier::LooselySimilar => 4.0,
    }
}

fn collect_image_paths(root: &Path, out: &mut Vec<PathBuf>) {
    for entry in jwalk::WalkDir::new(root)
        .skip_hidden(true)
        .into_iter()
        .flatten()
    {
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        if is_image_path(&path) {
            out.push(path);
        }
    }
}
