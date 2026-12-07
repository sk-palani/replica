# AGENTS.md — rules for AI coding agents (Cursor, etc.)

Read `docs/HANDOFF.md` before writing code. It is the source of truth for features, architecture and milestones. Designs are in `docs/screens/*.svg`.

## How to work
- Build **one milestone at a time** (HANDOFF §12), in order. Don't start the next milestone until the current one's tests pass.
- Before each milestone, write a short plan (files to create or change, tests to add) and follow it.
- After each change, run `cargo fmt --all`, `cargo clippy --workspace -- -D warnings` and `cargo test --workspace`. Fix failures before moving on.
- Keep `replica-core` free of any GTK/GLib dependency, so it builds and tests headless.
- Prefer small, focused modules matching the layout in HANDOFF §4. No `unwrap()`/`expect()` in non-test code paths that touch the filesystem.
- When the spec is unclear, choose the safer behaviour and leave a `// DECISION:` comment explaining it.

## Flathub AI policy — never break these (HANDOFF §14.1)
This app is meant for Flathub, whose Generative AI policy requires disclosure of AI-generated code and **forbids AI-generated content in Flathub manifests and submissions**.
1. **Never create or edit the Flatpak manifest** (`build-aux/*.json` / `*.yml`) or `cargo-sources.json`. The human writes these. If a build needs a manifest change, describe it in your reply instead.
2. **Never write anything for the Flathub submission**: no PR text, review replies or issue comments for Flathub.
3. **Don't make git commits or write commit messages.** The human reviews, commits and writes the messages.
4. **Log your work in `AI-DISCLOSURE.md`** after every task: add one row to the log table (date, milestone, files, what you generated, extent). Never edit or remove existing rows, and keep the log honest and specific. This file is the basis of the disclosure the human must make when submitting.
5. Prefer small, explainable changes the human can review and understand line by line.

## Safety rules — never break these (HANDOFF §2)
1. Never delete files permanently. The only removal path is `gio::File::trash` (or the verified hard-link / move actions).
2. Never allow every copy in a group to be selected.
3. Never select files inside a `Keep` folder.
4. Re-stat (and, in Identical mode, re-verify) files immediately before any action. Skip anything that changed.
5. Don't follow symlinks by default. Never treat hard links as duplicates.
6. Ties in Smart Select → "Needs review", never a random pick.
7. Never run destructive actions on the user's real files during development or tests. Use temp directories (`tempfile`).

## UI conventions
- GTK 4 + libadwaita, UI in Blueprint (`.blp`) files. Follow the GNOME HIG.
- Follow HANDOFF §9.1: no hard-coded colours; use libadwaita style classes and named colours (`.suggested-action`, `.destructive-action`, `.success`, `.warning`, `.dim-label`, `@accent_color`). The accent is the user's system accent.
- Move to Trash happens immediately with an Undo toast, not a confirmation dialog. Only irreversible actions (hard-link replace) get an `AdwAlertDialog`.
- No blocking work on the main thread. Engine events arrive batched (≤ 10 per second) via `async-channel`.
- Use `ListView`/`GridView` + `gio::ListStore` for anything that can grow large.
- Every icon-only button needs a tooltip and an accessible label.

## Commands
```sh
cargo test --workspace                 # engine + app tests
cargo run -p replica-cli -- scan ~/some/dir --exclude '**/node_modules'
meson setup _build && meson compile -C _build
# Flatpak builds use the human-written manifest (don't create or edit it):
# flatpak-builder --user --install --force-clean _flatpak build-aux/io.github.sk_palani.Replica.json
```
