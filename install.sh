#!/usr/bin/env sh
# Install the dotenv binary from GitHub releases.
#
#   curl -fsSL https://raw.githubusercontent.com/nocive/dotenv-cli/main/install.sh | sh
#
# Environment variables:
#   DOTENV_VERSION      release tag to install, e.g. v0.1.0 (default: latest)
#   DOTENV_INSTALL_DIR  where to put the binary (default: /usr/local/bin as
#                       root, ~/.local/bin otherwise)
#   DOTENV_LIBC         Linux only: musl (default, fully static) or gnu
#   DOTENV_BASE_URL     download from this URL instead of GitHub releases
#                       (a mirror holding the release files)
set -eu

REPO="nocive/dotenv-cli"
VERSION="${DOTENV_VERSION:-latest}"
LIBC="${DOTENV_LIBC:-musl}"

err() { echo "install.sh: $*" >&2; exit 1; }

if [ -n "${DOTENV_INSTALL_DIR:-}" ]; then
  dir="$DOTENV_INSTALL_DIR"
elif [ "$(id -u)" = 0 ]; then
  dir=/usr/local/bin
else
  dir="$HOME/.local/bin"
fi

case "$(uname -m)" in
  x86_64 | amd64) arch=x86_64 ;;
  aarch64 | arm64) arch=aarch64 ;;
  armv7*) arch=armv7 ;;
  i386 | i686) arch=i686 ;;
  riscv64) arch=riscv64gc ;;
  *) err "unsupported architecture: $(uname -m)" ;;
esac

case "$(uname -s)" in
  Linux)
    case "$arch-$LIBC" in
      armv7-musl) target=armv7-unknown-linux-musleabihf ;;
      armv7-gnu) target=armv7-unknown-linux-gnueabihf ;;
      i686-gnu | riscv64gc-gnu) err "no glibc build for $arch, use DOTENV_LIBC=musl" ;;
      *-musl | *-gnu) target="$arch-unknown-linux-$LIBC" ;;
      *) err "DOTENV_LIBC must be musl or gnu" ;;
    esac
    ;;
  Darwin) target="$arch-apple-darwin" ;;
  *) err "unsupported OS: $(uname -s); download a release manually from https://github.com/$REPO/releases" ;;
esac

if [ -n "${DOTENV_BASE_URL:-}" ]; then
  base="${DOTENV_BASE_URL%/}"
elif [ "$VERSION" = latest ]; then
  base="https://github.com/$REPO/releases/latest/download"
else
  base="https://github.com/$REPO/releases/download/$VERSION"
fi

if command -v curl >/dev/null 2>&1; then
  fetch() { curl -fsSL -o "$2" "$1"; }
elif command -v wget >/dev/null 2>&1; then
  fetch() { wget -qO "$2" "$1"; }
else
  err "curl or wget is required"
fi

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

archive="dotenv-$target.tar.gz"
echo "Downloading $base/$archive"
fetch "$base/$archive" "$tmp/$archive" || err "download failed"

if fetch "$base/SHA256SUMS" "$tmp/SHA256SUMS" 2>/dev/null; then
  expected=$(grep " $archive\$" "$tmp/SHA256SUMS" | cut -d' ' -f1)
  if command -v sha256sum >/dev/null 2>&1; then
    actual=$(sha256sum "$tmp/$archive" | cut -d' ' -f1)
  elif command -v shasum >/dev/null 2>&1; then
    actual=$(shasum -a 256 "$tmp/$archive" | cut -d' ' -f1)
  else
    actual="$expected"
    echo "warning: no sha256 tool found, skipping checksum verification" >&2
  fi
  [ -n "$expected" ] && [ "$expected" = "$actual" ] || err "checksum mismatch for $archive"
fi

tar -xzf "$tmp/$archive" -C "$tmp"
mkdir -p "$dir"
install -m 755 "$tmp/dotenv" "$dir/dotenv" 2>/dev/null || { cp "$tmp/dotenv" "$dir/dotenv" && chmod 755 "$dir/dotenv"; }
echo "Installed $("$dir/dotenv" --version) to $dir/dotenv"

case ":$PATH:" in
  *":$dir:"*) ;;
  *) echo "note: $dir is not in your PATH" ;;
esac
