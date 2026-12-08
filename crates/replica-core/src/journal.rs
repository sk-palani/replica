//! Destructive-action journal for Undo and Recent Scans (SPEC §2.10, §3).

use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::config::ScanRoot;
use crate::model::ScanSummary;

#[derive(Debug, Error)]
pub enum JournalError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("invalid journal directory")]
    BadDir,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScanMode {
    Identical,
    Similar,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ActionKind {
    Trash,
    HardLink,
    /// Relocated under a chosen folder (recreated absolute path). No Trash Undo.
    Move,
    Restore,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JournalAction {
    pub kind: ActionKind,
    pub path: PathBuf,
    /// Original path before trash / link, when different.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original_path: Option<PathBuf>,
    /// Kept path for hard-link replace.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keep_path: Option<PathBuf>,
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JournalBatch {
    pub id: String,
    pub created_unix_ms: u64,
    pub mode: ScanMode,
    pub roots: Vec<ScanRoot>,
    pub label: String,
    pub actions: Vec<JournalAction>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<ScanSummary>,
}

impl JournalBatch {
    pub fn new(mode: ScanMode, roots: Vec<ScanRoot>, label: impl Into<String>) -> Self {
        let created_unix_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        Self {
            id: format!("{created_unix_ms}"),
            created_unix_ms,
            mode,
            roots,
            label: label.into(),
            actions: Vec::new(),
            summary: None,
        }
    }

    pub fn trashed_bytes(&self) -> u64 {
        self.actions
            .iter()
            .filter(|a| a.kind == ActionKind::Trash)
            .map(|a| a.size)
            .sum()
    }
}

/// `$XDG_DATA_HOME/replica/journal` (or override for tests).
#[derive(Debug, Clone)]
pub struct JournalStore {
    dir: PathBuf,
}

impl JournalStore {
    pub fn new(dir: impl Into<PathBuf>) -> Result<Self, JournalError> {
        let dir = dir.into();
        fs::create_dir_all(&dir)?;
        Ok(Self { dir })
    }

    /// Default location under XDG data home.
    pub fn default_location() -> Result<Self, JournalError> {
        let base = std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
            .ok_or(JournalError::BadDir)?;
        Self::new(base.join("replica/journal"))
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn path_for(&self, batch: &JournalBatch) -> PathBuf {
        self.dir.join(format!("{}.jsonl", batch.id))
    }

    /// Write one batch as a single JSON line (plus optional action lines later).
    pub fn save(&self, batch: &JournalBatch) -> Result<PathBuf, JournalError> {
        let path = self.path_for(batch);
        let mut file = File::create(&path)?;
        writeln!(file, "{}", serde_json::to_string(batch)?)?;
        Ok(path)
    }

    /// Append actions to an existing batch file and refresh the header line.
    pub fn append_actions(
        &self,
        batch: &mut JournalBatch,
        actions: Vec<JournalAction>,
    ) -> Result<(), JournalError> {
        batch.actions.extend(actions);
        self.save(batch)?;
        Ok(())
    }

    /// Newest-first recent batches (header only; full actions included).
    pub fn list_recent(&self, limit: usize) -> Result<Vec<JournalBatch>, JournalError> {
        let mut batches = Vec::new();
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return Ok(batches);
        };
        let mut paths: Vec<PathBuf> = entries
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("jsonl"))
            .collect();
        paths.sort();
        paths.reverse();
        for path in paths.into_iter().take(limit) {
            if let Ok(batch) = read_batch(&path) {
                batches.push(batch);
            }
        }
        batches.sort_by_key(|a| std::cmp::Reverse(a.created_unix_ms));
        if batches.len() > limit {
            batches.truncate(limit);
        }
        Ok(batches)
    }

    pub fn load(&self, id: &str) -> Result<JournalBatch, JournalError> {
        read_batch(&self.dir.join(format!("{id}.jsonl")))
    }
}

fn read_batch(path: &Path) -> Result<JournalBatch, JournalError> {
    let file = File::open(path)?;
    let mut lines = BufReader::new(file).lines();
    let first = lines.next().transpose()?.ok_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::InvalidData, "empty journal file")
    })?;
    Ok(serde_json::from_str(&first)?)
}

/// Helper used by tests / crash notes — open for append if needed later.
pub fn touch_store(dir: &Path) -> Result<JournalStore, JournalError> {
    let store = JournalStore::new(dir)?;
    let _ = OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join(".keep"))?;
    Ok(store)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::FolderRole;
    use tempfile::tempdir;

    #[test]
    fn roundtrip_and_list() {
        let dir = tempdir().unwrap();
        let store = JournalStore::new(dir.path()).unwrap();
        let mut batch = JournalBatch::new(
            ScanMode::Identical,
            vec![ScanRoot {
                path: PathBuf::from("/tmp/pics"),
                role: FolderRole::Normal,
            }],
            "Pictures",
        );
        batch.actions.push(JournalAction {
            kind: ActionKind::Trash,
            path: PathBuf::from("/tmp/pics/a.jpg"),
            original_path: Some(PathBuf::from("/tmp/pics/a.jpg")),
            keep_path: None,
            size: 100,
        });
        store.save(&batch).unwrap();
        let listed = store.list_recent(5).unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].actions.len(), 1);
        assert_eq!(listed[0].trashed_bytes(), 100);
    }
}
