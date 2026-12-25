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

The script installs to `~/.local/bin` (or `/usr/local/bin` as root). It
works with `curl` or `wget`, including busybox `wget`. These variables
change its defaults:

| Variable | Effect |
|----------|--------|
| `DOTENV_INSTALL_DIR` | where to install the binary |
| `DOTENV_VERSION` | release to install, e.g. `v0.1.0` (default: the latest) |
| `DOTENV_LIBC=gnu` | on Linux, install the glibc build instead of the static musl one |
| `DOTENV_BASE_URL` | download from a mirror of the release files |
| `DOTENV_SKIP_CHECKSUM=1` | install even if the download can't be verified (not recommended) |

The download is always verified against the release's `SHA256SUMS`. If that
file can't be downloaded, or no `sha256sum`/`shasum` is available, the script
stops instead of installing an unverified binary.

**busybox `wget` and TLS:** busybox `wget` only validates HTTPS certificates
through a separate `ssl_client` program. Alpine has one; plain `busybox`
images don't. Without it the download isn't authenticated, and the checksum
doesn't help because it comes over the same connection. The script prints a
warning when it detects this. In such images, install `curl`, or copy the
binary in from a trusted build stage (see below).

Or download an archive from the
[releases page](https://github.com/nocive/dotenv-cli/releases):

| OS      | Architectures                                | Archive                                    |
|---------|----------------------------------------------|--------------------------------------------|
| Linux   | x86_64, aarch64, armv7, armv6 (`arm`), i686, riscv64 | `dotenv-<arch>-unknown-linux-musl*.tar.gz` (static, any distribution) |
| Linux   | x86_64, aarch64, armv7                       | `dotenv-<arch>-unknown-linux-gnu*.tar.gz` (glibc ≥ 2.17) |
| macOS   | aarch64 (Apple silicon), x86_64              | `dotenv-<arch>-apple-darwin.tar.gz`        |
| Windows | x86_64, aarch64                              | `dotenv-<arch>-pc-windows-msvc.zip`        |

If you're not sure which Linux build to pick, use musl: it runs everywhere.
Each archive holds a single `dotenv-<target>/` directory with the binary,
`README.md` and `LICENSE`.

## Using in containers

The musl builds are fully static, so they run on any Linux image: Alpine,
busybox, Debian, distroless or `scratch`. As the entrypoint, `dotenv` execs
the command, so the command becomes PID 1 and receives `docker stop`'s
SIGTERM directly:

```dockerfile
FROM alpine:3
RUN wget -qO- https://raw.githubusercontent.com/nocive/dotenv-cli/main/install.sh | DOTENV_INSTALL_DIR=/usr/local/bin sh
COPY .env /app/.env
WORKDIR /app
ENTRYPOINT ["dotenv", "--"]
CMD ["./server"]
```

For images without a validating downloader (`busybox`, distroless,
`scratch`), install it in a build stage and copy the binary:

```dockerfile
FROM alpine:3 AS dotenv
RUN wget -qO- https://raw.githubusercontent.com/nocive/dotenv-cli/main/install.sh | DOTENV_INSTALL_DIR=/usr/local/bin sh

FROM busybox:stable
COPY --from=dotenv /usr/local/bin/dotenv /usr/local/bin/dotenv
```

Every release is tested in Alpine, busybox and Debian containers on x86_64,
aarch64, armv7, i686 and riscv64, as root and as an unprivileged user on a
read-only filesystem, before it is published.

## Usage

```
Usage: dotenv [options] [--] <command> [args...]

Load environment variables from .env files, then run <command>.

Options:
  -e <path>          load <path> instead of .env (repeatable; earlier files win)
  -c [environment]   cascade: load .env.<environment>.local, .env.local,
                     .env.<environment> and .env (relative to each -e path)
  -v <name>=<value>  set a variable, overriding everything else (repeatable)
  -p <name>          print the value of <name> and exit
  -o, --override     values from files override existing environment variables
                     (later files then win over earlier ones; not with -c)
  --no-expand        disable ${VAR} interpolation in .env values (--expand: enable)
  -i, --ignore-env   don't inherit the environment: the command gets only the
                     variables from files and -v, plus those kept with -k
  -k, --keep <name>  with -i, keep the inherited variable <name>; NAME* keeps every
                     variable starting with NAME (repeatable)
  -q, --quiet[=bool] when false, report each file loaded on stderr (default: true;
                     --no-quiet is --quiet=false)
  --debug            print the files that would be loaded, the -v variables and the
                     inherited variables kept with -i, then exit
  -h, --help         print this help
  -V, --version      print the version

Short options can be combined (-oq) and take attached values (-e.env.local).
Use `--` before the command so that its flags are never taken as dotenv options.
```

### Precedence

From highest to lowest:

1. `-v name=value`
2. variables already set in the environment (unless `-o`; with `-i`, only
   the ones kept with `-k`)
3. the first file (in `-e` / cascade order) that defines the variable; with
   `-o`, the **last** file wins instead, and files win over the environment

Within a single file, the last definition of a key wins. Files that don't
exist are silently skipped.

### Isolating the environment

By default the command inherits the whole environment `dotenv` was started
with, which may hold secrets it has no business seeing (`AWS_SECRET_ACCESS_KEY`,
`GITHUB_TOKEN`, `SSH_AUTH_SOCK`, ...). With `-i` (`--ignore-env`) it starts
from an empty environment instead and gets only the variables from the
`.env` files and `-v`, plus the inherited variables you keep with `-k`:

```sh
dotenv -i -- ./server                      # only .env and -v values
dotenv -i -k PATH -k HOME -- ./server      # plus PATH and HOME
dotenv -i -k PATH -k 'APP_*' -- ./server   # plus every variable starting with APP_
```

`-k` takes a variable name, or a prefix followed by `*` (quote it in the
shell). It is repeatable, and only valid with `-i`. Nothing is kept
implicitly, not even `PATH`.

A dropped variable is gone everywhere, not only from the command's
environment:

- **Interpolation**: `.env` values can't read it, so a file can't pass it on
  under another name (`LEAK=$AWS_SECRET_ACCESS_KEY` is empty). `$VAR` is
  empty, `${VAR:-default}` uses the default, `${VAR:?msg}` fails.
- **Precedence**: it no longer hides a value from a file. With `HOST=a`
  inherited and `HOST=b` in `.env`, `-i` gives `b`.
- **`-p`** prints what the command would get, so a dropped variable prints
  as empty.
- **Finding the command**: the search uses the `PATH` the command gets
  (kept with `-k PATH`, or set in a file or with `-v`). Without one, the
  default `/usr/local/bin:/bin:/usr/bin` is searched on Unix. On Windows,
  the system directories and then `dotenv`'s own `PATH` are searched.

`--debug -i` lists the names of the variables that would be kept (never
their values).

On Unix names are case-sensitive; on Windows they aren't, so `-k path` keeps
`Path`. Many Windows programs need `SystemRoot` (and often `TEMP`, `PATHEXT`
and `ComSpec`) to work at all: keep them explicitly with `-k`.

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

An executable script without a `#!` line is run with `/bin/sh`, as POSIX
specifies. A binary the system can't run (e.g. built for another
architecture) is reported as an "exec format error" instead. This behaves
the same in the musl and glibc builds.

