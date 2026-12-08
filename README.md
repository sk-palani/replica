# Winnow

![Winnow icon](data/icons/hicolor/scalable/apps/io.github.sk_palani.Winnow.svg)

**Keep the grain, lose the chaff.** Find and clean up duplicate files and similar photos.

Winnow is a GNOME app (GTK 4 + libadwaita, written in Rust) that scans your folders and drives for identical files and look-alike photos, helps you decide which copy to keep, and cleans up safely. Files go to the Trash with Undo, never deleted permanently.

> 🚧 **Status: early development.** Nothing is built yet. This repository currently holds the product spec and designs.

![Results screen](docs/screens/png/4-results.png)

## Planned features

- **Scan several folders and drives at once**, with exclude patterns (`**/node_modules`, `*.tmp`, …) that skip matching folders entirely
- **Identical files**: a fast funnel (size → first/last 4 KB → full BLAKE3 hash), so most files are never fully read
- **Similar images** with a live similarity slider ("Identical" → "Loosely similar") and side-by-side compare
- **Smart Select**: folder roles (Keep / Normal / Clean up) plus ordered rules such as best quality, cleanest name or oldest, with a clear reason for every kept copy
- **Safe by design**: at least one copy is always kept, files are re-checked before every action, and Move to Trash comes with Undo
- **Stays responsive**: review results while the scan is still running
- Native GNOME look in light and dark styles, following your system accent colour

## Screens

| | |
|---|---|
| ![Welcome](docs/screens/png/1-welcome.png) | ![Scan setup](docs/screens/png/2-scan-setup.png) |
| ![Similar images](docs/screens/png/5-similar-images.png) | ![Dark style](docs/screens/png/dark/4-results.png) |

All designs are in [`docs/screens/`](docs/screens/). They are editable SVGs, with light and dark versions.

## Documentation

- [`docs/DEVELOPMENT.md`](docs/DEVELOPMENT.md): developer setup (Rust, GTK, Meson, Flatpak SDK)
- [`docs/SPEC.md`](docs/SPEC.md): product behaviour, safety, screens, milestones
- [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md): crates, engine, events, cache
- [`AGENTS.md`](AGENTS.md): rules for AI coding assistants
- [`AI-DISCLOSURE.md`](AI-DISCLOSURE.md): AI-assisted work log (required for Flathub)

## Building

See [`docs/DEVELOPMENT.md`](docs/DEVELOPMENT.md) for packages. Quick start:

```sh
rustup default stable
rustup component add rustfmt clippy
./scripts/check-dev-env.sh

cargo test --workspace
cargo run -p winnow-cli -- version
./scripts/run-app.sh
```

With Meson (needs GTK packages):

```sh
meson setup _build && meson compile -C _build
```

## Licence

Winnow is free software, licensed under the [GNU General Public License v3.0 or later](LICENSE).
