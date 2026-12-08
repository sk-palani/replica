//! Non-GTK destructive helpers. Trash stays in the UI via `gio::File::trash`.

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use thiserror::Error;

use crate::model::FileEntry;
use crate::verify::{contents_still_match, entry_unchanged};

#[derive(Debug, Error)]
pub enum ActionError {
    #[error("file changed since scan: {0}")]
    Changed(PathBuf),
    #[error("contents no longer match kept copy: {0}")]
    ContentMismatch(PathBuf),
    #[error("hard links require the same disk")]
    DifferentDisk,
    #[error("nothing to replace")]
    Empty,
    #[error("destination is not a directory: {0}")]
    BadDestination(PathBuf),
    #[error("io error on {path}: {source}")]
    Io {
        path: PathBuf,
        source: std::io::Error,
    },
}

/// One successfully relocated file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MovedFile {
    pub from: PathBuf,
    pub to: PathBuf,
    pub size: u64,
}

/// Result of moving selected copies under a destination root.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MoveOutcome {
    pub moved: Vec<MovedFile>,
    pub skipped: Vec<PathBuf>,
}

/// Replace selected copies with hard links to `keep` (same filesystem only).
///
/// Flow: re-stat → re-verify → link to temp next to target → atomic rename.
pub fn replace_with_hard_links(
    keep: &FileEntry,
    copies: &[FileEntry],
) -> Result<Vec<PathBuf>, ActionError> {
    if copies.is_empty() {
        return Err(ActionError::Empty);
    }
    // Device ids come from the scan; reject mixed disks before touching the filesystem.
    if copies.iter().any(|c| c.dev != keep.dev) {
        return Err(ActionError::DifferentDisk);
    }
    if !entry_unchanged(keep) {
        return Err(ActionError::Changed(keep.path.clone()));
    }
    for copy in copies {
        if !entry_unchanged(copy) {
            return Err(ActionError::Changed(copy.path.clone()));
        }
        if !contents_still_match(keep, copy) {
            return Err(ActionError::ContentMismatch(copy.path.clone()));
        }
    }

    let mut replaced = Vec::with_capacity(copies.len());
    for copy in copies {
        hard_link_replace(&keep.path, &copy.path)?;
        replaced.push(copy.path.clone());
    }
    Ok(replaced)
}

fn hard_link_replace(keep: &Path, target: &Path) -> Result<(), ActionError> {
    let parent = target.parent().unwrap_or_else(|| Path::new("."));
    let name = target
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("replica-link");
    let tmp = parent.join(format!(".{name}.replica-link-tmp"));
    if tmp.exists() {
        let _ = fs::remove_file(&tmp);
    }
    fs::hard_link(keep, &tmp).map_err(|source| ActionError::Io {
        path: tmp.clone(),
        source,
    })?;
    fs::rename(&tmp, target).map_err(|source| {
        let _ = fs::remove_file(&tmp);
        ActionError::Io {
            path: target.to_path_buf(),
            source,
        }
    })?;
    Ok(())
}

/// Paths that are safe to trash from a group given current selection + verify.
pub fn collect_trash_candidates<'a>(
    keep: &FileEntry,
    selected: impl IntoIterator<Item = &'a FileEntry>,
) -> (Vec<&'a FileEntry>, Vec<PathBuf>) {
    let mut ok = Vec::new();
    let mut skipped = Vec::new();
    for file in selected {
        if !entry_unchanged(file) {
            skipped.push(file.path.clone());
            continue;
        }
        if !contents_still_match(keep, file) {
            skipped.push(file.path.clone());
            continue;
        }
        ok.push(file);
    }
    (ok, skipped)
}

/// Longest common directory prefix of scan roots, or `None` when only `/` (or empty).
///
/// Used so Move-to-Folder can keep paths relative when everything lives under one tree
/// (e.g. `/home/me/Pictures`). Mixed trees (home + USB) return `None`.
pub fn shared_scan_root(roots: &[impl AsRef<Path>]) -> Option<PathBuf> {
    let mut iter = roots.iter().map(|r| r.as_ref());
    let first = iter.next()?.to_path_buf();
    let mut common = first;
    for root in iter {
        common = common_path_prefix(&common, root)?;
    }
    if common.as_os_str().is_empty() || common == Path::new("/") {
        None
    } else {
        Some(common)
    }
}

fn common_path_prefix(a: &Path, b: &Path) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    let mut matched = false;
    for (ca, cb) in a.components().zip(b.components()) {
        if ca != cb {
            break;
        }
        out.push(ca.as_os_str());
        matched = true;
    }
    if matched {
        Some(out)
    } else {
        None
    }
}

