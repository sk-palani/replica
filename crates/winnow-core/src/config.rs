//! Scan inputs: roots, roles, excludes, options.

use std::path::{Path, PathBuf};

use globset::{Glob, GlobBuilder, GlobSet, GlobSetBuilder};
use thiserror::Error;

/// Role of a scanned root folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FolderRole {
    /// Never remove files under this root.
    Keep,
    Normal,
    /// Prefer removing duplicates from here.
    CleanUp,
}

/// One folder to scan.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ScanRoot {
    pub path: PathBuf,
    pub role: FolderRole,
}

/// Options for an identical-files scan.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ScanConfig {
    pub roots: Vec<ScanRoot>,
    /// gitignore-like patterns. Matching dirs are not entered; matching files are skipped.
    pub excludes: Vec<String>,
    /// Skip files smaller than this (bytes). Default 1024.
    pub min_size: u64,
    /// Include names starting with `.`.
    pub include_hidden: bool,
    /// Follow symbolic links (off by default — safety rule).
    pub follow_symlinks: bool,
    /// Descend into other mounted filesystems.
    pub cross_filesystems: bool,
}

impl Default for ScanConfig {
    fn default() -> Self {
        Self {
            roots: Vec::new(),
            excludes: Vec::new(),
            min_size: 1024,
            include_hidden: false,
            follow_symlinks: false,
            cross_filesystems: false,
        }
    }
}

#[derive(Debug, Error)]
pub enum ExcludeError {
    #[error("invalid exclude pattern `{pattern}`: {source}")]
    Invalid {
        pattern: String,
        source: globset::Error,
    },
}

/// Compiled exclude matcher.
#[derive(Debug, Clone)]
pub struct ExcludeSet {
    set: GlobSet,
    patterns: Vec<String>,
}

impl ExcludeSet {
    pub fn compile(patterns: &[String]) -> Result<Self, ExcludeError> {
        let mut builder = GlobSetBuilder::new();
        let mut normalized = Vec::with_capacity(patterns.len());
        for raw in patterns {
            let pattern = expand_home(raw);
            let glob = build_glob(&pattern).map_err(|source| ExcludeError::Invalid {
                pattern: raw.clone(),
                source,
            })?;
            builder.add(glob);
            normalized.push(pattern);
        }
        let set = builder.build().map_err(|source| ExcludeError::Invalid {
            pattern: "<set>".into(),
            source,
        })?;
        Ok(Self {
            set,
            patterns: normalized,
        })
    }

    pub fn is_empty(&self) -> bool {
        self.patterns.is_empty()
    }

    /// True if `path` matches any exclude pattern.
    pub fn matches(&self, path: &Path) -> bool {
        if self.patterns.is_empty() {
            return false;
        }
        self.set.is_match(path) || path.file_name().is_some_and(|name| self.set.is_match(name))
    }

    pub fn patterns(&self) -> &[String] {
        &self.patterns
    }
}

fn expand_home(pattern: &str) -> String {
    if let Some(rest) = pattern.strip_prefix("~/") {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home)
                .join(rest)
                .to_string_lossy()
                .into_owned();
        }
    }
    if pattern == "~" {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).to_string_lossy().into_owned();
        }
    }
    pattern.to_string()
}

fn build_glob(pattern: &str) -> Result<Glob, globset::Error> {
    // Name-only patterns (no slash) match at any depth.
    let adjusted = if pattern.contains('/') {
        pattern.to_string()
    } else {
        format!("**/{pattern}")
    };
    GlobBuilder::new(&adjusted).literal_separator(true).build()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn name_only_pattern_matches_nested() {
        let set = ExcludeSet::compile(&["node_modules".into()]).unwrap();
        assert!(set.matches(Path::new("/a/node_modules")));
        assert!(set.matches(Path::new("/a/b/node_modules")));
        assert!(set.matches(Path::new("node_modules")));
        assert!(!set.matches(Path::new("/a/node_modules_bak")));
    }

    #[test]
    fn double_star_and_extension() {
        let set = ExcludeSet::compile(&["**/.git".into(), "*.tmp".into()]).unwrap();
        assert!(set.matches(Path::new("/proj/.git")));
        assert!(set.matches(Path::new("/proj/src/.git")));
        assert!(set.matches(Path::new("/tmp/foo.tmp")));
        assert!(!set.matches(Path::new("/tmp/foo.txt")));
    }
}
