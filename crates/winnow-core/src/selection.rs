//! Manual selection helpers with safety rules (SPEC §2).
//!
//! “Select all but kept” uses Keep-folder first, then the cleanest file name
//! (SPEC Smart Select name rule), so originals beat `(Copy)` / `(1)` variants.

use std::path::Path;

use thiserror::Error;

use crate::config::FolderRole;
use crate::model::DuplicateGroup;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum SelectionError {
    #[error("cannot select files inside a Keep folder")]
    KeepFolder,
    #[error("at least one copy in a group must remain unselected")]
    WouldSelectAll,
    #[error("file is not in this group")]
    NotInGroup,
}

/// Whether every selected copy (and the kept survivor) share one device id.
pub fn same_disk_for_selection(group: &DuplicateGroup) -> bool {
    let mut devices = group
        .files
        .iter()
        .filter(|m| m.selected)
        .map(|m| m.file.dev)
        .collect::<Vec<_>>();
    if devices.is_empty() {
        return false;
    }
    // Survivor: first unselected member (prefer Keep role).
    if let Some(keep) = survivor(group) {
        devices.push(keep.file.dev);
    }
    let first = devices[0];
    devices.iter().all(|d| *d == first)
}

/// Prefer an unselected Keep-folder file, else the first unselected path.
pub fn survivor(group: &DuplicateGroup) -> Option<&crate::model::GroupMember> {
    group
        .files
        .iter()
        .find(|m| !m.selected && m.file.root_role == FolderRole::Keep)
        .or_else(|| group.files.iter().find(|m| !m.selected))
}

/// Bytes that would be freed if current selections are removed.
pub fn selected_reclaimable(groups: &[DuplicateGroup]) -> u64 {
    groups
        .iter()
        .map(|g| {
            g.files
                .iter()
                .filter(|m| m.selected)
                .map(|m| m.file.size)
                .sum::<u64>()
        })
        .sum()
}

pub fn selected_count(groups: &[DuplicateGroup]) -> usize {
    groups
        .iter()
        .flat_map(|g| g.files.iter())
        .filter(|m| m.selected)
        .count()
}

/// Set selection for one path. Enforces Keep-folder and “never all selected”.
pub fn set_selected(
    group: &mut DuplicateGroup,
    path: &Path,
    selected: bool,
) -> Result<(), SelectionError> {
    let idx = group
        .files
        .iter()
        .position(|m| m.file.path == path)
        .ok_or(SelectionError::NotInGroup)?;

    if selected {
        if group.files[idx].file.root_role == FolderRole::Keep {
            return Err(SelectionError::KeepFolder);
        }
        let others_unselected = group
            .files
            .iter()
            .enumerate()
            .any(|(i, m)| i != idx && !m.selected);
        if !others_unselected {
            return Err(SelectionError::WouldSelectAll);
        }
    }

    group.files[idx].selected = selected;
    Ok(())
}

/// Select every removable copy, leaving one survivor.
///
/// Survivor order: Keep-folder file → cleanest file name → Normal over Clean up.
pub fn select_all_but_survivor(group: &mut DuplicateGroup) {
    let keep_idx = best_survivor_index(group);
    for (i, member) in group.files.iter_mut().enumerate() {
        member.selected = !(i == keep_idx || member.file.root_role == FolderRole::Keep);
    }
    // Safety: never select every copy.
    if group.files.iter().all(|m| m.selected) {
        if let Some(first) = group.files.first_mut() {
            first.selected = false;
        }
    }
}

fn best_survivor_index(group: &DuplicateGroup) -> usize {
    if let Some(i) = group
        .files
        .iter()
        .position(|m| m.file.root_role == FolderRole::Keep)
    {
        return i;
    }
    group
        .files
        .iter()
        .enumerate()
        .min_by_key(|(idx, member)| {
            let name = member
                .file
                .path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("");
            let role_rank = match member.file.root_role {
                FolderRole::Keep => 0u8,
                FolderRole::Normal => 1,
                FolderRole::CleanUp => 2,
            };
            (
                name_penalty(name),
                role_rank,
                name.to_ascii_lowercase(),
                *idx,
            )
        })
        .map(|(i, _)| i)
        .unwrap_or(0)
}

/// Higher = dirtier name. Used by “Select all but kept” and later Smart Select.
pub fn name_penalty(file_name: &str) -> u32 {
    let lower = file_name.to_ascii_lowercase();
    let stem = match lower.rsplit_once('.') {
        Some((s, _)) if !s.is_empty() => s,
        _ => lower.as_str(),
    };

    let mut penalty = 0u32;

    if stem.contains("copy of ") {
        penalty += 100;
    }
    if contains_copy_marker(stem) {
        penalty += 80;
    }
    if stem.contains(" - copy") || stem.contains("-copy") || stem.contains("_copy") {
        penalty += 70;
    }
    if has_parenthetical_number(stem) {
        penalty += 40;
    }
    if has_trailing_numeric_suffix(stem) {
        penalty += 30;
    }

    penalty
}

