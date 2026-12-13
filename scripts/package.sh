#!/usr/bin/env sh
# Package a release binary:
#
#   scripts/package.sh <target> <binary> <out-dir>
#
# Writes <out-dir>/dotenv-<target>.tar.gz (.zip for Windows targets). The
# archive holds one directory, dotenv-<target>/, with the binary, README.md
# and LICENSE, so unpacking it never overwrites files in the current
# directory. install.sh relies on this layout.
set -eu

target="${1:?usage: scripts/package.sh <target> <binary> <out-dir>}"
binary="${2:?usage: scripts/package.sh <target> <binary> <out-dir>}"
out="${3:?usage: scripts/package.sh <target> <binary> <out-dir>}"

root=$(cd "$(dirname "$0")/.." && pwd)
name="dotenv-$target"
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT

mkdir "$stage/$name"
cp "$binary" "$stage/$name/"
chmod 755 "$stage/$name/$(basename "$binary")"
cp "$root/README.md" "$root/LICENSE" "$stage/$name/"

mkdir -p "$out"
out=$(cd "$out" && pwd)
case "$target" in
  *windows*)
    rm -f "$out/$name.zip"
    (cd "$stage" && 7z a -tzip "$out/$name.zip" "$name" >/dev/null)
    echo "$out/$name.zip"
    ;;
  *)
    tar -C "$stage" -czf "$out/$name.tar.gz" "$name"
    echo "$out/$name.tar.gz"
    ;;
esac