/// DECISION: When all scan roots share a folder and `dest_root` is under it, recreate
/// paths relative to that shared root (no `/home/…` prefix). Otherwise (USB dest, or
/// mixed home+USB scan roots) recreate the absolute path with leading `/` stripped.
///
/// Same-root: `/home/me/Pictures/Cleanup` + `/home/me/Pictures/Screenshots/a.png`
///   → `/home/me/Pictures/Cleanup/Screenshots/a.png`
/// Cross-root: `/media/usb` + `/home/me/Pictures/a.png`
///   → `/media/usb/home/me/Pictures/a.png`
pub fn recreate_path_under(
    dest_root: &Path,
    source: &Path,
    scan_roots: &[impl AsRef<Path>],
) -> PathBuf {
    if let Some(shared) = shared_scan_root(scan_roots) {
        if dest_root.starts_with(&shared) {
            if let Ok(rel) = source.strip_prefix(&shared) {
                if !rel.as_os_str().is_empty() {
                    return dest_root.join(rel);
                }
            }
        }
    }
    let relative = source.strip_prefix("/").unwrap_or(source);
    dest_root.join(relative)
}

/// Move selected copies under `dest_root`, recreating each path (see [`recreate_path_under`]).
///
/// Re-stats (and re-verifies against `keep` when provided) before each move.
/// Same-FS uses `rename`; cross-FS copies then removes the source. Skips changed
/// files instead of failing the whole batch.
pub fn move_selected_to_folder(
    keep: Option<&FileEntry>,
    selected: &[FileEntry],
    dest_root: &Path,
    scan_roots: &[impl AsRef<Path>],
) -> Result<MoveOutcome, ActionError> {
    if !dest_root.is_dir() {
        return Err(ActionError::BadDestination(dest_root.to_path_buf()));
    }
    if let Some(keep) = keep {
        if !entry_unchanged(keep) {
            return Err(ActionError::Changed(keep.path.clone()));
        }
    }

    let mut outcome = MoveOutcome::default();
    for file in selected {
        if !entry_unchanged(file) {
            outcome.skipped.push(file.path.clone());
            continue;
        }
        if let Some(keep) = keep {
            if !contents_still_match(keep, file) {
                outcome.skipped.push(file.path.clone());
                continue;
            }
        }

        let dest = recreate_path_under(dest_root, &file.path, scan_roots);
        match relocate_file(&file.path, &dest) {
            Ok(()) => outcome.moved.push(MovedFile {
                from: file.path.clone(),
                to: dest,
                size: file.size,
            }),
            Err(ActionError::Changed(path)) => outcome.skipped.push(path),
            Err(err) => {
                // Soft-skip IO races; surface hard destination problems.
                if matches!(err, ActionError::BadDestination(_)) {
                    return Err(err);
                }
                outcome.skipped.push(file.path.clone());
                tracing::warn!(error = %err, path = %file.path.display(), "move skipped");
            }
        }
    }
    Ok(outcome)
}

fn relocate_file(src: &Path, dest: &Path) -> Result<(), ActionError> {
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|source| ActionError::Io {
            path: parent.to_path_buf(),
            source,
        })?;
    }
    // Re-stat once more immediately before the rename/copy.
    if !src.is_file() {
        return Err(ActionError::Changed(src.to_path_buf()));
    }
    match fs::rename(src, dest) {
        Ok(()) => Ok(()),
        Err(err) if is_cross_device(&err) => {
            fs::copy(src, dest).map_err(|source| ActionError::Io {
                path: dest.to_path_buf(),
                source,
            })?;
            fs::remove_file(src).map_err(|source| ActionError::Io {
                path: src.to_path_buf(),
                source,
            })?;
            Ok(())
        }
        Err(source) => Err(ActionError::Io {
            path: dest.to_path_buf(),
            source,
        }),
    }
}