fn contains_copy_marker(stem: &str) -> bool {
    // " (copy)", " (copy 2)", "(copy)", " copy 3"
    if stem.contains("(copy)") {
        return true;
    }
    if let Some(i) = stem.find("(copy ") {
        let rest = &stem[i + "(copy ".len()..];
        return rest.starts_with(|c: char| c.is_ascii_digit()) && rest.contains(')');
    }
    false
}

fn has_parenthetical_number(stem: &str) -> bool {
    // "file (1)", "file (12)"
    let Some(start) = stem.rfind(" (") else {
        return false;
    };
    let inner = &stem[start + 2..];
    let Some(end) = inner.find(')') else {
        return false;
    };
    let num = &inner[..end];
    !num.is_empty() && num.chars().all(|c| c.is_ascii_digit())
}

fn has_trailing_numeric_suffix(stem: &str) -> bool {
    // "file_2", "file-3" (not "file-final")
    let bytes = stem.as_bytes();
    let mut i = bytes.len();
    if i == 0 {
        return false;
    }
    while i > 0 && bytes[i - 1].is_ascii_digit() {
        i -= 1;
    }
    if i == bytes.len() || i == 0 {
        return false;
    }
    matches!(bytes[i - 1], b'_' | b'-') && i < bytes.len()
}

/// Clear all selections in a group.
pub fn clear_selection(group: &mut DuplicateGroup) {
    for member in &mut group.files {
        member.selected = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{FileEntry, GroupId, GroupKind, GroupMember, RootId};
    use std::path::PathBuf;

    fn member(path: &str, role: FolderRole, selected: bool) -> GroupMember {
        GroupMember {
            file: FileEntry {
                path: PathBuf::from(path),
                dev: 1,
                ino: 1,
                size: 10,
                mtime_ns: 0,
                btime_ns: None,
                root: RootId(0),
                root_role: role,
            },
            selected,
        }
    }

    fn group(files: Vec<GroupMember>) -> DuplicateGroup {
        DuplicateGroup {
            id: GroupId(1),
            kind: GroupKind::Identical,
            reclaimable_bytes: 10,
            files,
        }
    }

    #[test]
    fn refuses_selecting_keep_and_all() {
        let mut g = group(vec![
            member("/keep/a", FolderRole::Keep, false),
            member("/other/b", FolderRole::Normal, false),
        ]);
        assert_eq!(
            set_selected(&mut g, Path::new("/keep/a"), true),
            Err(SelectionError::KeepFolder)
        );
        set_selected(&mut g, Path::new("/other/b"), true).unwrap();
        assert!(g.files[1].selected);
        let mut solo = group(vec![member("/a", FolderRole::Normal, false)]);
        assert_eq!(
            set_selected(&mut solo, Path::new("/a"), true),
            Err(SelectionError::WouldSelectAll)
        );
    }

    #[test]
    fn select_all_but_survivor_keeps_keep_folder() {
        let mut g = group(vec![
            member("/keep/a", FolderRole::Keep, false),
            member("/c/b", FolderRole::CleanUp, false),
            member("/n/c", FolderRole::Normal, false),
        ]);
        select_all_but_survivor(&mut g);
        assert!(!g.files[0].selected);
        assert!(g.files[1].selected);
        assert!(g.files[2].selected);
    }

    #[test]
    fn select_all_prefers_cleanest_name() {
        let mut g = group(vec![
            member(
                "/home/me/Downloads/claude-desktop_amd64 (Copy 2).deb",
                FolderRole::Normal,
                false,
            ),
            member(
                "/home/me/Downloads/claude-desktop_amd64 (Copy).deb",
                FolderRole::Normal,
                false,
            ),
            member(
                "/home/me/Downloads/claude-desktop_amd64.deb",
                FolderRole::Normal,
                false,
            ),
        ]);
        select_all_but_survivor(&mut g);
        let kept: Vec<_> = g
            .files
            .iter()
            .filter(|m| !m.selected)
            .map(|m| {
                m.file
                    .path
                    .file_name()
                    .unwrap()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        assert_eq!(kept, vec!["claude-desktop_amd64.deb".to_string()]);
        assert_eq!(g.files.iter().filter(|m| m.selected).count(), 2);
    }

    #[test]
    fn name_penalty_ranks_original_cleanest() {
        assert!(name_penalty("photo.jpg") < name_penalty("photo (Copy).jpg"));
        assert!(name_penalty("photo.jpg") < name_penalty("photo (1).jpg"));
        assert!(name_penalty("photo.jpg") < name_penalty("Copy of photo.jpg"));
        assert!(name_penalty("photo.jpg") < name_penalty("photo_2.jpg"));
        assert!(
            name_penalty("claude-desktop_amd64.deb")
                < name_penalty("claude-desktop_amd64 (Copy 2).deb")
        );
    }

    #[test]
    fn same_disk_detection() {
        let mut g = group(vec![
            member("/a", FolderRole::Normal, false),
            member("/b", FolderRole::Normal, true),
        ]);
        g.files[1].file.dev = 2;
        assert!(!same_disk_for_selection(&g));
        g.files[1].file.dev = 1;
        assert!(same_disk_for_selection(&g));
    }
}
