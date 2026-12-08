//! Identical-files funnel: size → head → tail → full hash.

use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

use blake3::Hasher as Blake3;
use rayon::prelude::*;
use tracing::debug;
use xxhash_rust::xxh3::xxh3_128;

use crate::cache::HashCache;
use crate::events::{ScanEvent, ScanWarning, Stage};
use crate::model::{DuplicateGroup, FileEntry, GroupId};
use crate::walk::{collapse_hard_links, wait_if_paused};

const CHUNK: usize = 4096;
const FULL_BUF: usize = 1024 * 1024;

pub(crate) struct ExactOutcome {
    pub groups: Vec<DuplicateGroup>,
}

pub(crate) fn find_identical(
    files: Vec<FileEntry>,
    cancel: &AtomicBool,
    pause: &AtomicBool,
    events: &async_channel::Sender<ScanEvent>,
    cache: Option<Arc<HashCache>>,
) -> ExactOutcome {
    let _ = events.send_blocking(ScanEvent::stage(Stage::ComparingSizes));

    let files = collapse_hard_links(files);
    if cancel.load(Ordering::Relaxed) {
        if let Some(cache) = &cache {
            cache.finish_scan();
        }
        return ExactOutcome { groups: Vec::new() };
    }

    let mut by_size: HashMap<u64, Vec<FileEntry>> = HashMap::new();
    for file in files {
        by_size.entry(file.size).or_default().push(file);
    }
    let mut candidates: Vec<Vec<FileEntry>> =
        by_size.into_values().filter(|g| g.len() > 1).collect();

    let _ = events.send_blocking(ScanEvent::stage(Stage::CheckingContents));
    let total = candidates.iter().map(|g| g.len() as u64).sum::<u64>();
    let done = Arc::new(AtomicU64::new(0));

    let ctx = RefineCtx {
        cancel,
        pause,
        events,
        done: &done,
        total,
        cache: cache.as_ref(),
    };

    // Head hash
    candidates = refine_groups(candidates, &ctx, HashKind::Head);
    if cancel.load(Ordering::Relaxed) {
        if let Some(cache) = &cache {
            cache.finish_scan();
        }
        return ExactOutcome { groups: Vec::new() };
    }

    // Tail hash
    candidates = refine_groups(candidates, &ctx, HashKind::Tail);
    if cancel.load(Ordering::Relaxed) {
        if let Some(cache) = &cache {
            cache.finish_scan();
        }
        return ExactOutcome { groups: Vec::new() };
    }

    // Full hash / pair compare
    candidates = refine_full(candidates, &ctx);
    if let Some(cache) = &cache {
        cache.finish_scan();
    }
    if cancel.load(Ordering::Relaxed) {
        return ExactOutcome { groups: Vec::new() };
    }

    let _ = events.send_blocking(ScanEvent::stage(Stage::GroupingResults));

    let mut groups = Vec::new();
    let mut next_id = 1u64;
    for files in candidates {
        if files.len() < 2 {
            continue;
        }
        groups.push(DuplicateGroup::from_files(GroupId(next_id), files));
        next_id += 1;
    }

    if !groups.is_empty() {
        let _ = events.send_blocking(ScanEvent::GroupsFound(groups.clone()));
    }

    debug!(groups = groups.len(), "identical funnel finished");
    ExactOutcome { groups }
}

#[derive(Clone, Copy)]
enum HashKind {
    Head,
    Tail,
}

struct RefineCtx<'a> {
    cancel: &'a AtomicBool,
    pause: &'a AtomicBool,
    events: &'a async_channel::Sender<ScanEvent>,
    done: &'a Arc<AtomicU64>,
    total: u64,
    cache: Option<&'a Arc<HashCache>>,
}

fn refine_groups(
    groups: Vec<Vec<FileEntry>>,
    ctx: &RefineCtx<'_>,
    kind: HashKind,
) -> Vec<Vec<FileEntry>> {
    let mut next = Vec::new();
    for group in groups {
        if ctx.cancel.load(Ordering::Relaxed) {
            break;
        }
        wait_if_paused(ctx.pause, ctx.cancel);

        if group.len() < 2 {
            continue;
        }

        let hashed: Vec<(Option<[u8; 16]>, FileEntry)> = group
            .into_par_iter()
            .map(|file| {
                if ctx.cancel.load(Ordering::Relaxed) {
                    return (None, file);
                }
                let digest = match kind {
                    HashKind::Head => hash_head_cached(&file, ctx.cache),
                    HashKind::Tail => hash_tail_cached(&file, ctx.cache),
                };
                let finished = ctx.done.fetch_add(1, Ordering::Relaxed) + 1;
                if finished % 32 == 0 {
                    let _ = ctx.events.send_blocking(ScanEvent::Progress {
                        done: finished.min(ctx.total),
                        total: ctx.total,
                        bytes_done: 0,
                        eta_secs: None,
                    });
                }
                (digest, file)
            })
            .collect();

        let mut map: HashMap<[u8; 16], Vec<FileEntry>> = HashMap::new();
        for (digest, file) in hashed {
            match digest {
                Some(d) => map.entry(d).or_default().push(file),
                None => {
                    let _ = ctx
                        .events
                        .send_blocking(ScanEvent::Warning(ScanWarning::Unreadable {
                            path: file.path.clone(),
                            message: "could not hash file".into(),
                        }));
                }
            }
        }
        next.extend(map.into_values().filter(|g| g.len() > 1));
    }
    next
}