Argument errors print a single line, plus a pointer to `dotenv --help`.

Option parsing stops at `--` or at the first argument that isn't an option,
so `dotenv pytest -x` passes `-x` to pytest. Put `--` before the command
anyway: it makes the intent explicit, and `-c` would otherwise take a
following word as the environment name (`dotenv -c make run` means
environment `make`).

### Exit status

| Status | Meaning                                                              |
|--------|----------------------------------------------------------------------|
| 0      | `--help`, `--version`, `--debug` or `-p` succeeded                   |
| 1      | invalid arguments, no command given, a `.env` file couldn't be read (unreadable, a directory, or not UTF-8), a value contains a NUL byte, or a required variable (`${VAR:?msg}`) is missing |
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
DOUBLE="supports \n escapes, \"quotes\" and # inside quotes"
BACKTICK=`can contain 'single' and "double" quotes`
MULTILINE="first line
second line"
JSON='{"key": "value"}'
```

Quoting rules:

- **Single quotes and backticks** are fully literal: no escapes, and the
  value ends at the first matching quote. Single-quoted values are also never
  interpolated.
- **Double quotes:** a backslash escapes the next character. `\"` is `"`,
  `\\` is `\`, and `\n` / `\r` are a newline and a carriage return. Any other
  `\c` is kept as written, so `"C:\dir"` needs no escaping. Backslashes in
  front of `$` follow the interpolation rules below.
- **Unquoted** values end at `#` (a comment) or at the end of the line, and
  are trimmed.
