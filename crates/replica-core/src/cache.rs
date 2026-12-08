//! SQLite content-hash cache for warm identical-file rescans (M4).
//!
//! Keyed by `(dev, ino)` and valid only when `size` and `mtime_ns` still match.
//! Path: `$XDG_CACHE_HOME/replica/hashes.db` (or `~/.cache/replica/hashes.db`).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{params, Connection, OptionalExtension};
use thiserror::Error;
use tracing::{debug, warn};

use crate::model::FileEntry;

const BATCH_FLUSH: usize = 500;
const PRUNE_DAYS: u64 = 90;

#[derive(Debug, Error)]
pub enum CacheError {
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("sqlite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("could not resolve cache directory")]
    BadDir,
}

#[derive(Debug, Default, Clone)]
struct PendingEntry {
    size: u64,
    mtime_ns: i64,
    head: Option<[u8; 16]>,
    tail: Option<[u8; 16]>,
    full: Option<[u8; 32]>,
}

/// Persistent hash cache shared across parallel hash workers via interior mutexes.
pub struct HashCache {
    conn: Mutex<Connection>,
    pending: Mutex<HashMap<(u64, u64), PendingEntry>>,
}

impl HashCache {
    /// Open or create the default on-disk cache.
    pub fn open_default() -> Result<Self, CacheError> {
        Self::open(default_db_path()?)
    }

    /// Open or create a cache at an explicit path (tests use a tempfile).
    pub fn open(path: impl AsRef<Path>) -> Result<Self, CacheError> {
        let path = path.as_ref();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             PRAGMA synchronous=NORMAL;
             CREATE TABLE IF NOT EXISTS hashes (
               dev INTEGER NOT NULL,
               ino INTEGER NOT NULL,
               size INTEGER NOT NULL,
               mtime_ns INTEGER NOT NULL,
               head BLOB,
               tail BLOB,
               full BLOB,
               last_seen INTEGER NOT NULL,
               PRIMARY KEY (dev, ino)
             );",
        )?;
        Ok(Self {
            conn: Mutex::new(conn),
            pending: Mutex::new(HashMap::new()),
        })
    }

    /// Look up a cached head hash when `(size, mtime_ns)` still match.
    pub fn lookup_head(&self, file: &FileEntry) -> Option<[u8; 16]> {
        self.lookup(file).and_then(|r| r.head)
    }

    /// Look up a cached tail hash when `(size, mtime_ns)` still match.
    pub fn lookup_tail(&self, file: &FileEntry) -> Option<[u8; 16]> {
        self.lookup(file).and_then(|r| r.tail)
    }

    /// Look up a cached full BLAKE3 hash when `(size, mtime_ns)` still match.
    pub fn lookup_full(&self, file: &FileEntry) -> Option<[u8; 32]> {
        self.lookup(file).and_then(|r| r.full)
    }

    fn lookup(&self, file: &FileEntry) -> Option<PendingEntry> {
        let key = (file.dev, file.ino);
        if let Some(pending) = self.pending.lock().ok()?.get(&key) {
            if pending.size == file.size && pending.mtime_ns == file.mtime_ns {
                return Some(pending.clone());
            }
            return None;
        }
        let conn = self.conn.lock().ok()?;
        let row = conn
            .query_row(
                "SELECT size, mtime_ns, head, tail, full FROM hashes WHERE dev = ?1 AND ino = ?2",
                params![file.dev as i64, file.ino as i64],
                |row| {
                    Ok(PendingEntry {
                        size: row.get::<_, i64>(0)? as u64,
                        mtime_ns: row.get(1)?,
                        head: blob16(row.get(2)?),
                        tail: blob16(row.get(3)?),
                        full: blob32(row.get(4)?),
                    })
                },
            )
            .optional()
            .ok()?;
        let row = row?;
        if row.size != file.size || row.mtime_ns != file.mtime_ns {
            return None;
        }
        Some(row)
    }

    /// Stage a head hash for the next flush.
    pub fn store_head(&self, file: &FileEntry, head: [u8; 16]) {
        self.stage(file, |p| {
            p.head = Some(head);
        });
    }