fn refine_full(groups: Vec<Vec<FileEntry>>, ctx: &RefineCtx<'_>) -> Vec<Vec<FileEntry>> {
    let mut next = Vec::new();
    for group in groups {
        if ctx.cancel.load(Ordering::Relaxed) {
            break;
        }
        wait_if_paused(ctx.pause, ctx.cancel);

        if group.len() == 2 {
            // Pairs shortcut: stream-compare, skip full hashing when they differ.
            let mut iter = group.into_iter();
            let a = iter.next().expect("len == 2");
            let b = iter.next().expect("len == 2");
            match files_equal(&a.path, &b.path, a.size) {
                Ok(true) => next.push(vec![a, b]),
                Ok(false) => {}
                Err(err) => {
                    let _ = ctx
                        .events
                        .send_blocking(ScanEvent::Warning(ScanWarning::Unreadable {
                            path: a.path.clone(),
                            message: err,
                        }));
                }
            }
            ctx.done.fetch_add(2, Ordering::Relaxed);
            continue;
        }

        if group.len() < 2 {
            continue;
        }

        let hashed: Vec<(Option<[u8; 32]>, FileEntry)> = group
            .into_par_iter()
            .map(|file| {
                if ctx.cancel.load(Ordering::Relaxed) {
                    return (None, file);
                }
                let digest = hash_full_cached(&file, ctx.cache);
                let finished = ctx.done.fetch_add(1, Ordering::Relaxed) + 1;
                if finished % 16 == 0 {
                    let _ = ctx.events.send_blocking(ScanEvent::CurrentFile {
                        path: file.path.clone(),
                    });
                    let _ = ctx.events.send_blocking(ScanEvent::Progress {
                        done: finished.min(ctx.total),
                        total: ctx.total,
                        bytes_done: 0,
                        eta_secs: None,
                    });
                }
                (digest, file)
            })
            .collect();

        let mut map: HashMap<[u8; 32], Vec<FileEntry>> = HashMap::new();
        for (digest, file) in hashed {
            match digest {
                Some(d) => map.entry(d).or_default().push(file),
                None => {
                    let _ = ctx
                        .events
                        .send_blocking(ScanEvent::Warning(ScanWarning::Unreadable {
                            path: file.path.clone(),
                            message: "could not full-hash file".into(),
                        }));
                }
            }
        }
        next.extend(map.into_values().filter(|g| g.len() > 1));
    }
    next
}

fn hash_head_cached(file: &FileEntry, cache: Option<&Arc<HashCache>>) -> Option<[u8; 16]> {
    if let Some(cache) = cache {
        if let Some(hit) = cache.lookup_head(file) {
            let _ = cache.touch(file);
            return Some(hit);
        }
    }
    let digest = hash_head(&file.path, file.size)?;
    if let Some(cache) = cache {
        cache.store_head(file, digest);
    }
    Some(digest)
}

fn hash_tail_cached(file: &FileEntry, cache: Option<&Arc<HashCache>>) -> Option<[u8; 16]> {
    if let Some(cache) = cache {
        if let Some(hit) = cache.lookup_tail(file) {
            let _ = cache.touch(file);
            return Some(hit);
        }
    }
    let digest = hash_tail(&file.path, file.size)?;
    if let Some(cache) = cache {
        cache.store_tail(file, digest);
    }
    Some(digest)
}

fn hash_full_cached(file: &FileEntry, cache: Option<&Arc<HashCache>>) -> Option<[u8; 32]> {
    if let Some(cache) = cache {
        if let Some(hit) = cache.lookup_full(file) {
            let _ = cache.touch(file);
            return Some(hit);
        }
    }
    let digest = hash_full(&file.path)?;
    if let Some(cache) = cache {
        cache.store_full(file, digest);
    }
    Some(digest)
}

