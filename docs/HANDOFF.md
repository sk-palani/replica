# Replica — Developer Handoff

Replica is a GNOME (GTK 4 + libadwaita) app that finds **identical files** and **similar images**, helps the user decide which copy to keep, and cleans up safely.

This document is the build spec. The screen designs live in `docs/screens/` (SVG, one per screen). Build in the order of the milestones in section 12 and do not skip the safety rules in section 2.

> **Name:** Replica · **App ID:** `io.github.sk_palani.Replica` · **Repo:** https://github.com/sk-palani/replica · **Licence:** GPL-3.0-or-later
> (The underscore in the app ID stands for the hyphen in the GitHub username, as Flathub requires.)

---

## 1. Product summary

| | |
|---|---|
| **Who it's for** | Everyday Linux users with messy folders, photo libraries spread over several drives, and old backups |
| **Core promise** | Find duplicates fast, explain them clearly, never lose the only copy of anything |
| **Modes** | Identical Files (byte-for-byte), Similar Images (perceptual). Similar Videos later |
| **Platform** | GNOME desktop, distributed as a Flatpak |

### Design principles
These follow the [GNOME HIG design principles](https://developer.gnome.org/hig/principles.html): design for people, make it simple, reduce user effort, be considerate.

1. **Safety first.** Move to Trash by default, with Undo. Never delete permanently. Prefer **Undo over confirmation dialogs** (HIG: "Be considerate"). Only actions that can't be undone get a confirmation.
2. **Plain language.** "Very similar", not "Hamming distance ≤ 5". "Frees 3.4 GB", not "1,204 files".
3. **Explain every decision.** Each kept copy shows why it was kept ("Kept: in a Keep folder").
4. **Stay responsive.** The UI is usable while scanning. Results stream in.
5. **Native look.** Follow the GNOME HIG and use libadwaita widgets. Respect the user's accent colour and dark mode.

---

## 2. Safety rules (must never be broken)

Enforce these in `replica-core`, not only in the UI, and cover each with a test.

1. **No permanent deletion.** The only destructive action is moving to Trash through GIO (`gio::File::trash`). Advanced actions (hard-link replace, move to folder) are reversible or verified.
2. **At least one copy survives.** No action may remove every copy in a group. The selection model rejects it.
3. **Keep folders are untouchable.** Files under a folder with role `Keep` can never be selected.
4. **Re-verify before acting.** Right before trashing or linking, re-`stat` the file. If size, mtime or inode changed, skip it and report it. In Identical mode, also confirm that the kept copy still exists and matches.
5. **Symlinks are never followed** by default, and a symlink is never treated as a duplicate of its target.
6. **Hard links are not duplicates.** Files sharing `(dev, inode)` collapse into one entry.
7. **Skip pseudo filesystems** (`/proc`, `/sys`, `/dev`, `/run` except `/run/media`) and do not cross filesystems unless the user enables it.
8. **Ties are never resolved randomly.** If Smart Select can't decide, nothing is selected in that group and it is flagged "Needs review".
9. **Manual choices win.** Re-running Smart Select never overwrites a group the user edited by hand, unless they turn that option off.
10. **Every destructive batch is journaled** (see 7.4), so Undo works and interrupted runs can be reported.

---

## 3. Tech stack

| Area | Choice |
|---|---|
| Language | Rust (stable) |
| UI | `gtk4`, `libadwaita` (≥ 1.7 for `AdwToggleGroup`), UI defined in **Blueprint** files compiled with `blueprint-compiler` |
| Build | Cargo workspace, driven by **Meson** for GResources, translations and install. **Flatpak** for distribution (GNOME runtime, latest stable) |
| Parallelism | `rayon` for CPU work, dedicated I/O worker threads |
| UI ↔ engine | `async-channel`, events received on the GLib main loop (`glib::spawn_future_local`) |
| Directory walk | `jwalk` (parallel) with pruning in `process_read_dir` |
| Exclude patterns | `globset` (compiled once into one matcher) |
| Hashing | `xxhash-rust` (feature `xxh3`, 128-bit) for partial hashes, `blake3` for full hashes |
| Cache | `rusqlite` (feature `bundled`), WAL mode |
| Images | `image`, `image_hasher` (dHash / pHash), `kamadak-exif`, `turbojpeg` for scaled JPEG decode (fallback: `image`), optional `libheif-rs` |
| Low-level fs | `rustix` (`statx` for creation time, `fadvise`) |
| Errors / logs | `thiserror` in core, `anyhow` in app, `tracing` |
| Tests | built-in tests, `tempfile`, `proptest` |
| Later | FFmpeg (subprocess) for video frames, `ort` (ONNX Runtime) for the optional local AI model |

Development tools: GNOME Builder or Cursor/VS Code with rust-analyzer, Workbench for trying Blueprint layouts, `flatpak-builder`.

---

## 4. Repository layout

```
replica/
├── README.md
├── LICENSE                      # GPL-3.0-or-later
├── AGENTS.md                    # rules for AI coding agents (read first)
├── AI-DISCLOSURE.md             # running log of AI-generated work (needed for Flathub)
├── Cargo.toml                   # workspace
├── meson.build
├── build-aux/
│   └── io.github.sk_palani.Replica.json   # Flatpak manifest — written by the human, never by AI
├── data/
│   ├── io.github.sk_palani.Replica.desktop.in
│   ├── io.github.sk_palani.Replica.metainfo.xml.in
│   ├── io.github.sk_palani.Replica.gschema.xml
│   └── icons/
├── crates/
│   ├── replica-core/              # engine. NO gtk dependency. Fully unit-tested
│   │   └── src/
│   │       ├── lib.rs
│   │       ├── config.rs        # ScanConfig, FolderRole, ExcludeSet
│   │       ├── walk.rs          # parallel walk + pruning
│   │       ├── exact.rs         # size → head → tail → full pipeline
│   │       ├── similar.rs       # perceptual hashing + BK-tree + clustering
│   │       ├── cache.rs         # SQLite hash cache
│   │       ├── select.rs        # Smart Select rules engine
│   │       ├── actions.rs       # trash, hard-link replace, move; journal
│   │       ├── device.rs        # rotational detection, fs boundaries
│   │       └── events.rs        # ScanEvent enum sent to the UI
│   ├── replica-cli/               # headless CLI over replica-core (testing + power users)
│   └── replica-gtk/               # the GNOME app
│       └── src/
│           ├── main.rs
│           ├── application.rs
│           ├── window.rs
│           ├── pages/           # welcome, setup, scanning, results
│           ├── widgets/         # group row, copy row, photo card, compare view, progress panel
│           ├── dialogs/         # smart select, confirm, preferences
│           └── ui/*.blp         # Blueprint files
├── docs/
│   ├── HANDOFF.md               # this file
│   └── screens/*.svg            # designs, see section 9
└── tests/fixtures/              # generated test trees (script), not committed binaries
```

`replica-core` must build and test without GTK installed, so the engine can be developed and tested quickly in any environment.

---

## 5. Architecture

```
 GTK main thread                         Worker side (replica-core)
 ───────────────                         ────────────────────────
 Pages / widgets  ── ScanConfig ──▶  Scanner::start(config) -> ScanHandle
        ▲                                 │  walk → group by size → hash → group
        │                                 │  (rayon pool + I/O threads)
        └──── ScanEvent (async-channel) ◀─┘
              throttled to ≤ 10 batches/second

 ScanHandle: pause(), resume(), cancel()  (AtomicBool / AtomicU8 flags checked between files)
```

### 5.1 Events (core → UI)
```rust
pub enum ScanEvent {
    StageChanged { stage: Stage, index: u8, total: u8 },          // Finding, Comparing sizes, Checking contents, Grouping
    Progress { done: u64, total: u64, bytes_done: u64, eta_secs: Option<u64> },
    CurrentFile { path: PathBuf },                                // sampled, not every file
    GroupsFound(Vec<DuplicateGroup>),                             // batched
    GroupUpdated(DuplicateGroup),
    Warning(ScanWarning),                                         // unreadable file, permission denied…
    Finished(ScanSummary),
    Cancelled,
}
```
The core sends whatever it has. Throttling and batching happen in one place, a small "coalescer" thread that flushes every 100 ms.

### 5.2 Core data model
```rust
pub struct FileEntry {
    pub path: PathBuf, pub dev: u64, pub ino: u64, pub size: u64,
    pub mtime_ns: i64, pub btime_ns: Option<i64>,          // creation time via statx when available
    pub root: RootId,                                      // which scanned folder it came from
}

pub enum FolderRole { Keep, Normal, CleanUp }

pub struct DuplicateGroup {
    pub id: GroupId,
    pub kind: GroupKind,                                   // Identical | SimilarImage
    pub files: Vec<GroupMember>,
    pub reclaimable_bytes: u64,                            // sum of all but the largest kept copy
}

pub struct GroupMember {
    pub file: FileEntry,
    pub similarity: Option<u8>,                            // % alike vs the reference image (Similar mode)
    pub image: Option<ImageMeta>,                          // width, height, format, has_exif, date_taken, sharpness
    pub selected: bool,
    pub decision: Option<Decision>,                        // Kept(reason) | Selected(reason) | NeedsReview
    pub manual: bool,                                      // user changed it by hand
}
```

---

## 6. Engine

### 6.1 Walk and excludes
- Inputs: list of roots, each with a `FolderRole`. A list of exclude patterns. Options: min size (default 1 KB), include hidden (off), follow symlinks (off), cross filesystems (off).
- Exclude syntax is gitignore-like: `*` matches within a path segment, `**` matches any depth, a leading `~/` expands to home. Patterns without `/` match a name at any depth (`node_modules`, `*.tmp`).
- Compile all patterns once into a `GlobSet`. Check directories **before descending** (`process_read_dir` removes them), so excluding `node_modules` costs one check.
- Built-in always-skipped paths: `/proc`, `/sys`, `/dev`, the Flatpak and app's own cache directories, and every Trash folder.
- The Setup screen shows a live "Matches N folders / files" count per pattern. Compute it from a cheap, capped, debounced walk (stop counting at 999+).
- Default suggestion chips: `.cache`, `Trash`, `*.part`, `__pycache__`, `Steam`, `.git`, `node_modules`.
- Zero-byte files are ignored in Identical mode, since they are all "identical".

### 6.2 Identical files: the funnel
Each stage removes candidates before a more expensive one:

| # | Stage | Work | Notes |
|---|---|---|---|
| 1 | Walk | metadata only | `statx` gives size, inode, mtime, btime |
| 2 | Group by size | in memory | unique sizes dropped |
| 3 | Collapse hard links | in memory | same `(dev, ino)` → one entry |
| 4 | Head hash | first 4 KB, xxh3-128 | |
| 5 | Tail hash | last 4 KB, xxh3-128 | catches shared headers (MP4, ZIP, DOCX) |
| 6 | Full hash | whole file, BLAKE3 | 1 MB read buffer. BLAKE3 is cryptographic, so no byte compare is needed |
| — | Pairs shortcut | groups of exactly 2 files | stream-compare both, stop at first difference, skip hashing |

I/O rules:
- Detect drive type from `/sys/block/<dev>/queue/rotational`.
  - SSD / NVMe: read with 8–16 parallel I/O workers.
  - HDD: one reader per disk, files ordered by inode (approximates on-disk order).
- `posix_fadvise(SEQUENTIAL)` while reading, `DONTNEED` after, so the scan doesn't push the user's cached files out of memory.
- Check the cancel and pause flags between files and every 8 MB inside large files.

### 6.3 Cache
SQLite at `$XDG_CACHE_HOME/replica/hashes.db`, WAL mode, batched inserts (500 rows per transaction).

```sql
CREATE TABLE files (
  path        TEXT PRIMARY KEY,
  dev         INTEGER NOT NULL,
  ino         INTEGER NOT NULL,
  size        INTEGER NOT NULL,
  mtime_ns    INTEGER NOT NULL,
  head_xxh    BLOB,      -- 16 bytes
  tail_xxh    BLOB,      -- 16 bytes
  full_b3     BLOB,      -- 32 bytes
  phash       INTEGER,   -- 64-bit perceptual hash
  dhash       INTEGER,
  img_w       INTEGER, img_h INTEGER, img_format TEXT,
  has_exif    INTEGER, date_taken INTEGER, sharpness REAL,
  last_seen   INTEGER NOT NULL
);
CREATE INDEX files_identity ON files(dev, ino, size, mtime_ns);
```
A cached row is valid only if `(dev, ino, size, mtime_ns)` still match. Remove rows not seen for 90 days.

### 6.4 Similar images
- Formats: JPEG, PNG, WebP, HEIC/HEIF (optional feature), TIFF, GIF (first frame). RAW files: use the embedded preview JPEG if present, otherwise skip in v1.
- Decoding is the expensive part:
  - JPEG: decode at 1/8 scale with `turbojpeg` scaling.
  - Use the EXIF thumbnail when it exists and is at least 160 px.
  - Apply EXIF orientation before hashing.
  - Process on the rayon pool (CPU-bound).
- Hashes: 64-bit **dHash** (default) and **pHash** ("Accurate mode" in Advanced options). Store both in the cache.
- Finding matches: a **BK-tree** keyed by Hamming distance. Never compare every pair.
- Threshold slider (maximum Hamming distance on 64 bits):

| Label | Max distance |
|---|---|
| Nearly identical | 2 |
| Very similar *(default)* | 5 |
| Similar | 8 |
| Loosely similar | 12 |

- Clustering: pick a **reference image** per group (highest resolution, then largest file) and group the images within the threshold of it. This avoids chaining (A~B, B~C, but A≁C).
- "% alike" shown in the UI = `round(100 × (1 − distance / 64))`, clamped to 0–100.
- The slider on the results screen regroups **from cached hashes without rescanning** (target: under 200 ms for 100k images).
- Extra metadata per image (for Smart Select): width, height, format, file size, `has_exif` (camera model or date present), `date_taken`, sharpness (variance of Laplacian on the decoded thumbnail).

### 6.5 Performance targets (reference: NVMe laptop, 200k files)
- Walk + size grouping: under 10 s.
- Second scan with warm cache: under 15 s total.
- UI frame time stays under 16 ms during scans. No work on the main thread except applying event batches.

---

## 7. Decisions and actions

### 7.1 Folder roles
Each scanned folder has a role: **Keep** (never removed), **Normal**, or **Clean up** (prefer removing from here). Set on the Setup screen and in the Smart Select dialog. This replaces a simple "Protect" toggle.

### 7.2 Smart Select (rule chain)
An ordered list of rules. The first rule that tells copies apart decides. Ties go to the next rule. If every rule ties, the group is **Needs review** and nothing is selected.

Rule 1 is fixed: **Is in a Keep folder**, then Clean-up folders lose. Users reorder the rest by dragging, and can add or remove rules.

Available rules:

| Rule | Modes | Options |
|---|---|---|
| Isn't in a temporary place (Downloads, Desktop, `/tmp`, Trash, temp dirs) | both | |
| Has the cleanest name (penalise `(1)`, `- Copy`, `Copy of`, `_2`, `copy`, `final_final`) | both | |
| Is on the internal / external drive | both | Internal / External |
| Path depth | both | Deepest (most organised) / Shortest |
| Is the oldest / newest | both | Oldest / Newest. Similar mode uses date taken, then created. Identical uses created, then modified |
| In a preferred folder (user-ordered folder priority) | both | folder list |
| Inside a project (a parent contains `.git`, `Cargo.toml`, `package.json`, …) | Identical | |
| Inside a media library (`~/Music`, `~/Videos`, `~/Pictures`) | Identical | |
| Has the best quality: resolution → file size → format (RAW > PNG/HEIC > JPEG > WebP) | Similar | Resolution / File size |
| Still has its photo info (EXIF camera, date, GPS) | Similar | |
| Is the sharpest | Similar | |
| Original vs edited | Similar | Prefer original / edited |

Presets:
- **Identical Files:** General · Downloads · Backups · Media Library
- **Similar Images:** Photos · Screenshots · Backups · Custom

Default chain, Identical (General): Keep folder → not temporary → cleanest name → internal drive → deepest path → oldest.

Default chain, Similar (Photos): Keep folder → best quality (resolution) → has photo info → cleanest name → oldest.

Every decision stores a human-readable **reason**, shown as a badge on the kept copy ("Kept: highest resolution").

The dialog footer shows a live preview ("Selects 1,192 files · frees 4.7 GB") and the number of groups that need review. Option: "Don't change groups I edited by hand" (on by default).

### 7.3 Actions
1. **Move to Trash** (default): `gio::File::trash` straight away, **no confirmation dialog**, then an `AdwToast` "N files moved to Trash" with **Undo** (about 10 s). This follows the HIG: let people undo destructive actions instead of asking for confirmation.
   - Undo locates each item in `trash:///` by its `trash::orig-path` and deletion date, then restores it.
2. **Replace copies with hard links** (advanced, same filesystem only). This can't be undone, so it is the one action that shows a confirmation (`AdwAlertDialog`, screen 6):
   - re-verify the full hash
   - create a temp hard link next to the target
   - `rename` it over the target atomically.
3. **Move to a folder…:** move the selected copies into a review folder, mirroring their original paths. Across filesystems: copy → verify BLAKE3 → delete the source.

### 7.4 Journal
Write an append-only JSON-lines journal per action batch at `$XDG_DATA_HOME/replica/journal/<timestamp>.jsonl` (operation, source, destination, hashes, result). Use it for Undo, for crash recovery messages ("An earlier clean-up was interrupted: 12 files were not processed") and for the "Recent Scans" list.

---

## 8. Responsiveness while scanning

- Results stream in during the scan (screen 9). Users can review, select and trash **finished** groups while the scan continues.
- **The list never reorders under the cursor.** New groups queue behind an "↑ N new groups" pill, and the list updates when it's clicked or when the user scrolls to the top. Groups added since the user last looked get a small accent dot.
- A **compact progress panel** at the bottom of the sidebar shows:
  - the current stage
  - Pause and Stop buttons
  - a progress bar with ETA and file counts
  - the current file (thumbnail, name, folder), sampled about 4 times per second
  - step indicators, and a "Details" link to the full Scanning page.
- Use `gtk::ListView` / `GridView` with `gio::ListStore` (virtualised). Load thumbnails lazily on bind, reusing the freedesktop thumbnail cache (`~/.cache/thumbnails`) first.
- When the window isn't focused and the scan finishes, send a desktop notification (`gio::Notification`).
- Prevent system suspend during a scan (`gtk::Application::inhibit`, flag `SUSPEND`).

---

## 9. Screens

All designs are in `docs/screens/`. They use the GNOME purple accent for illustration only. The real app must use the system accent (the libadwaita default).

| File | Screen | Key widgets and behaviour |
|---|---|---|
| `1-welcome.svg` | Welcome / empty state | `AdwStatusPage`, suggested pill "Add Folders…" (`gtk::FileDialog::select_multiple_folders`), drag-and-drop folders onto the window, "Recent Scans" boxed list (from the journal / settings) |
| `2-scan-setup.svg` | New scan | `AdwPreferencesPage` in a clamp. **Folders**: rows with a Keep / Normal / Clean up role control (7.1) and remove button. **Exclude**: `AdwEntryRow` per pattern with live match count, suggestion chips. **Find**: `AdwToggleGroup` (Identical Files / Similar Images), similarity `gtk::Scale` with 4 named marks, `AdwExpanderRow` "Advanced Options". "Start Scan" is the suggested action in the header bar |
| `3-scanning.svg` | Full progress page | Progress ring, stage title, ETA, current file, 4-step list, live totals (duplicates, groups, space), notification hint, "N files couldn't be read · Details" |
| `4-results.svg` | Results, Identical | `AdwNavigationSplitView`. Sidebar: summary card, search, sort menu, group list (thumbnail, name, copies, reclaimable size, "N selected"). Content: group summary with Preview / Open With…, copies list with checkboxes (Keep-folder copies show a lock plus "Keep folder" and "Kept" badges), safety note, "Instead of Moving to Trash" (hard links, move to folder). Bottom action bar: selection count, space freed, Deselect All, destructive "Move to Trash". "Smart Select" menu button in the header |
| `5-similar-images.svg` | Results, Similar | Toolbar with live similarity slider ("Groups update instantly"), `gtk::GridView` of photo cards (checkbox, "Best quality" badge, "% alike" badge), compare view with draggable split handle and 100% zoom, Undo toast |
| `6-confirm-dialog.svg` | Confirm (irreversible actions only) | `AdwAlertDialog`: "Replace 23 Copies with Hard Links?", explains the consequence, per-folder breakdown, Keep folders "left unchanged". Destructive response "Replace". **Move to Trash never shows this dialog**: it uses the Undo toast |
| `7-smart-select-images.svg` | Smart Select, Similar mode | `AdwDialog`: preset toggle group, folder roles, reorderable rule list (drag handles, numbered, dropdown options, remove), "Add Rule", manual-choices switch, footer preview with "N groups need review", Cancel / Apply |
| `8-smart-select-files.svg` | Smart Select, Identical mode | Same dialog with the Identical presets and rules (7.2) |
| `9-scan-in-background.svg` | Reviewing while scanning | Results page during a scan: "found so far" summary, new-groups pill, accent dots, skeleton row, compact progress panel (section 8) |

| `10-preferences.svg` | Preferences | `AdwPreferencesDialog`. **Scanning**: default mode, min file size (spin), hidden files, cross into other drives. **Performance**: disk reading (Automatic / SSD / HDD, shows what was detected), accurate image matching (pHash), saved fingerprints (cache size + Clear). **Smart Photo Sorting**: local AI switch with status line, hardware check result, model size + Remove (section 11.4) |
| `11-scan-problems.svg` | Scan problems | `AdwDialog` opened from "N files couldn't be read · Details". **Couldn't Be Read**: path, reason, open-folder button. **Skipped on Purpose**: excluded folders, symlinks not followed, files under min size, each with View. Copy Report / Retry All |

`docs/screens/dark/` has the same 11 screens in the **dark style**, and `docs/screens/png/` and `png/dark/` have PNG renders of both (easier for AI tools to look at). The app must look like both sets: libadwaita switches automatically if only named colours and style classes are used (§9.1).

`docs/screens/make_screens.py` regenerates the SVGs. Colours for both styles are defined at the top (`LIGHT_C`, `DARK_C`). Run it in that folder:
- `python3 make_screens.py` → light screens
- `python3 make_screens.py --dark` → dark screens in `dark/`
- add `--accent=purple` or `--accent=teal` to preview another system accent

Then render PNGs with `for f in *.svg dark/*.svg; do rsvg-convert "$f" -o "png/${f%.svg}.png"; done` (create `png/dark/` first).

Not designed (use the standard GNOME widgets): the **Keyboard Shortcuts** dialog (`AdwShortcutsDialog` or `GtkShortcutsWindow`) and the **About** dialog (`AdwAboutDialog`).

### 9.1 Colours and styling (GNOME HIG: UI Styling)
- **No hard-coded colours** in code or CSS. Use libadwaita style classes and named colours, so light, dark and high-contrast styles all work.
- The **accent colour is the user's system accent**. The mockups use the default blue. `make_screens.py --accent=purple` previews another accent.
- Use semantic colours only for their meaning:

| Meaning in this app | libadwaita |
|---|---|
| Primary action (Start Scan, Add Folders…, Apply) | `.suggested-action` (one per view) |
| Move to Trash, Replace (hard links) | `.destructive-action` (one per view) |
| Space that will be freed, "Kept", "Best quality", done steps | `.success` / `@success_color` |
| "N groups need review", unreadable files | `.warning` / `@warning_color` |
| Selection, progress, links, "N selected" | accent (`@accent_color`, `.accent`) |
| Secondary text, captions, match counts, "% alike" | `.dim-label` / `.caption` |
| Folder roles (Keep / Normal / Clean up), presets | `AdwToggleGroup` with standard styling, no custom colours |
| Badges ("Keep folder", "% alike") | neutral pill (custom CSS class using `@card_shade_color` / `alpha(currentColor, .1)`) |

- Never rely on colour alone: Keep-folder copies also show a lock icon, selected cards also show a checkbox, warnings also show an icon.
- The GNOME palette (Blue 3, Yellow 4, …) is only for illustrations and file-type thumbnails, not for UI controls.
- Test light, dark and high-contrast styles (GTK Inspector) before each milestone sign-off.
- Dark style: follow the system setting (`AdwStyleManager`, default colour scheme). See `docs/screens/dark/` for the expected look. Photo-heavy apps may consider offering a Light / Dark / Follow System choice later.

Keyboard shortcuts: `Ctrl+O` add folders, `Ctrl+Enter` start scan, `Space` preview/toggle, `Ctrl+A` select all except the kept copy in the current group, `Delete` move selection to Trash (with confirm), `Ctrl+Z` undo, `Ctrl+F` search, `Esc` cancel scan or close dialog.

Accessibility: every icon-only button has a tooltip and an accessible label. Selection never relies on colour alone (checkbox plus border). Live progress uses accessible announcements at stage changes only.

---

## 10. Settings and persistence
GSettings schema `io.github.sk_palani.Replica`:
- `recent-folders` (array of path + role), `exclude-patterns`, `mode`, `similarity-level` (0–3), `min-size`, `include-hidden`, `cross-filesystems`, `accurate-mode`
- `smart-select-identical` and `smart-select-similar` (serialised rule chains), `respect-manual-choices`
- `local-ai-enabled`, `window-width`, `window-height`, `window-maximized`

---

## 11. Later features (design notes, not v1)

### 11.1 Similar videos
Extract frames at 10/30/50/70/90 % with FFmpeg (`-ss` before `-i` for fast seek, scaled down to 64 px). dHash each frame. Two videos match when durations are within 2 % and at least 4 of 5 frame hashes are within the threshold. Cache the frame hashes.

### 11.2 Consolidate mode (multi-drive photo library)
A wizard with four steps:
1. **Sources and destination library.**
2. **Layout:** e.g. `Year/Month` or `Year/Event`, using date taken, falling back to file date. Naming pattern.
3. **Plan preview:** best copies → library, other copies → `Duplicates/` folder mirroring their original paths, conflicts, space needed.
4. **Run:** copy → verify BLAKE3 → remove the source, journaled and resumable.

Keep RAW+JPEG pairs and Live Photo pairs (`.HEIC` + `.MOV`) together. Incremental: only bring in files not already in the library.

### 11.3 Junk sorting (memes, screenshots, forwards)
Signals:
- no camera EXIF
- names and folders (`WhatsApp Images`, `IMG-YYYYMMDD-WA####`, `Screenshot_*`, Telegram)
- exact phone-screen resolutions
- text-heavy images.

Optional local AI: a small CLIP model via ONNX Runtime classifies images as meme / screenshot / document / photo. Always show the picks for review before moving anything.

### 11.4 Local AI setting
- On first run, check RAM, CPU cores and GPU (Vulkan / OpenVINO execution providers).
- Default **on** for capable machines, **off** otherwise, with a warning if the user enables it.
- Download the model on demand (show the size first, about 150–350 MB). Never bundle it in the Flatpak.
- Run at low priority, pause on battery, cache results. Status line: "Ready · runs on your device, nothing is uploaded".

---

## 12. Milestones

Each milestone ends with passing tests (`cargo test --workspace`), `cargo clippy -- -D warnings`, and a short manual check against the listed screens.

| # | Milestone | Done when |
|---|---|---|
| M0 | Scaffold | Workspace, Meson, an `AdwApplicationWindow` that opens. CI runs fmt, clippy and tests. The **human** writes the Flatpak manifest (the agent may list the modules it needs) |
| M1 | Core: identical files | Walk with excludes and pruning, size → head → tail → full funnel, hard-link collapse, cancel and pause, events. `replica-cli scan <dirs> --exclude …` prints groups as JSON. Safety-rule tests pass |
| M2 | UI: scan flow | Screens 1, 2, 3, 4 with real data. Select copies, confirm (6), Move to Trash, Undo toast, journal |
| M3 | Smart Select + roles | Folder roles, rule engine with reasons and Needs review, dialog (8), presets, manual-choice protection |
| M4 | Responsiveness + cache | Streaming results, new-groups pill, compact progress panel (9), SQLite cache, notifications, suspend inhibit. Performance targets in 6.5 met |
| M5 | Similar images | Hashing, BK-tree, live threshold slider, photo grid, compare view (5), image rules and dialog (7) |
| M6 | Extras + Flathub readiness | Metainfo passes validation, screenshots, licence installed, `flatpak-builder-lint` clean, tagged release, `AI-DISCLOSURE.md` summary filled in. Plus: | Hard-link replace, Move to folder, Preferences (10), Scan problems (11), shortcuts dialog, translations setup, Flathub-ready metainfo |
| M7+ | Later | Similar videos, Consolidate mode, junk sorting, local AI |

---

## 13. Testing
- **Fixture generator** (`tests/fixtures/make_tree.rs` or a script): builds temp trees with:
  - identical files under different names and folders
  - same-size different-content files, including shared headers and shared tails
  - hard links, symlinks and symlink loops
  - zero-byte files, unreadable files, excluded folders
  - images resized, recompressed, EXIF-stripped and rotated.
- **Unit tests** for every funnel stage, glob semantics (`*` vs `**`, `~/`, name-only patterns), the cleanest-name scorer, and each Smart Select rule.
- **Property tests:** for any group and any rule chain, at least one copy is unselected and no Keep-folder file is selected.
- **Action tests:** trash and undo round-trip; a file modified between scan and action is skipped; hard-link replace preserves content and only works on the same filesystem.
- **Benchmarks** (`criterion`): the hashing pipeline on 10k synthetic files, and BK-tree queries on 100k hashes.

---

## 14. Packaging (Flatpak)
- Runtime: `org.gnome.Platform` (latest stable). SDK extension: `org.freedesktop.Sdk.Extension.rust-stable`.
- Permissions:
  - `--filesystem=home`, `--filesystem=/media`, `--filesystem=/run/media` (external drives)
  - `--talk-name=org.freedesktop.Notifications` is not needed (GNotification uses the portal)
  - `--share=network` only if the local-AI model download is enabled. Otherwise don't request it.
- A duplicate finder needs real filesystem paths, so the document portal alone is not enough. Explain this in the metainfo.
- Trash on external drives uses that drive's `.Trash-$UID` folder (handled by GIO).

---

### 14.1 Flathub submission and AI policy
Flathub's Generative AI policy (as of December 2026):
- Submitters must **disclose** AI-generated code, documentation or packaging, naming the affected parts and approximate extent.
- **Flathub manifests must not contain AI-generated or AI-assisted content**, even if disclosed.
- AI tools must not open or automate submission PRs, or write commit messages, PR descriptions, review comments or replies.
- PRs with excessive AI-generated content may be closed without review.

So in this project:
- The manifest, `cargo-sources.json` (generated by `flatpak-cargo-generator`, not by AI), commits and the submission PR are done by hand.
- AI agents log their work in `AI-DISCLOSURE.md`, which becomes the disclosure in the PR.
- The maintainer should read, understand and where needed rewrite AI-generated code before release.

Submission steps:
1. Build locally with `flathub-build --install <manifest>`.
2. Run `flatpak-builder-lint` on the manifest and the repo.
3. Fork `flathub/flathub` (all branches) and branch from `new-pr`.
4. Add the manifest and `cargo-sources.json`.
5. Open a PR against `new-pr` titled `Add <app id>`, explaining the permissions and including the AI disclosure.
6. Answer the reviewers, comment `bot, build` to test, then accept the repo invitation (2FA required) once merged.

Policies change. Re-read https://docs.flathub.org/docs/for-app-authors/requirements before submitting.

## 15. Glossary
- **Group:** a set of files that are identical (or similar) to each other.
- **Reclaimable space:** the bytes freed if all but one copy in a group are removed.
- **Folder role:** Keep / Normal / Clean up, set per scanned folder.
- **Needs review:** a group where Smart Select couldn't decide, so nothing is selected.
- **Head / tail hash:** a hash of the first or last 4 KB, used to rule out files cheaply.
