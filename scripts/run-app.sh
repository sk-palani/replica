#!/usr/bin/env bash
# Run the GTK app. Uses host packages when available, otherwise the GNOME Flatpak SDK.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

if pkg-config --exists gtk4 libadwaita-1 2>/dev/null; then
  exec cargo run -p replica-gtk -- "$@"
fi

if ! command -v flatpak >/dev/null; then
  echo "GTK packages missing and flatpak not found." >&2
  echo "Install host deps from docs/DEVELOPMENT.md, or install Flatpak + org.gnome.Sdk//50." >&2
  exit 1
fi

# GTK_USE_PORTAL=0: with --filesystem=home, prefer real /home paths from the
# folder picker. Document-portal fuse paths break GIO Trash.
# xdg-run/gvfsd + org.gtk.vfs.*: required for GTK/GIO inside the SDK
# (see Flatpak sandbox-permissions "gvfs access"). Without these, FileDialog
# spam-warns and can fail to open.
exec flatpak run --devel --command=bash \
  --share=network --share=ipc \
  --socket=wayland --socket=fallback-x11 --socket=session-bus \
  --device=dri \
  --filesystem=home \
  --filesystem=xdg-run/gvfsd \
  --filesystem=xdg-run/gvfs \
  --filesystem=xdg-run/dconf \
  --talk-name=org.gtk.vfs.\* \
  --env=FLATPAK_ENABLE_SDK_EXT=rust-stable \
  --env=GTK_USE_PORTAL=0 \
  --env=GIO_USE_VFS=local \
  --env=PATH=/usr/lib/sdk/rust-stable/bin:/usr/bin \
  --env=CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}" \
  org.gnome.Sdk//50 \
  -lc "cd \"$ROOT\" && cargo run -p replica-gtk -- $*"
