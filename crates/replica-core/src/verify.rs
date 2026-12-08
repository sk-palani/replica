//! Re-stat / re-hash checks before destructive actions (SPEC §2.4).

use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use blake3::Hasher as Blake3;

use crate::model::FileEntry;

const FULL_BUF: usize = 1024 * 1024;

/// True when size, mtime and inode still match the scanned entry.
pub fn entry_unchanged(entry: &FileEntry) -> bool {
    let Ok(meta) = fs::metadata(&entry.path) else {
        return false;
    };
    meta.len() == entry.size
        && meta.ino() == entry.ino
        && meta.dev() == entry.dev
        && mtime_ns(&meta) == entry.mtime_ns
}

fn mtime_ns(meta: &fs::Metadata) -> i64 {
    meta.mtime()
        .saturating_mul(1_000_000_000)
        .saturating_add(meta.mtime_nsec())
}

/// Full BLAKE3 digest of a path, if readable.
pub fn content_digest(path: &Path) -> Option<[u8; 32]> {
    let mut file = fs::File::open(path).ok()?;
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

/// Identical-mode check: kept and candidate still match byte-for-byte (via digest).
pub fn contents_still_match(keep: &FileEntry, other: &FileEntry) -> bool {
    if !entry_unchanged(keep) || !entry_unchanged(other) {
        return false;
    }
    if keep.size != other.size {
        return false;
    }
    match (content_digest(&keep.path), content_digest(&other.path)) {
        (Some(a), Some(b)) => a == b,
        _ => false,
    }
}

/// Stream-compare two paths of known size (stops early on mismatch).
pub fn files_equal(a: &Path, b: &Path, size: u64) -> bool {
    let Ok(mut fa) = fs::File::open(a) else {
        return false;
    };
    let Ok(mut fb) = fs::File::open(b) else {
        return false;
    };
    let mut ba = vec![0u8; FULL_BUF];
    let mut bb = vec![0u8; FULL_BUF];
    let mut remaining = size;
    while remaining > 0 {
        let want = FULL_BUF.min(remaining as usize);
        let Ok(na) = fa.read(&mut ba[..want]) else {
            return false;
        };
        let Ok(nb) = fb.read(&mut bb[..want]) else {
            return false;
        };
        if na != nb || ba[..na] != bb[..nb] {
            return false;
        }
        if na == 0 {
            break;
        }
        remaining -= na as u64;
    }
    let _ = (fa.seek(SeekFrom::End(0)), fb.seek(SeekFrom::End(0)));
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::FolderRole;
    use crate::model::RootId;
    use std::io::Write;
    use tempfile::tempdir;

    fn entry_from(path: &Path) -> FileEntry {
        let meta = fs::metadata(path).unwrap();
        FileEntry {
            path: path.to_path_buf(),
            dev: meta.dev(),
            ino: meta.ino(),
            size: meta.len(),
            mtime_ns: mtime_ns(&meta),
            btime_ns: None,
            root: RootId(0),
            root_role: FolderRole::Normal,
        }
    }

    #[test]
    fn detects_changed_file() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("f.bin");
        fs::write(&path, b"one").unwrap();
        let entry = entry_from(&path);
        assert!(entry_unchanged(&entry));
        let mut f = fs::OpenOptions::new().write(true).open(&path).unwrap();
        f.write_all(b"two").unwrap();
        f.flush().unwrap();
        // size/mtime likely changed
        assert!(!entry_unchanged(&entry));
    }

    #[test]
    fn matching_contents() {
        let dir = tempdir().unwrap();
        let a = dir.path().join("a");
        let b = dir.path().join("b");
        fs::write(&a, b"payload-xyz").unwrap();
        fs::write(&b, b"payload-xyz").unwrap();
        let ea = entry_from(&a);
        let eb = entry_from(&b);
        assert!(contents_still_match(&ea, &eb));
        fs::write(&b, b"payload-zzz").unwrap();
        let eb2 = entry_from(&b);
        assert!(!contents_still_match(&ea, &eb2));
    }
}
