# CLAUDE.md

`dotenv` is a tiny, static, dependency-free CLI that loads variables from
`.env` files (with `${VAR}` interpolation) and then runs a command. The
README is the user-facing spec of the interface; keep it in sync with
behavior changes.

## Hard constraints

- **No crate dependencies.** `[dependencies]` stays empty: every crate adds
  binary size. Write small things by hand (the parser, interpolation and
  argument parsing all are).
- **Binary size is a feature.** Release builds are ~90 KB (static musl). Avoid
  pulling in heavy std machinery (`{:?}` Debug formatting in non-test code,
  regex-like generality, large tables). Check the size after significant
  changes (see below); the CI `size` job reports it on every PR.
- **No runtime OS dependencies.** Linux musl builds must stay fully static.
- **Don't reference or compare against other dotenv tools or packages**
  in code, comments, docs or tests. Describe behavior on its own
  terms.

## License

MIT (`LICENSE`). Release archives include it.

## Commands

```sh
cargo test                                   # unit + integration tests
cargo clippy --all-targets -- -D warnings    # CI fails on any warning
cargo fmt --check                            # CI enforces rustfmt
cargo +1.74 check --all-targets              # CI checks Cargo.toml's rust-version
scripts/build.sh x86_64-unknown-linux-musl   # size-optimized release build -> dist/<target>/
scripts/build.sh <target> --stable           # same, without nightly
```

`scripts/build.sh` uses a **pinned nightly** (`NIGHTLY` in the script) with
`-Zbuild-std` and `-Cpanic=immediate-abort`. These flags are unstable and get
renamed between nightlies, so bump the pin deliberately and check the build
still works. Linux targets need `zig` and `cargo-zigbuild` on PATH
(`pip install ziglang cargo-zigbuild`); glibc targets link against glibc 2.17.
CI installs Zig with the local `.github/actions/setup-zig` action: the
`ziglang` wheel from PyPI, pinned by version and hash in its
`requirements.txt` (update both together), in a virtualenv that
cargo-zigbuild finds through `CARGO_ZIGBUILD_PYTHON_PATH`.

## Layout

- `src/main.rs`: filters the inherited environment (`inherited`, for
  `-i`/`-k`), loads files (precedence rules in `load`), resolves
  interpolation lazily (`Resolver`), then runs the command (`run`: `exec` on
  Unix, spawn and forward the exit code on Windows).
- `src/args.rs`: hand-written option parser and `USAGE` text. Options are
  only parsed before the command; `-c` takes an optional value.
- `src/parse.rs`: `.env` parser (quotes, multiline, comments, `export`, BOM,
  CRLF). Marks single-quoted values as non-interpolated.
- `src/expand.rs`: `$VAR`, `${VAR}`, `${VAR:-d}`, `${VAR-d}`, `${VAR:+a}`,
  `${VAR+a}`, `\$`.
- `tests/*.rs`: integration tests against the real binary, one file per
  area (options, precedence, syntax, interpolation, exec, files), sharing
  `tests/common/mod.rs`. Each test runs `dotenv` in its own temp dir with a
  cleared environment (only `PATH` and Windows essentials are kept).

## Behavior invariants (all covered by tests)

- Precedence, highest first: `-v`, inherited environment, first file
  defining the key. With `-o`: `-v`, then the **last** file, then the
  environment. Within a file the last definition wins. `-c` and `-o` conflict.
- `-i` drops the inherited environment except variables matching a `-k`
  pattern (a name, or a prefix ending in `*`; case-insensitive on Windows).
  Nothing is kept implicitly, not even `PATH`; `-k` without `-i` is a usage
  error. The filtered list (`inherited` in `src/main.rs`) is the only view of
  the inherited environment: precedence, interpolation, `-p`, the command's
  environment and its PATH search all use it, so a dropped variable is
  unset everywhere and can't leak through a `.env` reference. Never read
  the process environment (`env::var_os`, `env::vars_os`) anywhere else.
  On Windows the child's environment is only replaced (`env_clear`) with
  `-i`.
- Cascade order for `-c env` per base path: `.env.local` variants first:
  `<p>.env.local`, `<p>.local`, `<p>.env`, `<p>`.
- Missing files are skipped silently; unreadable, directory or non-UTF-8
  files exit 1 before running anything.
- Only file values are interpolated (not inherited or `-v` values); single
  quotes are literal; a self-reference/cycle sees the inherited value.
  Backslashes are only special before `$`; unsupported forms are kept
  verbatim. `$(command)` must never execute anything.
- All used file values are resolved up front (file order), so `-p` shows
  exactly what the command gets and a failed `${VAR:?msg}` check exits 1
  before printing or running anything. File values replaced by `-v` or by a
  higher-precedence source are never evaluated.