fn is_cross_device(err: &std::io::Error) -> bool {
    err.kind() == ErrorKind::CrossesDevices || err.raw_os_error() == Some(18) // EXDEV on Linux
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::FolderRole;
    use crate::model::RootId;
    use std::os::unix::fs::MetadataExt;
    use tempfile::tempdir;

    fn entry(path: &Path) -> FileEntry {
        let meta = fs::metadata(path).unwrap();
        use crate::verify::entry_unchanged;
        let e = FileEntry {
            path: path.to_path_buf(),
            dev: meta.dev(),
            ino: meta.ino(),
            size: meta.len(),
            mtime_ns: {
                meta.mtime()
                    .saturating_mul(1_000_000_000)
                    .saturating_add(meta.mtime_nsec())
            },
            btime_ns: None,
            root: RootId(0),
            root_role: FolderRole::Normal,
        };
        assert!(entry_unchanged(&e));
        e
    }

    #[test]
    fn hard_link_replace_same_inode() {
        let dir = tempdir().unwrap();
        let keep = dir.path().join("keep.bin");
        let copy = dir.path().join("copy.bin");
        fs::write(&keep, b"shared-payload!!").unwrap();
        fs::write(&copy, b"shared-payload!!").unwrap();
        let keep_e = entry(&keep);
        let copy_e = entry(&copy);
        assert_ne!(keep_e.ino, copy_e.ino);
        replace_with_hard_links(&keep_e, &[copy_e]).unwrap();
        let keep_meta = fs::metadata(&keep).unwrap();
        let copy_meta = fs::metadata(&copy).unwrap();
        assert_eq!(keep_meta.ino(), copy_meta.ino());
        assert_eq!(fs::read(&copy).unwrap(), b"shared-payload!!");
    }

    #[test]
    fn refuses_cross_device() {
        let dir = tempdir().unwrap();
        let keep = dir.path().join("keep.bin");
        let copy = dir.path().join("copy.bin");
        fs::write(&keep, b"x").unwrap();
        fs::write(&copy, b"x").unwrap();
        let mut keep_e = entry(&keep);
        let copy_e = entry(&copy);
        keep_e.dev = copy_e.dev.wrapping_add(1);
        let err = replace_with_hard_links(&keep_e, &[copy_e]).unwrap_err();
        assert!(matches!(err, ActionError::DifferentDisk));
    }

    #[test]
    fn recreate_path_strips_leading_root_when_dest_outside_scan_tree() {
        let dest = Path::new("/media/Cleanup");
        let src = Path::new("/home/skpalani/Backup/a.jar");
        let roots = [PathBuf::from("/home/skpalani/Backup")];
        assert_eq!(
            recreate_path_under(dest, src, &roots),
            PathBuf::from("/media/Cleanup/home/skpalani/Backup/a.jar")
        );
    }

    #[test]
    fn recreate_path_relative_when_dest_under_shared_scan_root() {
        let roots = [
            PathBuf::from("/home/skpalani/Pictures/Screenshots"),
            PathBuf::from("/home/skpalani/Pictures/wallpaper"),
        ];
        assert_eq!(
            shared_scan_root(&roots).as_deref(),
            Some(Path::new("/home/skpalani/Pictures"))
        );
        let dest = Path::new("/home/skpalani/Pictures/Cleanup");
        let src = Path::new("/home/skpalani/Pictures/Screenshots/a.png");
        assert_eq!(
            recreate_path_under(dest, src, &roots),
            PathBuf::from("/home/skpalani/Pictures/Cleanup/Screenshots/a.png")
        );
    }

    #[test]
    fn recreate_path_full_when_scan_roots_mix_usb() {
        let roots = [
            PathBuf::from("/home/skpalani/Pictures"),
            PathBuf::from("/media/usb/Photos"),
        ];
        assert!(shared_scan_root(&roots).is_none());
        let dest = Path::new("/media/usb/Cleanup");
        let src = Path::new("/home/skpalani/Pictures/a.png");
        assert_eq!(
            recreate_path_under(dest, src, &roots),
            PathBuf::from("/media/usb/Cleanup/home/skpalani/Pictures/a.png")
        );
    }

    #[test]
    fn move_selected_recreates_tree_under_dest() {
        let dir = tempdir().unwrap();
        let pictures = dir.path().join("Pictures");
        let src_root = pictures.join("Backup");
        fs::create_dir_all(&src_root).unwrap();
        let keep = src_root.join("keep.bin");
        let copy = src_root.join("copy.bin");
        fs::write(&keep, b"same-payload-bytes").unwrap();
        fs::write(&copy, b"same-payload-bytes").unwrap();
        let dest = pictures.join("Cleanup");
        fs::create_dir_all(&dest).unwrap();

        let keep_e = entry(&keep);
        let copy_e = entry(&copy);
        let roots = [pictures.clone()];
        let out = move_selected_to_folder(Some(&keep_e), &[copy_e.clone()], &dest, &roots).unwrap();
        assert_eq!(out.moved.len(), 1);
        assert!(out.skipped.is_empty());
        let expected = recreate_path_under(&dest, &copy, &roots);
        assert_eq!(
            expected,
            dest.join("Backup/copy.bin"),
            "same-tree move should not prepend the shared root"
        );
        assert_eq!(out.moved[0].to, expected);
        assert!(!copy.exists());
        assert!(expected.exists());
        assert_eq!(fs::read(&expected).unwrap(), b"same-payload-bytes");
        assert!(keep.exists());
    }

    #[test]
    fn move_skips_changed_file() {
        let dir = tempdir().unwrap();
        let keep = dir.path().join("keep.bin");
        let copy = dir.path().join("copy.bin");
        fs::write(&keep, b"same-payload-bytes").unwrap();
        fs::write(&copy, b"same-payload-bytes").unwrap();
        let dest = dir.path().join("Cleanup");
        fs::create_dir_all(&dest).unwrap();

        let keep_e = entry(&keep);
        let mut copy_e = entry(&copy);
        copy_e.mtime_ns = copy_e.mtime_ns.saturating_add(1);
        let roots = [dir.path().to_path_buf()];
        let out = move_selected_to_folder(Some(&keep_e), &[copy_e.clone()], &dest, &roots).unwrap();
        assert!(out.moved.is_empty());
        assert_eq!(out.skipped, vec![copy_e.path]);
        assert!(copy.exists());
    }
}
