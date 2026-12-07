# Replica — Architecture

How the app is structured. Product behaviour is in [`SPEC.md`](SPEC.md). Setup: [`DEVELOPMENT.md`](DEVELOPMENT.md).

---

## 1. Stack

| Area | Choice |
|---|---|
| Language | Rust (stable) |
| UI | GTK 4, libadwaita ≥ 1.7, Blueprint (`.blp`) |
| Build | Cargo workspace + Meson (GResources, i18n, install). Flatpak for release |
| Parallelism | `rayon` + I/O worker threads |
| UI ↔ engine | `async-channel` → GLib main loop |
| Walk | `jwalk` with prune in `process_read_dir` |
| Excludes | `globset` (one compiled matcher) |
| Hash | xxh3-128 (head/tail), BLAKE3 (full) |
| Cache | `rusqlite` bundled, WAL |
| Images | `image`, `image_hasher`, `kamadak-exif`, `turbojpeg` (optional `libheif-rs`) |
| FS | `rustix` (`statx`, `fadvise`) |
| Errors | `thiserror` (core), `anyhow` (app), `tracing` |
| Tests | built-in, `tempfile`, `proptest` |
| Later | FFmpeg frames, `ort` for optional local AI |

`replica-core` has **no** GTK/GLib dependency.

---

## 2. Layout

```
replica/
├── Cargo.toml                 # workspace
├── meson.build
├── build-aux/                 # Flatpak manifest — human only
├── data/                      # desktop, metainfo, gschema, icons
├── crates/
│   ├── replica-core/          # engine, headless tests
│   │   └── src/               # config, walk, exact, similar, cache,
│   │                          # select, actions, device, events
│   ├── replica-cli/           # headless CLI
│   └── replica-gtk/           # app: pages, widgets, dialogs, ui/*.blp
├── docs/                      # SPEC, ARCHITECTURE, screens
└── tests/fixtures/            # generated trees, not committed binaries
```

---

## 3. Threads and events

```
 GTK main thread                         replica-core workers
 ───────────────                         ───────────────────
 Pages / widgets ── ScanConfig ──▶ Scanner::start → ScanHandle
        ▲                               walk → size → hash → group
        └──── ScanEvent ◀────────────── (rayon + I/O threads)
              ≤ 10 batches / second
```

`ScanHandle`: `pause()`, `resume()`, `cancel()` — flags checked between files (and every 8 MB in large files).

```rust
pub enum ScanEvent {
    StageChanged { stage: Stage, index: u8, total: u8 },
    Progress { done: u64, total: u64, bytes_done: u64, eta_secs: Option<u64> },
    CurrentFile { path: PathBuf },       // sampled
    GroupsFound(Vec<DuplicateGroup>),  // batched
    GroupUpdated(DuplicateGroup),
    Warning(ScanWarning),
    Finished(ScanSummary),
    Cancelled,
}
```

Core sends freely. One coalescer thread flushes about every 100 ms.

### Core model (sketch)

```rust
FileEntry { path, dev, ino, size, mtime_ns, btime_ns, root }
FolderRole { Keep, Normal, CleanUp }
DuplicateGroup { id, kind, files, reclaimable_bytes }
GroupMember { file, similarity, image, selected, decision, manual }
```

---

## 4. Engine

### Walk and excludes
- Roots with roles; exclude patterns; options: min size (1 KB), hidden off, symlinks off, cross-fs off.
- gitignore-like: `*`, `**`, `~/`, name-only patterns match any depth.
- Prune directories before descending. Always skip `/proc`, `/sys`, `/dev`, app/Flatpak caches, Trash.
- Setup shows live match counts (cheap capped walk). Suggestion chips: `.cache`, `Trash`, `*.part`, `__pycache__`, `Steam`, `.git`, `node_modules`.
- Zero-byte files ignored in Identical mode.

### Identical funnel

| Stage | Work |
|---|---|
| Walk | `statx` metadata |
| Group by size | drop unique sizes |
| Collapse hard links | same `(dev, ino)` |
| Head hash | first 4 KB, xxh3-128 |
| Tail hash | last 4 KB, xxh3-128 |
| Full hash | BLAKE3, 1 MB buffer |
| Pairs shortcut | exactly 2 files → stream compare, stop early |

SSD/NVMe: 8–16 parallel readers. HDD: one reader per disk, order by inode. `posix_fadvise(SEQUENTIAL)` then `DONTNEED`.

### Cache
`$XDG_CACHE_HOME/replica/hashes.db`. Valid when `(dev, ino, size, mtime_ns)` match. Drop unseen after 90 days. Batch inserts (~500 / txn).

### Similar images
- JPEG/PNG/WebP/TIFF/GIF; HEIC optional; RAW via embedded preview if present.
- Decode cheap (JPEG 1/8, EXIF thumb ≥ 160 px). Orient before hash.
- dHash default; pHash in Accurate mode. BK-tree on Hamming distance — no all-pairs.
- Thresholds: Nearly identical 2 · Very similar 5 (default) · Similar 8 · Loosely similar 12.
- Cluster around a reference (highest res, then size). `% alike` = `round(100 × (1 − d/64))`.
- Results slider regroups from cache (&lt; 200 ms target for 100k). Keep ticks; kept stays unticked; only in-threshold photos stay in the group.

### Performance (NVMe laptop, ~200k files)
- Walk + size group &lt; 10 s. Warm rescan &lt; 15 s total.
- UI frame &lt; 16 ms. No heavy work on the main thread.

---

## 5. Testing

- Fixtures: identical copies, same-size different content, hard links, symlinks, loops, empty/unreadable/excluded, resized/recompressed/EXIF/rotated images.
- Unit: funnel stages, globs, name scorer, each Smart Select rule.
- Property: every rule chain leaves ≥ 1 unselected and never selects Keep-folder files.
- Actions: trash/undo; skip if file changed; hard link same-fs only.
- Benches: hash 10k files; BK-tree 100k hashes.