- The supported / unsupported expansion forms and the reasons are documented
  in the README ("Not supported, and why"). Adding a form means updating
  that table, `src/expand.rs` docs and `tests/interpolation.rs`.
- Exit codes: 1 usage/file errors, 126 not executable, 127 not found,
  otherwise the command's own status (on Unix the process *is* the command).
- On Unix the command is run by `execve` directly (`src/main.rs`, `mod unix`),
  not `Command::exec`: the PATH search and the `/bin/sh` fallback for
  scripts without `#!` must be identical with glibc and musl. It must reset
  SIGPIPE to the default before exec (Rust ignores it), which a test checks.
  Rust ignores SIGPIPE before `main`, so dotenv can't see what the parent
  wanted: the command always starts with the default SIGPIPE handling, even
  if the parent ignored it (e.g. `trap '' PIPE`). This is accepted.
- Quoting: single quotes and backticks have no escapes; in double quotes a
  backslash escapes the next character, except runs before `$`, which are
  left to `expand.rs`.
- `install.sh` fails closed: no install without a verified checksum unless
  `DOTENV_SKIP_CHECKSUM=1`.

## Testing conventions

- Every behavior change needs an integration test in the matching
  `tests/*.rs` file; unit tests in `src/` cover parser and expansion details.
- Prefer `Dir::print(args, name)` (runs with `-p`) for cross-platform
  assertions; put tests that run real commands in `tests/exec.rs`, under the
  `unix` or `windows` module.
- Tests must also pass inside minimal containers (busybox, Alpine,
  debian-slim), as root and as an unprivileged user on a read-only root
  filesystem with only `/tmp` writable. In commands the tests run, use only
  POSIX `sh` and its built-ins (e.g. `kill`), and `cat`/`touch`/`printf`.
  Write only under the temp dir.
- Write test files with `Dir::write` / `Dir::new` and start every process
  with `common::spawn` (or `Run::run`), never `Command::spawn`/`output`/
  `status` directly: they share a lock that keeps a parallel test's child
  from inheriting a script still open for writing, which makes running it
  fail with "Text file busy" (ETXTBSY), intermittently.
- `DOTENV_TEST_BIN=/path/to/dotenv cargo test --tests` runs the suite against
  another binary, e.g. a release build from `scripts/build.sh`.

## Container tests

`.github/workflows/containers.yml` (called by CI and, on the exact release
archives, by the release workflow) runs per architecture (x86_64, aarch64
native; armv7, armv6, riscv64 via QEMU; i686):

1. `scripts/build-tests.sh <musl-target>` builds the test suite as static
   executables (`dist-tests/<target>/`) that run in any image.
2. `scripts/container-test.sh` runs them in `alpine:3` and `busybox:stable`
   (musl binary) and `debian:stable-slim` (glibc binary): as root, then as
   uid 65534 on `--read-only`. It also checks dotenv as the entrypoint (the
   command is PID 1, `docker stop` delivers SIGTERM, exit status and stdin
   pass through), and `install.sh` with the image's own `curl`/`wget`
   against a local mirror (`DOTENV_BASE_URL`) serving the release archive
   (or one made by `scripts/package.sh`), including a corrupted download and
   a missing `SHA256SUMS`. `scripts/container/suite.sh` is what runs inside.
3. It also checks that musl binaries have no `INTERP`/`NEEDED` entries and
   that glibc binaries need glibc <= 2.17.

Without Docker, the suite can be run in a real Alpine or busybox root
filesystem with `unshare -r -m -p -f` + `chroot` (bind-mount `/dev`, mount
`/proc`).

## Packaging

`scripts/package.sh <target> <binary> <out-dir>` makes the release archive:
a single `dotenv-<target>/` directory with the binary, README.md and LICENSE
(`.tar.gz`, `.zip` for Windows). The release workflow and the container
installer test both use it. `install.sh` depends on that layout and on the
archive names.

## Releasing

Merge a PR that bumps `version` in `Cargo.toml` and `Cargo.lock`;
`scripts/release.sh <major|minor|patch>` creates and pushes that branch and
prints the PR link. `.github/workflows/auto-release.yml` runs after CI passes on
`main`; if `v<version>` has no tag yet it calls `release.yml` with the tag
and commit. (Tags created with `GITHUB_TOKEN` don't trigger workflows, hence
the call instead of a tag push.) The tag is created by the final publish
step, after every build and container test passed, so a failed release
leaves no tag and is simply retried. Pushing a `vX.Y.Z` tag by hand still
works. `.github/workflows/release.yml` builds all targets, smoke-tests the
runnable ones, and publishes archives named
`dotenv-<target>.tar.gz` / `.zip` plus `SHA256SUMS`. `install.sh` depends
on those exact names, so keep them stable.
