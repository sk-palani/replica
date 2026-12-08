cargo_home = meson.project_build_root() / 'cargo-home'
cargo_target = meson.project_build_root() / 'cargo-target'
manifest = meson.project_source_root() / 'Cargo.toml'

if get_option('buildtype') == 'release' or get_option('buildtype') == 'plain'
  cargo_profile = 'release'
  cargo_flags = '--release'
else
  cargo_profile = 'debug'
  cargo_flags = ''
endif

build_script = '''
set -euo pipefail
export CARGO_HOME="@0@"
cargo build --package replica-gtk --manifest-path "@1@" --target-dir "@2@" @3@
cp "@2@/@4@/replica-gtk" "$1"
'''.format(cargo_home, manifest, cargo_target, cargo_flags, cargo_profile)

custom_target(
  'replica-gtk-bin',
  build_by_default: true,
  build_always_stale: true,
  output: 'replica-gtk',
  console: true,
  install: true,
  install_dir: bindir,
  command: [
    find_program('bash'),
    '-c',
    build_script,
    '--',
    '@OUTPUT@',
  ],
)
