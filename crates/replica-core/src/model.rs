//! Core data model for scan results.

use std::path::PathBuf;

use crate::config::FolderRole;

/// Opaque id for a scanned root.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct RootId(pub u32);

/// Opaque id for a duplicate group.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct GroupId(pub u64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GroupKind {
    Identical,
    Similar,
    /// Whole-directory match (M6).
    MatchingFolder,
}

/// One file discovered during a walk.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct FileEntry {
    pub path: PathBuf,
    pub dev: u64,
    pub ino: u64,
    pub size: u64,
    pub mtime_ns: i64,
    pub btime_ns: Option<i64>,
    pub root: RootId,
    pub root_role: FolderRole,
}

/// A member of a duplicate group.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct GroupMember {
    pub file: FileEntry,
    /// Selected for removal. Never true for Keep-folder files after Smart Select (M3).
    pub selected: bool,
}

/// A set of identical files.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DuplicateGroup {
    pub id: GroupId,
    pub kind: GroupKind,
    pub files: Vec<GroupMember>,
    /// Bytes freed if every copy but one is removed (sum of all but the largest kept size).
    pub reclaimable_bytes: u64,
}

impl DuplicateGroup {
    pub fn from_files(id: GroupId, mut files: Vec<FileEntry>) -> Self {
        files.sort_by(|a, b| a.path.cmp(&b.path));
        let size = files.first().map(|f| f.size).unwrap_or(0);
        let reclaimable_bytes = size.saturating_mul(files.len().saturating_sub(1) as u64);
        let files = files
            .into_iter()
            .map(|file| GroupMember {
                file,
                selected: false,
            })
            .collect();
        Self {
            id,
            kind: GroupKind::Identical,
            files,
            reclaimable_bytes,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ScanSummary {
    pub files_seen: u64,
    pub groups: u64,
    pub duplicate_files: u64,
    pub reclaimable_bytes: u64,
}