    /// Stage a tail hash for the next flush.
    pub fn store_tail(&self, file: &FileEntry, tail: [u8; 16]) {
        self.stage(file, |p| {
            p.tail = Some(tail);
        });
    }

    /// Stage a full hash for the next flush.
    pub fn store_full(&self, file: &FileEntry, full: [u8; 32]) {
        self.stage(file, |p| {
            p.full = Some(full);
        });
    }

    fn stage(&self, file: &FileEntry, update: impl FnOnce(&mut PendingEntry)) {
        let Ok(mut pending) = self.pending.lock() else {
            return;
        };
        let entry = pending.entry((file.dev, file.ino)).or_insert(PendingEntry {
            size: file.size,
            mtime_ns: file.mtime_ns,
            head: None,
            tail: None,
            full: None,
        });
        // Identity changed — replace the staged row.
        if entry.size != file.size || entry.mtime_ns != file.mtime_ns {
            *entry = PendingEntry {
                size: file.size,
                mtime_ns: file.mtime_ns,
                head: None,
                tail: None,
                full: None,
            };
        }
        update(entry);
    }

    /// Write pending rows in batches (~500 / transaction) and bump `last_seen`.
    pub fn flush(&self) -> Result<(), CacheError> {
        let mut pending = self
            .pending
            .lock()
            .map_err(|_| CacheError::Sqlite(rusqlite::Error::InvalidQuery))?;
        if pending.is_empty() {
            return Ok(());
        }
        let now = unix_now();
        let mut conn = self
            .conn
            .lock()
            .map_err(|_| CacheError::Sqlite(rusqlite::Error::InvalidQuery))?;
        let rows: Vec<_> = pending.drain().collect();
        for chunk in rows.chunks(BATCH_FLUSH) {
            let tx = conn.transaction()?;
            {
                let mut stmt = tx.prepare(
                    "INSERT INTO hashes (dev, ino, size, mtime_ns, head, tail, full, last_seen)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                     ON CONFLICT(dev, ino) DO UPDATE SET
                       size = excluded.size,
                       mtime_ns = excluded.mtime_ns,
                       head = COALESCE(excluded.head, hashes.head),
                       tail = COALESCE(excluded.tail, hashes.tail),
                       full = COALESCE(excluded.full, hashes.full),
                       last_seen = excluded.last_seen",
                )?;
                for ((dev, ino), row) in chunk {
                    stmt.execute(params![
                        *dev as i64,
                        *ino as i64,
                        row.size as i64,
                        row.mtime_ns,
                        row.head.as_ref().map(|h| h.as_slice()),
                        row.tail.as_ref().map(|t| t.as_slice()),
                        row.full.as_ref().map(|f| f.as_slice()),
                        now as i64,
                    ])?;
                }
            }
            tx.commit()?;
        }
        debug!(count = rows.len(), "hash cache flushed");
        Ok(())
    }

    /// Drop rows not seen for more than 90 days.
    pub fn prune_unseen(&self) -> Result<usize, CacheError> {
        let cutoff = unix_now().saturating_sub(PRUNE_DAYS * 24 * 60 * 60);
        let conn = self
            .conn
            .lock()
            .map_err(|_| CacheError::Sqlite(rusqlite::Error::InvalidQuery))?;
        let n = conn.execute(
            "DELETE FROM hashes WHERE last_seen < ?1",
            params![cutoff as i64],
        )?;
        if n > 0 {
            debug!(pruned = n, "hash cache pruned");
        }
        Ok(n)
    }

    /// Touch `last_seen` for files that hit the cache without a new write.
    pub fn touch(&self, file: &FileEntry) -> Result<(), CacheError> {
        let now = unix_now();
        let conn = self
            .conn
            .lock()
            .map_err(|_| CacheError::Sqlite(rusqlite::Error::InvalidQuery))?;
        conn.execute(
            "UPDATE hashes SET last_seen = ?1 WHERE dev = ?2 AND ino = ?3 \
             AND size = ?4 AND mtime_ns = ?5",
            params![
                now as i64,
                file.dev as i64,
                file.ino as i64,
                file.size as i64,
                file.mtime_ns
            ],
        )?;
        Ok(())
    }

