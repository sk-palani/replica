#!/usr/bin/env bash
# Report whether this machine has what Replica development needs.
set -euo pipefail

ok=0
warn=0
fail=0

have() { command -v "$1" >/dev/null 2>&1; }

check_cmd() {
  local name="$1" required="${2:-optional}"
  if have "$name"; then
    local ver
    ver=$("$name" --version 2>/dev/null | head -n1 || echo "installed")
    printf '  OK   %-22s %s\n' "$name" "$ver"
    ok=$((ok + 1))
  elif [[ "$required" == required ]]; then
    printf '  FAIL %-22s missing (required)\n' "$name"
    fail=$((fail + 1))
  else
    printf '  --   %-22s missing (needed for GTK / Meson builds)\n' "$name"
    warn=$((warn + 1))
  fi
}

check_pkg() {
  local mod="$1" label="${2:-$1}"
  if pkg-config --exists "$mod" 2>/dev/null; then
    printf '  OK   %-22s %s\n' "$label" "$(pkg-config --modversion "$mod")"
    ok=$((ok + 1))
  else
    printf '  --   %-22s not found via pkg-config\n' "$label"
    warn=$((warn + 1))
  fi
}

echo "Replica development environment"
echo

echo "Rust (required for any work)"
check_cmd rustc required
check_cmd cargo required
check_cmd rustfmt required
check_cmd clippy-driver optional
if have rustc; then
  if ! rustup show active-toolchain >/dev/null 2>&1; then
    printf '  FAIL %-22s no default rustup toolchain (run: rustup default stable)\n' "rustup default"
    fail=$((fail + 1))
  else
    printf '  OK   %-22s %s\n' "toolchain" "$(rustup show active-toolchain 2>/dev/null | head -n1)"
    ok=$((ok + 1))
  fi
fi

echo
echo "Build / GNOME (needed once the GTK app and Meson project exist)"
check_cmd meson optional
check_cmd ninja optional
check_cmd pkg-config optional
check_cmd blueprint-compiler optional
check_cmd flatpak-builder optional
if have pkg-config; then
  check_pkg gtk4 GTK4
  check_pkg libadwaita-1 libadwaita
  check_pkg glib-2.0 GLib
fi

echo
echo "Flatpak SDK (optional; matches Flathub runtime)"
if have flatpak; then
  if flatpak info org.gnome.Sdk//50 >/dev/null 2>&1; then
    printf '  OK   %-22s installed\n' "org.gnome.Sdk//50"
    ok=$((ok + 1))
  else
    printf '  --   %-22s not installed\n' "org.gnome.Sdk//50"
    warn=$((warn + 1))
  fi
  if flatpak info org.freedesktop.Sdk.Extension.rust-stable//25.08 >/dev/null 2>&1; then
    printf '  OK   %-22s installed\n' "rust-stable//25.08"
    ok=$((ok + 1))
  else
    printf '  --   %-22s not installed\n' "rust-stable//25.08"
    warn=$((warn + 1))
  fi
else
  printf '  --   %-22s flatpak not on PATH\n' "flatpak"
  warn=$((warn + 1))
fi

echo
echo "Summary: $ok ok, $warn missing optional, $fail missing required"
echo "Full steps: docs/DEVELOPMENT.md"

if [[ "$fail" -gt 0 ]]; then
  exit 1
fi
exit 0