fn hash_head(path: &Path, size: u64) -> Option<[u8; 16]> {
    let mut file = File::open(path).ok()?;
    let mut buf = vec![0u8; CHUNK.min(size as usize)];
    let n = file.read(&mut buf).ok()?;
    Some(xxh3_128(&buf[..n]).to_le_bytes())
}

fn hash_tail(path: &Path, size: u64) -> Option<[u8; 16]> {
    if size <= CHUNK as u64 {
        return hash_head(path, size);
    }
    let mut file = File::open(path).ok()?;
    file.seek(SeekFrom::End(-(CHUNK as i64))).ok()?;
    let mut buf = [0u8; CHUNK];
    let n = file.read(&mut buf).ok()?;
    Some(xxh3_128(&buf[..n]).to_le_bytes())
}

fn hash_full(path: &Path) -> Option<[u8; 32]> {
    let mut file = File::open(path).ok()?;
    let mut hasher = Blake3::new();
    let mut buf = vec![0u8; FULL_BUF];
    loop {
        let n = file.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Some(*hasher.finalize().as_bytes())
}

fn files_equal(a: &Path, b: &Path, size: u64) -> Result<bool, String> {
    let mut fa = File::open(a).map_err(|e| e.to_string())?;
    let mut fb = File::open(b).map_err(|e| e.to_string())?;
    let mut ba = vec![0u8; FULL_BUF];
    let mut bb = vec![0u8; FULL_BUF];
    let mut remaining = size;
    while remaining > 0 {
        let want = FULL_BUF.min(remaining as usize);
        let na = fa.read(&mut ba[..want]).map_err(|e| e.to_string())?;
        let nb = fb.read(&mut bb[..want]).map_err(|e| e.to_string())?;
        if na != nb || ba[..na] != bb[..nb] {
            return Ok(false);
        }
        if na == 0 {
            break;
        }
        remaining -= na as u64;
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::FolderRole;
    use crate::model::RootId;
    use std::fs;
    use std::os::unix::fs::MetadataExt;
    use tempfile::tempdir;

    fn entry(path: &Path) -> FileEntry {
        let meta = fs::metadata(path).unwrap();
        FileEntry {
            path: path.to_path_buf(),
            dev: meta.dev(),
            ino: meta.ino(),
            size: meta.len(),
            mtime_ns: meta
                .mtime()
                .saturating_mul(1_000_000_000)
                .saturating_add(meta.mtime_nsec()),
            btime_ns: None,
            root: RootId(0),
            root_role: FolderRole::Normal,
        }
    }

    #[test]
    fn finds_identical_and_ignores_different_same_size() {
        let dir = tempdir().unwrap();
        let a = dir.path().join("a.bin");
        let b = dir.path().join("b.bin");
        let c = dir.path().join("c.bin");
        fs::write(&a, b"same-bytes-content!!").unwrap();
        fs::write(&b, b"same-bytes-content!!").unwrap();
        fs::write(&c, b"different-content!!!").unwrap();
        assert_eq!(
            fs::metadata(&a).unwrap().len(),
            fs::metadata(&c).unwrap().len()
        );

        let (tx, rx) = async_channel::unbounded();
        let cancel = AtomicBool::new(false);
        let pause = AtomicBool::new(false);
        let files = vec![entry(&a), entry(&b), entry(&c)];
        let out = find_identical(files, &cancel, &pause, &tx, None);
        while rx.try_recv().is_ok() {}
        assert_eq!(out.groups.len(), 1);
        assert_eq!(out.groups[0].files.len(), 2);
    }

    #[test]
    fn warm_rescan_reuses_hash_cache() {
        let dir = tempdir().unwrap();
        let a = dir.path().join("a.bin");
        let b = dir.path().join("b.bin");
        fs::write(&a, b"cached-identical-bytes").unwrap();
        fs::write(&b, b"cached-identical-bytes").unwrap();
        let db = dir.path().join("hashes.db");
        let cache = Arc::new(HashCache::open(&db).unwrap());

        let (tx, rx) = async_channel::unbounded();
        let cancel = AtomicBool::new(false);
        let pause = AtomicBool::new(false);
        let files = vec![entry(&a), entry(&b)];
        let out = find_identical(files, &cancel, &pause, &tx, Some(Arc::clone(&cache)));
        while rx.try_recv().is_ok() {}
        assert_eq!(out.groups.len(), 1);

        // Second pass should hit the cache for unchanged files.
        let files = vec![entry(&a), entry(&b)];
        let out2 = find_identical(files, &cancel, &pause, &tx, Some(cache));
        while rx.try_recv().is_ok() {}
        assert_eq!(out2.groups.len(), 1);
        assert_eq!(out2.groups[0].files.len(), 2);
    }
}
