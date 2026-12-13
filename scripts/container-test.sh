#!/usr/bin/env bash
# Test a dotenv binary inside a container image with Docker.
#
#   scripts/container-test.sh --platform linux/arm64 --image alpine:3 \
#     --binary dist/aarch64-unknown-linux-musl/dotenv \
#     --tests dist-tests/aarch64-unknown-linux-musl \
#     [--installer aarch64-unknown-linux-musl [--archive dotenv-<target>.tar.gz]]
#
# 1. Runs the whole test suite (built with scripts/build-tests.sh) in the
#    container, as root.
# 2. Runs it again as an unprivileged user on a read-only root filesystem.
# 3. Uses dotenv as the container's entrypoint (PID 1): exit status, stdin,
#    and `docker stop` delivering SIGTERM to the command.
# 4. With --installer <target>: installs the binary with install.sh from a
#    local HTTP mirror, as `curl|sh` or `wget|sh` would, and checks that a
#    corrupted download and a missing SHA256SUMS are rejected. The mirror
#    serves --archive (a release archive) if given, otherwise the binary
#    packaged by scripts/package.sh, i.e. the same layout.
#
# Platforms other than the host's need QEMU (docker/setup-qemu-action).
set -euo pipefail

platform="" image="" binary="" tests="" installer="" archive=""
while [ $# -gt 0 ]; do
  case "$1" in
    --platform) platform="$2"; shift 2 ;;
    --image) image="$2"; shift 2 ;;
    --binary) binary="$2"; shift 2 ;;
    --tests) tests="$2"; shift 2 ;;
    --installer) installer="$2"; shift 2 ;;
    --archive) archive="$2"; shift 2 ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
done
[ -n "$platform" ] && [ -n "$image" ] && [ -n "$binary" ] && [ -n "$tests" ] || {
  echo "usage: $0 --platform P --image I --binary FILE --tests DIR [--installer TARGET]" >&2
  exit 2
}

root=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p "$work/bin"
cp "$binary" "$work/bin/dotenv"
chmod 755 "$work/bin/dotenv"
tests=$(cd "$tests" && pwd)

step() { echo; echo "### [$image $platform] $*"; }
fail() { echo "FAILED: $*" >&2; exit 1; }

docker pull -q --platform "$platform" "$image" >/dev/null
common=(--rm --platform "$platform"
  -v "$work/bin:/opt/dotenv:ro"
  -v "$tests:/opt/dotenv-tests:ro"
  -v "$root/scripts/container:/opt/ci:ro")

step "test suite as root"
docker run "${common[@]}" "$image" /bin/sh /opt/ci/suite.sh

step "test suite as an unprivileged user on a read-only root filesystem"
docker run "${common[@]}" --user 65534:65534 --read-only \
  --tmpfs /tmp:rw,exec,mode=1777 "$image" /bin/sh /opt/ci/suite.sh

# Entrypoint tests: dotenv runs as PID 1 and execs the command.
mkdir -p "$work/app"
# shellcheck disable=SC2016 # the .env file's own ${...} syntax
printf 'GREETING=hello\nTARGET=${GREETING}-world\n' > "$work/app/.env"
entry=(--platform "$platform" -v "$work/bin:/opt/dotenv:ro" -v "$work/app:/app:ro"
  -w /app --entrypoint /opt/dotenv/dotenv)

step "entrypoint: variables and exit status"
set +e
out=$(docker run --rm "${entry[@]}" "$image" -- sh -c 'echo "$TARGET pid=$$"; exit 3')
code=$?
set -e
[ "$code" = 3 ] || fail "expected exit status 3, got $code"
[ "$out" = "hello-world pid=1" ] || fail "unexpected output: $out"
echo "ok: $out, exit $code"

step "entrypoint: stdin"
out=$(printf 'from stdin\n' | docker run --rm -i "${entry[@]}" "$image" -- cat)
[ "$out" = "from stdin" ] || fail "unexpected output: $out"
echo "ok"

