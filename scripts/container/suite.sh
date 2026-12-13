#!/bin/sh
# Runs inside a container: every test executable in /opt/dotenv-tests
# against the dotenv binary in /opt/dotenv. POSIX sh only, as it must work
# with busybox.
set -eu

export DOTENV_TEST_BIN="${DOTENV_TEST_BIN:-/opt/dotenv/dotenv}"
tests="${DOTENV_TESTS_DIR:-/opt/dotenv-tests}"

echo "== $("$DOTENV_TEST_BIN" --version) as uid $(id -u) on $(uname -m)"
failed=""
for t in "$tests"/*; do
  name=$(basename "$t")
  if "$t" --quiet --test-threads=4; then
    echo "   ok: $name"
  else
    echo "   FAILED: $name"
    failed="$failed $name"
  fi
done

if [ -n "$failed" ]; then
  echo "== failed:$failed"
  exit 1
fi