- Variable names are made of letters, digits, `_`, `.` and `-`. The same
  names are accepted by `-v`.

JSON and other structured values fit best in single quotes: they can span
lines, and `$`, `#`, `"` and backslashes inside them are kept exactly:

```sh
CONFIG='{
  "price": "$9.99",
  "path": "C:\\app",
  "hosts": [{"name": "a", "port": 8080}]
}'
```

Values have no size limit of their own, but Linux allows at most 128 KiB
for each variable passed to a command (32 memory pages). A bigger value
still works with `-p`; running a command with it fails with exit status 126
and names the variable.

### Interpolation

Values that are unquoted, in double quotes or in backticks are interpolated.
Single-quoted values are always taken literally.

#### Supported

| Syntax           | Result                                                           |
|------------------|------------------------------------------------------------------|
| `$VAR`, `${VAR}` | value of `VAR`, empty if unset                                   |
| `${VAR:-def}`    | `def` if `VAR` is unset or empty, otherwise the value            |
| `${VAR-def}`     | `def` if `VAR` is unset, otherwise the value (even if empty)     |
| `${VAR:+alt}`    | `alt` if `VAR` is set and non-empty, otherwise empty             |
| `${VAR+alt}`     | `alt` if `VAR` is set (even if empty), otherwise empty           |
| `${VAR:?msg}`    | the value; **fails** with `msg` if `VAR` is unset or empty       |
| `${VAR?msg}`     | the value; **fails** with `msg` if `VAR` is unset                |
| `\$`             | a literal `$`                                                    |
| `\\$VAR`         | a literal `\` followed by the value of `VAR`                     |

`def`, `alt` and `msg` are interpolated too, and only evaluated when they're
needed: `${A:-${B:-fallback}}` works, and `${SET:-${OTHER:?msg}}` never fails
while `SET` has a value. Bare `$VAR` names are made of letters, digits and
`_`. The braced form also allows `.` (`${my.var}`).

```sh
HOST=localhost
URL=http://${HOST}:${PORT:-8080}/${APP_NAME}
APP_NAME=demo                       # forward references work
LOG_LEVEL=${LOG_LEVEL-info}         # self-reference: the inherited value, or "info"
DATABASE_URL=${DATABASE_URL:?set DATABASE_URL to the database connection string}
```

#### Required variables

`${VAR:?message}` and `${VAR?message}` make a variable mandatory. If the
check fails, `dotenv` prints the message and exits with status 1 before it
prints (`-p`) or runs anything:

```
$ dotenv -- ./server
dotenv: DB_HOST: database host is required (required by URL in .env)
```

An empty message is replaced with `not set or empty` or `not set`. Checks
only run for values that are actually used. A file value that loses to an
inherited variable, to `-v` or to another file is never evaluated, so its
checks don't run. `--no-expand` disables checks along with the rest of
interpolation.

#### Escaping and backslashes

Backslashes are only special right before a `$`. Each pair becomes one
literal backslash, and an odd one left over escapes the `$`: `\$X` is `$X`,
`\\$X` is `\` followed by the value of `X`, and `\\\$X` is `\$X`. Backslashes
anywhere else are kept as written, so paths like `C:\Users` or
`\\server\share` need no escaping. To keep a whole value literal, use single
quotes.

#### How references are resolved

References resolve against the final environment the command will see, using
the precedence rules above. They can point to variables defined later in the
same file, to other loaded files, to inherited variables (with `-i`, only
those kept with `-k`), or to `-v` variables. Values coming from the inherited environment or from `-v` are
used as they are and never interpolated, and a substituted value is not
interpolated a second time.

A variable that refers to itself sees its inherited value (empty if there is
none), so `PATH=./bin:$PATH` works with `-o`. A reference cycle
(`A=$B`, `B=$A`) is broken the same way, at the variable that comes first in
file order. Use `--no-expand` to turn interpolation off entirely.

#### Not supported, and why

The forms below are deliberately not implemented. Text using them is kept in
the value exactly as written rather than being an error, so that values
which merely contain `$` (passwords, templates) keep working. The one
exception is `#` in an unquoted value, which starts a comment: quote values
that contain one.

