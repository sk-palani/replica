//! Named saved scan setups (folders, roles, excludes, options).

use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::bktree::SimilarityTier;
use crate::config::ScanConfig;
use crate::journal::ScanMode;

fn default_similar_threshold() -> u32 {
    SimilarityTier::VerySimilar.radius()
}

#[derive(Debug, Error)]
pub enum SessionError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("invalid sessions directory")]
    BadDir,
    #[error("session not found: {0}")]
    NotFound(String),
    #[error("session name cannot be empty")]
    EmptyName,
}

/// A reusable scan setup. Distinct from the action journal (Recent Scans).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedSession {
    pub id: String,
    pub name: String,
    pub created_unix_ms: u64,
    pub updated_unix_ms: u64,
    pub mode: ScanMode,
    /// Hamming radius for Similar images (ignored for Identical).
    #[serde(default = "default_similar_threshold")]
    pub similar_threshold: u32,
    pub config: ScanConfig,
}

impl SavedSession {
    pub fn new(name: impl Into<String>, mode: ScanMode, config: ScanConfig) -> Self {
        Self::with_threshold(name, mode, default_similar_threshold(), config)
    }

    pub fn with_threshold(
        name: impl Into<String>,
        mode: ScanMode,
        similar_threshold: u32,
        config: ScanConfig,
    ) -> Self {
        let now = now_ms();
        let name = name.into().trim().to_string();
        let id = slug_id(&name, now);
        Self {
            id,
            name,
            created_unix_ms: now,
            updated_unix_ms: now,
            mode,
            similar_threshold,
            config,
        }
    }

    pub fn summary_line(&self) -> String {
        let folders = self.config.roots.len();
        let excludes = self.config.excludes.len();
        match self.mode {
            ScanMode::Identical => {
                format!("{folders} folders · {excludes} excludes · Identical")
            }
            ScanMode::Similar => {
                let tier = SimilarityTier::from_radius(self.similar_threshold).label();
                format!("{folders} folders · {excludes} excludes · Similar · {tier}")
            }
        }
    }
}

/// `$XDG_DATA_HOME/replica/sessions`
#[derive(Debug, Clone)]
pub struct SessionStore {
    dir: PathBuf,
}

impl SessionStore {
    pub fn new(dir: impl Into<PathBuf>) -> Result<Self, SessionError> {
        let dir = dir.into();
        fs::create_dir_all(&dir)?;
        Ok(Self { dir })
    }

    pub fn default_location() -> Result<Self, SessionError> {
        let base = std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
            .ok_or(SessionError::BadDir)?;
        Self::new(base.join("replica/sessions"))
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn path_for(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.json"))
    }

    /// Insert or replace by id. If another session has the same name (case-insensitive),
    /// update that one instead (SPEC: same name updates).
    pub fn save(&self, mut session: SavedSession) -> Result<SavedSession, SessionError> {
        let name = session.name.trim().to_string();
        if name.is_empty() {
            return Err(SessionError::EmptyName);
        }
        session.name = name;

        if let Some(existing) = self
            .list()?
            .into_iter()
            .find(|s| s.name.eq_ignore_ascii_case(&session.name) && s.id != session.id)
        {
            session.id = existing.id;
            session.created_unix_ms = existing.created_unix_ms;
        }

        session.updated_unix_ms = now_ms();
        let path = self.path_for(&session.id);
        let mut file = File::create(&path)?;
        writeln!(file, "{}", serde_json::to_string_pretty(&session)?)?;
        Ok(session)
    }

    pub fn load(&self, id: &str) -> Result<SavedSession, SessionError> {
        let path = self.path_for(id);
        if !path.exists() {
            return Err(SessionError::NotFound(id.into()));
        }
        let mut body = String::new();
        File::open(path)?.read_to_string(&mut body)?;
        Ok(serde_json::from_str(&body)?)
    }

    pub fn delete(&self, id: &str) -> Result<(), SessionError> {
        let path = self.path_for(id);
        if !path.exists() {
            return Err(SessionError::NotFound(id.into()));
        }
        fs::remove_file(path)?;
        Ok(())
    }

    /// Newest-first.
    pub fn list(&self) -> Result<Vec<SavedSession>, SessionError> {
        let mut out = Vec::new();
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return Ok(out);
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            let mut body = String::new();
            if File::open(&path)
                .and_then(|mut f| f.read_to_string(&mut body))
                .is_err()
            {
                continue;
            }
            if let Ok(session) = serde_json::from_str::<SavedSession>(&body) {
                out.push(session);
            }
        }
        out.sort_by_key(|s| std::cmp::Reverse(s.updated_unix_ms));
        Ok(out)
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn slug_id(name: &str, now: u64) -> String {
    let mut slug: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    while slug.contains("--") {
        slug = slug.replace("--", "-");
    }
    let slug = slug.trim_matches('-');
    if slug.is_empty() {
        format!("session-{now}")
    } else {
        format!("{slug}-{now}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{FolderRole, ScanRoot};
    use tempfile::tempdir;

    fn sample_config() -> ScanConfig {
        ScanConfig {
            roots: vec![ScanRoot {
                path: PathBuf::from("/home/me/Downloads"),
                role: FolderRole::CleanUp,
            }],
            excludes: vec!["*.tmp".into(), "node_modules".into()],
            min_size: 1024,
            include_hidden: false,
            follow_symlinks: false,
            cross_filesystems: false,
        }
    }

    #[test]
    fn save_list_load_delete_roundtrip() {
        let dir = tempdir().unwrap();
        let store = SessionStore::new(dir.path()).unwrap();
        let saved = store
            .save(SavedSession::new(
                "Downloads tidy-up",
                ScanMode::Identical,
                sample_config(),
            ))
            .unwrap();
        assert_eq!(store.list().unwrap().len(), 1);
        let loaded = store.load(&saved.id).unwrap();
        assert_eq!(loaded.name, "Downloads tidy-up");
        assert_eq!(loaded.config.excludes.len(), 2);
        store.delete(&saved.id).unwrap();
        assert!(store.list().unwrap().is_empty());
    }

    #[test]
    fn same_name_updates_existing() {
        let dir = tempdir().unwrap();
        let store = SessionStore::new(dir.path()).unwrap();
        let first = store
            .save(SavedSession::new(
                "Work",
                ScanMode::Identical,
                sample_config(),
            ))
            .unwrap();
        let mut next = SavedSession::new("work", ScanMode::Identical, sample_config());
        next.config.excludes.push("*.part".into());
        let updated = store.save(next).unwrap();
        assert_eq!(updated.id, first.id);
        assert_eq!(store.list().unwrap().len(), 1);
        assert_eq!(store.load(&first.id).unwrap().config.excludes.len(), 3);
    }

    #[test]
    fn persists_similar_mode_and_threshold() {
        let dir = tempdir().unwrap();
        let store = SessionStore::new(dir.path()).unwrap();
        let saved = store
            .save(SavedSession::with_threshold(
                "Photos",
                ScanMode::Similar,
                SimilarityTier::LooselySimilar.radius(),
                sample_config(),
            ))
            .unwrap();
        let loaded = store.load(&saved.id).unwrap();
        assert_eq!(loaded.mode, ScanMode::Similar);
        assert_eq!(
            loaded.similar_threshold,
            SimilarityTier::LooselySimilar.radius()
        );
        let raw = std::fs::read_to_string(store.path_for(&saved.id)).unwrap();
        assert!(
            raw.contains("\"similar_threshold\""),
            "threshold must be written to disk: {raw}"
        );
        assert!(loaded.summary_line().contains("Loosely similar"));
    }
}
