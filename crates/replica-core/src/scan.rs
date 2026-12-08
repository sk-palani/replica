//! Scanner entry point: start a background identical-files scan.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;

use crate::cache::HashCache;
use crate::config::{ExcludeSet, ScanConfig};
use crate::events::ScanEvent;
use crate::exact::find_identical;
use crate::model::ScanSummary;
use crate::walk::{prepare_roots, walk_roots};
use tracing::warn;

/// Handle for pause / resume / cancel.
#[derive(Debug, Clone)]
pub struct ScanHandle {
    cancel: Arc<AtomicBool>,
    pause: Arc<AtomicBool>,
}

impl ScanHandle {
    pub fn pause(&self) {
        self.pause.store(true, Ordering::Relaxed);
    }

    pub fn resume(&self) {
        self.pause.store(false, Ordering::Relaxed);
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
        self.pause.store(false, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }

    pub fn is_paused(&self) -> bool {
        self.pause.load(Ordering::Relaxed)
    }
}

/// Runs an identical-files scan on a worker thread.
pub struct Scanner;

impl Scanner {
    /// Start scanning. Events arrive on the returned receiver until `Finished` or `Cancelled`.
    pub fn start(mut config: ScanConfig) -> (ScanHandle, async_channel::Receiver<ScanEvent>) {
        config.roots = prepare_roots(&config.roots);
        let (tx, rx) = async_channel::unbounded();
        let cancel = Arc::new(AtomicBool::new(false));
        let pause = Arc::new(AtomicBool::new(false));
        let handle = ScanHandle {
            cancel: Arc::clone(&cancel),
            pause: Arc::clone(&pause),
        };

        let _worker: JoinHandle<()> = std::thread::Builder::new()
            .name("replica-scan".into())
            .spawn(move || {
                run_scan(config, cancel, pause, tx);
            })
            .expect("failed to spawn scan thread");

        (handle, rx)
    }

    /// Blocking helper for the CLI / tests: collect all groups until finished.
    pub fn run_blocking(
        config: ScanConfig,
    ) -> Result<(Vec<crate::model::DuplicateGroup>, ScanSummary), ScanError> {
        let (handle, rx) = Self::start(config);
        let mut groups = Vec::new();
        let mut summary = None;
        let mut cancelled = false;
        while let Ok(event) = rx.recv_blocking() {
            match event {
                ScanEvent::GroupsFound(batch) => groups.extend(batch),
                ScanEvent::Finished(s) => {
                    summary = Some(s);
                    break;
                }
                ScanEvent::Cancelled => {
                    cancelled = true;
                    break;
                }
                _ => {}
            }
        }
        if cancelled || handle.is_cancelled() {
            return Err(ScanError::Cancelled);
        }
        let summary = summary.unwrap_or(ScanSummary {
            files_seen: 0,
            groups: groups.len() as u64,
            duplicate_files: groups.iter().map(|g| g.files.len() as u64).sum(),
            reclaimable_bytes: groups.iter().map(|g| g.reclaimable_bytes).sum(),
        });
        Ok((groups, summary))
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ScanError {
    #[error("scan cancelled")]
    Cancelled,
    #[error(transparent)]
    Exclude(#[from] crate::config::ExcludeError),
}

fn run_scan(
    config: ScanConfig,
    cancel: Arc<AtomicBool>,
    pause: Arc<AtomicBool>,
    tx: async_channel::Sender<ScanEvent>,
) {
    let excludes = match ExcludeSet::compile(&config.excludes) {
        Ok(set) => set,
        Err(err) => {
            let _ = tx.send_blocking(ScanEvent::Warning(crate::events::ScanWarning::Skipped {
                path: Default::default(),
                reason: err.to_string(),
            }));
            let _ = tx.send_blocking(ScanEvent::Cancelled);
            return;
        }
    };

    if config.roots.is_empty() {
        let _ = tx.send_blocking(ScanEvent::Finished(ScanSummary {
            files_seen: 0,
            groups: 0,
            duplicate_files: 0,
            reclaimable_bytes: 0,
        }));
        return;
    }

    let walked = walk_roots(&config, &excludes, &cancel, &pause, &tx);
    if cancel.load(Ordering::Relaxed) {
        let _ = tx.send_blocking(ScanEvent::Cancelled);
        return;
    }

    let cache = match HashCache::open_default() {
        Ok(c) => Some(Arc::new(c)),
        Err(err) => {
            warn!(%err, "hash cache unavailable; scanning without cache");
            None
        }
    };

    let exact = find_identical(walked.files, &cancel, &pause, &tx, cache);
    if cancel.load(Ordering::Relaxed) {
        let _ = tx.send_blocking(ScanEvent::Cancelled);
        return;
    }

    let duplicate_files = exact.groups.iter().map(|g| g.files.len() as u64).sum();
    let reclaimable_bytes = exact.groups.iter().map(|g| g.reclaimable_bytes).sum();
    let summary = ScanSummary {
        files_seen: walked.files_seen,
        groups: exact.groups.len() as u64,
        duplicate_files,
        reclaimable_bytes,
    };
    let _ = tx.send_blocking(ScanEvent::Finished(summary));
}
