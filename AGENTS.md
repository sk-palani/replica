# AGENTS.md — rules for AI coding agents (Cursor, etc.)

Read `docs/SPEC.md` and `docs/ARCHITECTURE.md` before writing code. Spec is features, safety and milestones. Architecture is layout and engine. Designs: `docs/screens/*.svg`.

## How to work
- Build **one milestone at a time** (`SPEC.md` §8), in order. Don't start the next until tests pass.
- Before each milestone, write a short plan (files to change, tests to add) and follow it.
- After each change, run `cargo fmt --all`, `cargo clippy --workspace -- -D warnings` and `cargo test --workspace`. Fix failures before moving on.
- Keep `replica-core` free of GTK/GLib so it builds and tests headless.
- Prefer small modules matching `ARCHITECTURE.md` §2. No `unwrap()`/`expect()` on non-test filesystem paths.
- If the spec is unclear, choose the safer behaviour and leave a `// DECISION:` comment.

## Flathub AI policy — never break these (`SPEC.md` §9)
This app targets Flathub. Their Generative AI policy requires disclosure and **forbids AI content in manifests and submissions**.
1. **Never create or edit the Flatpak manifest** (`build-aux/*.json` / `*.yml`) or `cargo-sources.json`. The human writes these. If a build needs a change, describe it in your reply.
2. **Never write Flathub submission text**: no PR text, review replies or issue comments for Flathub.
3. **Don't make git commits or write commit messages.** The human reviews, commits and writes the messages.
4. **Log work in `AI-DISCLOSURE.md`** after every task: one new row (date, milestone, files, what you generated, extent). Never edit or remove existing rows.
5. Prefer small, reviewable changes.

## Safety rules — never break these (`SPEC.md` §2)
1. Never delete permanently. Only `gio::File::trash` (or verified hard-link / move).
2. Never allow every copy in a group to be selected.
3. Never select files inside a `Keep` folder.
4. Re-stat (and in Identical mode, re-verify) before any action. Skip if changed.
5. Don't follow symlinks by default. Hard links are not duplicates.
6. Smart Select ties → "Needs review", never a random pick.
7. Never run destructive actions on real user files in tests. Use `tempfile`.

## UI conventions
- GTK 4 + libadwaita, UI in Blueprint (`.blp`). Follow the GNOME HIG.
- No hard-coded colours (`SPEC.md` §5). Use style classes and named colours. Accent = system accent.
- Move to Trash immediately with an Undo toast. Only irreversible actions (hard-link replace) get `AdwAlertDialog`.
- No blocking work on the main thread. Engine events arrive batched (≤ 10/s) via `async-channel`.
- `ListView`/`GridView` + `gio::ListStore` for large lists.
- Every icon-only button needs a tooltip and an accessible label.

## Commands
```sh
cargo test --workspace
cargo run -p replica-cli -- scan ~/some/dir --exclude '**/node_modules'
meson setup _build && meson compile -C _build
# Flatpak: human-written manifest only
# flatpak-builder --user --install --force-clean _flatpak build-aux/io.github.sk_palani.Replica.json
```