step "entrypoint: docker stop delivers SIGTERM to the command"
cid=$(docker run -d "${entry[@]}" "$image" -- sh -c \
  'trap "echo got-term; exit 42" TERM; echo "ready pid=$$ $GREETING"; while :; do sleep 1; done')
logs=""
for _ in $(seq 1 120); do
  logs=$(docker logs "$cid" 2>&1)
  grep -q '^ready' <<<"$logs" && break
  sleep 0.5
done
grep -qx 'ready pid=1 hello' <<<"$logs" || { docker rm -f "$cid" >/dev/null; fail "command did not start as PID 1: $logs"; }
start=$(date +%s)
docker stop -t 30 "$cid" >/dev/null
elapsed=$(( $(date +%s) - start ))
code=$(docker inspect -f '{{.State.ExitCode}}' "$cid")
logs=$(docker logs "$cid" 2>&1)
docker rm "$cid" >/dev/null
[ "$code" = 42 ] || fail "expected exit status 42 after docker stop, got $code (took ${elapsed}s): $logs"
grep -qx got-term <<<"$logs" || fail "command did not report SIGTERM: $logs"
echo "ok: exit $code after ${elapsed}s"

if [ -n "$installer" ]; then
  step "install.sh from a local mirror"
  name="dotenv-$installer.tar.gz"
  if [ -n "$archive" ]; then
    cp "$archive" "$work/$name"
  else
    "$root/scripts/package.sh" "$installer" "$work/bin/dotenv" "$work" >/dev/null
  fi
  for kind in good bad nosums; do
    mkdir -p "$work/mirror/$kind"
    cp "$work/$name" "$work/mirror/$kind/"
  done
  (cd "$work/mirror/good" && sha256sum "$name" > SHA256SUMS)
  sed 's/^[0-9a-f]\{8\}/00000000/' "$work/mirror/good/SHA256SUMS" > "$work/mirror/bad/SHA256SUMS"
  cp "$root/install.sh" "$work/mirror/install.sh"

  port=$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1])')
  python3 -m http.server "$port" --bind 127.0.0.1 --directory "$work/mirror" >/dev/null 2>&1 &
  server=$!
  trap 'kill $server 2>/dev/null; rm -rf "$work"' EXIT
  for _ in $(seq 1 50); do
    python3 -c "import urllib.request; urllib.request.urlopen('http://127.0.0.1:$port/install.sh')" 2>/dev/null && break
    sleep 0.1
  done

  # Use whichever downloader the image has, like a user would.
  # shellcheck disable=SC2016 # $1 is expanded by the container's shell
  fetch='if command -v curl >/dev/null 2>&1; then curl -fsSL "$1"; else wget -qO- "$1"; fi'
  script="
    get() { $fetch; }
    set -e
    get http://127.0.0.1:$port/install.sh | DOTENV_BASE_URL=http://127.0.0.1:$port/good DOTENV_INSTALL_DIR=/usr/local/bin sh
    cd /tmp && printf 'A=installed\n' > .env
    test \"\$(dotenv -p A)\" = installed
    if get http://127.0.0.1:$port/install.sh | DOTENV_BASE_URL=http://127.0.0.1:$port/bad DOTENV_INSTALL_DIR=/tmp/bad sh 2>/tmp/err; then
      echo 'corrupted download was accepted' >&2; exit 1
    fi
    grep -q 'checksum mismatch' /tmp/err
    test ! -e /tmp/bad/dotenv
    if get http://127.0.0.1:$port/install.sh | DOTENV_BASE_URL=http://127.0.0.1:$port/nosums DOTENV_INSTALL_DIR=/tmp/nosums sh 2>/tmp/err; then
      echo 'download without SHA256SUMS was accepted' >&2; exit 1
    fi
    grep -q 'could not download' /tmp/err
    test ! -e /tmp/nosums/dotenv
    echo ok: installed, checksum mismatch and missing SHA256SUMS rejected
  "
  docker run --rm --platform "$platform" --network host "$image" /bin/sh -c "$script"
fi

echo
echo "### [$image $platform] all container tests passed"
