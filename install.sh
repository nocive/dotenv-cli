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
#   DOTENV_SKIP_CHECKSUM=1  install even if the download can't be verified
#                       against the release's SHA256SUMS (not recommended)
set -eu

REPO="nocive/dotenv-cli"
VERSION="${DOTENV_VERSION:-latest}"
case "$VERSION" in
  latest | v*) ;;
  *) VERSION="v$VERSION" ;;
esac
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
  armv6*) arch=arm ;;
  i386 | i686) arch=i686 ;;
  riscv64) arch=riscv64gc ;;
  *) err "unsupported architecture: $(uname -m)" ;;
esac

case "$(uname -s)" in
  Linux)
    case "$arch-$LIBC" in
      armv7-musl) target=armv7-unknown-linux-musleabihf ;;
      armv7-gnu) target=armv7-unknown-linux-gnueabihf ;;
      arm-musl) target=arm-unknown-linux-musleabihf ;;
      arm-gnu | i686-gnu | riscv64gc-gnu) err "no glibc build for $(uname -m), use DOTENV_LIBC=musl" ;;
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

# Whether command $1 is a busybox applet (they all print a BusyBox banner).
is_busybox() {
  "$1" --help 2>&1 | head -n 1 | grep -q '^BusyBox'
}

if command -v curl >/dev/null 2>&1; then
  fetch() { curl -fsSL -o "$2" "$1"; }
elif command -v wget >/dev/null 2>&1; then
  fetch() { wget -qO "$2" "$1"; }
  # busybox wget only validates TLS certificates through a separate
  # ssl_client program (Alpine has one); without it, HTTPS downloads are not
  # authenticated, and neither is SHA256SUMS, which comes the same way.
  case "$base" in
    https://*)
      if is_busybox wget && { ! command -v ssl_client >/dev/null 2>&1 || is_busybox ssl_client; }; then
        echo "warning: this busybox wget does not validate TLS certificates, so the download" >&2
        echo "warning: cannot be authenticated. Install curl or ca-certificates + ssl_client," >&2
        echo "warning: or copy the binary in from a trusted build stage instead." >&2
      fi
      ;;
  esac
else
  err "curl or wget is required"
fi

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

archive="dotenv-$target.tar.gz"
echo "Downloading $base/$archive"
fetch "$base/$archive" "$tmp/$archive" || err "download failed"

if [ "${DOTENV_SKIP_CHECKSUM:-}" = 1 ]; then
  echo "warning: DOTENV_SKIP_CHECKSUM=1, not verifying the download" >&2
else
  fetch "$base/SHA256SUMS" "$tmp/SHA256SUMS" ||
    err "could not download $base/SHA256SUMS to verify the download (DOTENV_SKIP_CHECKSUM=1 skips this)"
  if command -v sha256sum >/dev/null 2>&1; then
    actual=$(sha256sum "$tmp/$archive" | cut -d' ' -f1)
  elif command -v shasum >/dev/null 2>&1; then
    actual=$(shasum -a 256 "$tmp/$archive" | cut -d' ' -f1)
  else
    err "sha256sum or shasum is required to verify the download (DOTENV_SKIP_CHECKSUM=1 skips this)"
  fi
  expected=$(grep " $archive\$" "$tmp/SHA256SUMS" | cut -d' ' -f1)
  [ -n "$expected" ] || err "$archive is not listed in SHA256SUMS"
  [ "$expected" = "$actual" ] || err "checksum mismatch for $archive"
fi

tar -xzf "$tmp/$archive" -C "$tmp"
src="$tmp/dotenv-$target/dotenv"
[ -f "$src" ] || err "unexpected archive layout: dotenv-$target/dotenv not found"
mkdir -p "$dir"
install -m 755 "$src" "$dir/dotenv" 2>/dev/null || { cp "$src" "$dir/dotenv" && chmod 755 "$dir/dotenv"; }
echo "Installed $("$dir/dotenv" --version) to $dir/dotenv"

case ":$PATH:" in
  *":$dir:"*) ;;
  *) echo "note: $dir is not in your PATH" ;;
esac