    /// Flush pending writes then prune stale rows. Best-effort at scan end.
    pub fn finish_scan(&self) {
        if let Err(err) = self.flush() {
            warn!(%err, "hash cache flush failed");
        }
        if let Err(err) = self.prune_unseen() {
            warn!(%err, "hash cache prune failed");
        }
    }
}

fn default_db_path() -> Result<PathBuf, CacheError> {
    let base = dirs::cache_dir().ok_or(CacheError::BadDir)?;
    Ok(base.join("replica").join("hashes.db"))
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn blob16(bytes: Option<Vec<u8>>) -> Option<[u8; 16]> {
    let bytes = bytes?;
    if bytes.len() != 16 {
        return None;
    }
    let mut out = [0u8; 16];
    out.copy_from_slice(&bytes);
    Some(out)
}

fn blob32(bytes: Option<Vec<u8>>) -> Option<[u8; 32]> {
    let bytes = bytes?;
    if bytes.len() != 32 {
        return None;
    }
    let mut out = [0u8; 32];
    out.copy_from_slice(&bytes);
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::FolderRole;
    use crate::model::RootId;
    use std::fs;
    use std::os::unix::fs::MetadataExt;
    use tempfile::tempdir;

    fn entry_for(path: &Path) -> FileEntry {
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
    fn cache_hit_after_unchanged_file() {
        let dir = tempdir().unwrap();
        let file = dir.path().join("a.bin");
        fs::write(&file, b"payload-for-cache!!").unwrap();
        let entry = entry_for(&file);
        let db = dir.path().join("hashes.db");
        let cache = HashCache::open(&db).unwrap();
        let head = [0x11u8; 16];
        cache.store_head(&entry, head);
        cache.flush().unwrap();

        let again = HashCache::open(&db).unwrap();
        assert_eq!(again.lookup_head(&entry), Some(head));
    }

    #[test]
    fn cache_miss_after_mtime_or_size_change() {
        let dir = tempdir().unwrap();
        let file = dir.path().join("b.bin");
        fs::write(&file, b"payload-for-cache!!").unwrap();
        let mut entry = entry_for(&file);
        let db = dir.path().join("hashes.db");
        let cache = HashCache::open(&db).unwrap();
        cache.store_head(&entry, [0x22u8; 16]);
        cache.flush().unwrap();

        entry.mtime_ns = entry.mtime_ns.saturating_add(1);
        assert_eq!(cache.lookup_head(&entry), None);

        entry.mtime_ns = entry.mtime_ns.saturating_sub(1);
        entry.size = entry.size.saturating_add(1);
        assert_eq!(cache.lookup_head(&entry), None);
    }

    #[test]
    fn batch_flush_writes_many_rows() {
        let dir = tempdir().unwrap();
        let db = dir.path().join("hashes.db");
        let cache = HashCache::open(&db).unwrap();
        for i in 0..520u64 {
            let entry = FileEntry {
                path: PathBuf::from(format!("/tmp/fake-{i}")),
                dev: 1,
                ino: i + 1,
                size: 100 + i,
                mtime_ns: 1_000_000 + i as i64,
                btime_ns: None,
                root: RootId(0),
                root_role: FolderRole::Normal,
            };
            let mut head = [0u8; 16];
            head[0] = (i % 255) as u8;
            cache.store_head(&entry, head);
        }
        cache.flush().unwrap();

        let reopened = HashCache::open(&db).unwrap();
        let conn = reopened.conn.lock().unwrap();
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM hashes", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 520);
    }

    #[test]
    fn merge_head_and_tail_on_flush() {
        let dir = tempdir().unwrap();
        let file = dir.path().join("c.bin");
        fs::write(&file, b"merge-head-and-tail!").unwrap();
        let entry = entry_for(&file);
        let db = dir.path().join("hashes.db");
        let cache = HashCache::open(&db).unwrap();
        let head = [0xAAu8; 16];
        let tail = [0xBBu8; 16];
        cache.store_head(&entry, head);
        cache.store_tail(&entry, tail);
        cache.flush().unwrap();
        assert_eq!(cache.lookup_head(&entry), Some(head));
        assert_eq!(cache.lookup_tail(&entry), Some(tail));
    }
}
