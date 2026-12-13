#!/usr/bin/env sh
# Build the test suite as static executables for a Linux musl target, so it
# can run in any container (Alpine, busybox, Debian, ...) of that
# architecture, without a Rust toolchain.
#
#   scripts/build-tests.sh <musl-target>
#
# The executables are copied to dist-tests/<target>/. Run them with
# DOTENV_TEST_BIN pointing at the dotenv binary to test (see
# scripts/container-test.sh). Needs `zig` and `cargo-zigbuild` on PATH.
set -eu

target="${1:?usage: scripts/build-tests.sh <musl-target>}"
case "$target" in
  *-linux-musl*) ;;
  *) echo "build-tests.sh: expected a Linux musl target, got $target" >&2; exit 1 ;;
esac

rustup target add "$target" >&2
out="dist-tests/$target"
rm -rf "$out"
mkdir -p "$out"

cargo zigbuild --locked --tests --target "$target" --message-format=json |
  python3 -c '
import json, shutil, sys
out = sys.argv[1]
for line in sys.stdin:
    try:
        msg = json.loads(line)
    except ValueError:
        continue
    if msg.get("reason") == "compiler-artifact" and msg.get("profile", {}).get("test") and msg.get("executable"):
        name = msg["target"]["name"]
        dest = f"{out}/{name}" if msg["target"]["kind"] != ["bin"] else f"{out}/unit"
        shutil.copy(msg["executable"], dest)
        print(dest)
' "$out"