| Syntax | Why not | Use instead |
|--------|---------|-------------|
| `$(command)`, `` `command` `` | Loading configuration must never run programs. A `.env` file would otherwise execute arbitrary code whenever it is loaded, including from untrusted checkouts. Backticks are a quoting style here. | Compute the value before calling `dotenv`, and pass it in the environment or with `-v`. |
| `${VAR:=def}`, `${VAR=def}` | In a shell these also *assign* `VAR` as a side effect. In `.env` files, values resolve regardless of line order and file precedence, and a hidden assignment from inside another value would make the result depend on evaluation order. | Put `VAR=${VAR:-def}` on its own line. |
| `${#VAR}` | A string length is rarely meaningful in configuration, and `#` starts a comment in unquoted values. | Compute it in the program that reads the variable. |
| `${VAR:offset:len}`, `${VAR#pat}`, `${VAR%pat}`, `${VAR/pat/rep}`, `${VAR^^}`, `${VAR,,}` | String manipulation is a programming feature, not configuration. Each form adds parsing rules and binary size for very little use. | Store the final value, or transform it in the program. |
| `$((expr))` | Arithmetic: same reasoning as string manipulation. | Store the computed value. |
| `$1`, `$@`, `$?`, `$$`, ... | Positional and special parameters have no meaning in a `.env` file. | — |
| `~` expansion, globbing, word splitting | Values are plain strings. `dotenv` is not a shell, and doing any of these would change values in surprising ways. | Write the full path. |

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

Merge a version bump:

```sh
scripts/release.sh patch    # or minor, major
```

This branches `release/v<next>` off the latest `origin/main`, bumps the
version in `Cargo.toml` and `Cargo.lock`, commits, pushes (after asking),
and prints the link to open the pull request. Once it's merged and CI passes
on `main`, the [auto-release workflow](.github/workflows/auto-release.yml)
sees that `v<version>` doesn't exist yet and runs the
[release workflow](.github/workflows/release.yml) on that commit. It builds
every target, smoke-tests those that can run on their build machine, tests
the archives in containers, and only then tags the commit and publishes a
GitHub release with the archives and a `SHA256SUMS` file. Pushes that don't
change the version release nothing.

If a release fails, nothing is tagged: re-run it from the Actions tab, or
merge a fix (the next green push to `main` releases the same version).
Pushing a `v<version>` tag by hand also releases. Running the release
workflow by hand from the Actions tab is a dry run that publishes nothing.

## License

[MIT](LICENSE)
