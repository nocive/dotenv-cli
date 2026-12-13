#!/usr/bin/env sh
# Build a release binary for one target, optimized for size.
#
#   scripts/build.sh <target> [--stable]
#
# By default this uses a pinned nightly toolchain to rebuild the standard
# library with `panic=immediate-abort`, which makes the binary ~4x smaller.
# `--stable` builds with the stable toolchain and the regular release profile.
#
# Linux targets are linked with cargo-zigbuild (needs `zig` and
# `cargo-zigbuild` on PATH), which cross-compiles to any architecture from
# any host. glibc targets are linked against glibc $GLIBC_VERSION, so the
# binary runs on any distribution with that glibc or newer. musl targets are
# fully static and run on any Linux.
#
# The binary is copied to dist/<target>/dotenv[.exe].
set -eu

NIGHTLY="${NIGHTLY:-nightly-2026-12-11}"
GLIBC_VERSION="${GLIBC_VERSION:-2.17}"

target="${1:?usage: scripts/build.sh <target> [--stable]}"
mode="${2:-}"

case "$target" in
  *-linux-gnu*) cargo_cmd="zigbuild"; cargo_target="$target.$GLIBC_VERSION" ;;
  *-linux-musl*) cargo_cmd="zigbuild"; cargo_target="$target" ;;
  *) cargo_cmd="build"; cargo_target="$target" ;;
esac

if [ "$mode" = "--stable" ]; then
  cargo "$cargo_cmd" --locked --release --target "$cargo_target"
else
  rustup toolchain install "$NIGHTLY" --profile minimal --component rust-src --target "$target" >&2
  RUSTFLAGS="${RUSTFLAGS:-} -Zlocation-detail=none -Zfmt-debug=none -Zunstable-options -Cpanic=immediate-abort" \
    cargo "+$NIGHTLY" "$cargo_cmd" --locked --release --target "$cargo_target" -Zbuild-std=std,panic_abort
fi

exe=""
case "$target" in *windows*) exe=".exe" ;; esac
mkdir -p "dist/$target"
cp "target/$target/release/dotenv$exe" "dist/$target/dotenv$exe"
echo "dist/$target/dotenv$exe"
