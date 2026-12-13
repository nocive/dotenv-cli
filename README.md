# dotenv-cli

Load environment variables from `.env` files, then run a command. It ships
as a single ~90 KB binary with no runtime dependencies: on Linux not even a
libc (static musl builds).

```sh
dotenv -- make run
dotenv -e .env.test -- pytest -x
dotenv -c production -- ./server
dotenv -p DATABASE_URL
```

## Install

Linux and macOS:

```sh
curl -fsSL https://raw.githubusercontent.com/nocive/dotenv-cli/main/install.sh | sh
```

The script installs to `~/.local/bin` (or `/usr/local/bin` as root). You can
set `DOTENV_INSTALL_DIR`, `DOTENV_VERSION=v0.1.0`, or `DOTENV_LIBC=gnu` to
change the defaults. It verifies the download against the release's
`SHA256SUMS`.

Or download an archive from the
[releases page](https://github.com/nocive/dotenv-cli/releases):

| OS      | Architectures                                | Archive                                    |
|---------|----------------------------------------------|--------------------------------------------|
| Linux   | x86_64, aarch64, armv7, i686, riscv64        | `dotenv-<arch>-unknown-linux-musl*.tar.gz` (static, any distribution) |
| Linux   | x86_64, aarch64, armv7                       | `dotenv-<arch>-unknown-linux-gnu*.tar.gz` (glibc ≥ 2.17) |
| macOS   | aarch64 (Apple silicon), x86_64              | `dotenv-<arch>-apple-darwin.tar.gz`        |
| Windows | x86_64, aarch64                              | `dotenv-<arch>-pc-windows-msvc.zip`        |

If you're not sure which Linux build to pick, use musl: it runs everywhere.

## Usage

```
dotenv [options] [--] <command> [args...]

  -e <path>          load <path> instead of .env (repeatable; earlier files win)
  -c [environment]   cascade: load .env.<environment>.local, .env.local,
                     .env.<environment> and .env (relative to each -e path)
  -v <name>=<value>  set a variable, overriding everything else (repeatable)
  -p <name>          print the value of <name> and exit
  -o, --override     values from files override existing environment variables
                     (later files then win over earlier ones; not with -c)
  --no-expand        disable ${VAR} interpolation in .env values
  -q, --quiet[=bool] when false, report each file loaded on stderr (default: true)
  --debug            print the files that would be loaded and the -v variables, then exit
  -h, --help         print this help
  -V, --version      print the version
```

### Precedence

From highest to lowest:

1. `-v name=value`
2. variables already set in the environment (unless `-o`)
3. the first file (in `-e` / cascade order) that defines the variable; with
   `-o`, the **last** file wins instead, and files win over the environment

Within a single file, the last definition of a key wins. Files that don't
exist are silently skipped.

### Cascade

`-c` loads `.env.local` and `.env`. `-c test` loads `.env.test.local`,
`.env.local`, `.env.test` and `.env`, in that order of precedence. Combined
with `-e`, the cascade is applied to each given path, so `-e config/app.env -c`
loads `config/app.env.local` and `config/app.env`.

### Running the command

On Unix, `dotenv` `exec`s the command: the command replaces the `dotenv`
process, so it gets signals directly and its exit status is your exit
status. On Windows the command runs as a child process and its exit code is
forwarded.

Option parsing stops at `--` or at the first argument that isn't an option,
so `dotenv pytest -x` passes `-x` to pytest. Put `--` before the command
anyway: it makes the intent explicit, and `-c` would otherwise take a
following word as the environment name (`dotenv -c make run` means
environment `make`).

### Exit status

| Status | Meaning                                                              |
|--------|----------------------------------------------------------------------|
| 0      | `--help`, `--version`, `--debug` or `-p` succeeded                   |
| 1      | invalid arguments, no command given, or a `.env` file couldn't be read (unreadable, a directory, or not UTF-8) |
| 126    | the command was found but couldn't be run (e.g. not executable)      |
| 127    | the command wasn't found                                             |
| other  | the command's own exit status (on Unix, the process *is* the command) |

## `.env` syntax

```sh
# comments and blank lines are ignored
PLAIN=value              # inline comment; unquoted values are trimmed
export EXPORTED=works    # `export` prefix is allowed
YAML_STYLE: also works
EMPTY=
SINGLE='literal, never interpolated: $HOME'
DOUBLE="supports \n escapes and # inside quotes"
BACKTICK=`can contain 'single' and "double" quotes`
MULTILINE="first line
second line"
```

### Interpolation

Values that are unquoted, in double quotes or in backticks are interpolated:

| Syntax          | Result                                          |
|-----------------|-------------------------------------------------|
| `$VAR`, `${VAR}`| value of `VAR`, empty if unset                  |
| `${VAR:-def}`   | `def` if `VAR` is unset or empty                |
| `${VAR-def}`    | `def` if `VAR` is unset                         |
| `${VAR:+alt}`   | `alt` if `VAR` is set and non-empty, else empty |
| `${VAR+alt}`    | `alt` if `VAR` is set, else empty               |
| `\$`            | a literal `$`                                   |
| `\\$VAR`        | a literal `\` followed by the value of `VAR`    |

```sh
HOST=localhost
URL=http://${HOST}:${PORT:-8080}/${APP_NAME}
APP_NAME=demo            # forward references work
LOG_LEVEL=${LOG_LEVEL:-info}
```

Backslashes are only special right before a `$`: each pair becomes one
literal backslash, and an odd one left over escapes the `$`. Elsewhere they
are kept as written, so paths like `C:\Users` or `\\server\share` need no
escaping. Other shell expansions (`${VAR:=x}`, `${VAR:?msg}`, `${#VAR}`,
`$(command)`, ...) are not supported and are left in the value verbatim.

References resolve against the final environment the command will see,
using the precedence rules above, so they can point to variables in any
loaded file, to inherited variables, or to `-v` variables. Values coming from
the inherited environment or `-v` are used as they are and never
interpolated. A variable that refers to itself, directly or through a cycle,
sees its inherited value (empty if there is none), so `PATH=./bin:$PATH`
works with `-o`. Use `--no-expand` to turn interpolation off.

## Building

You need a Rust toolchain. Tests and development use stable Rust:

```sh
cargo test
cargo build --release          # ~330 KB, already size-optimized
```

Release binaries are built with `scripts/build.sh`. It uses a pinned nightly
toolchain to rebuild the standard library with `panic=immediate-abort`, which
cuts the binary to about a quarter of the size. Linux targets are
cross-compiled with [cargo-zigbuild](https://github.com/rust-cross/cargo-zigbuild),
so any Linux target builds from any host:

```sh
pip install ziglang cargo-zigbuild     # or install zig + cargo-zigbuild your way
scripts/build.sh aarch64-unknown-linux-musl         # -> dist/aarch64-unknown-linux-musl/dotenv
scripts/build.sh x86_64-unknown-linux-gnu           # glibc 2.17 baseline (GLIBC_VERSION=...)
scripts/build.sh x86_64-unknown-linux-musl --stable # without nightly (~430 KB)
```

## Releasing

1. Bump `version` in `Cargo.toml`, run `cargo check` so `Cargo.lock` is
   updated, and commit.
2. Tag and push: `git tag v0.2.0 && git push origin v0.2.0`.

The [release workflow](.github/workflows/release.yml) builds every target,
smoke-tests those that can run on their build machine, and publishes a GitHub
release with the archives and a `SHA256SUMS` file.
