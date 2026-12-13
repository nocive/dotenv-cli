mod args;
mod expand;
mod parse;

use std::env;
use std::ffi::OsString;
use std::io::{self, Write};
use std::process::{self, Command};

use expand::Unset;

/// A variable read from a `.env` file that will be set for the command.
struct FileVar {
    key: String,
    value: String,
    expand: bool,
    /// Index of the file it was read from.
    file: usize,
}

/// Resolution state of a [`FileVar`] during interpolation.
enum State {
    Raw,
    InProgress,
    Done(String),
}

/// Resolves names against the environment the command will see:
/// `-v` variables, then `.env` variables, then the inherited environment.
struct Resolver<'a> {
    cli: &'a [(String, String)],
    vars: &'a [FileVar],
    state: Vec<State>,
    expand: bool,
}

impl Resolver<'_> {
    fn get(&mut self, name: &str) -> Result<Option<String>, Unset> {
        if let Some((_, v)) = self.cli.iter().rev().find(|(k, _)| k == name) {
            return Ok(Some(v.clone()));
        }
        if let Some(i) = self.vars.iter().position(|v| v.key == name) {
            // While a variable is being resolved, references to it (e.g.
            // `PATH=/x:$PATH`, or a cycle through other variables) see the
            // inherited value instead.
            if !matches!(self.state[i], State::InProgress) {
                return self.resolve(i).map(Some);
            }
        }
        Ok(env::var_os(name).map(|v| v.to_string_lossy().into_owned()))
    }

    fn resolve(&mut self, i: usize) -> Result<String, Unset> {
        match &self.state[i] {
            State::Done(v) => return Ok(v.clone()),
            State::InProgress => return Ok(String::new()),
            State::Raw => {}
        }
        let var = &self.vars[i];
        let value = if self.expand && var.expand {
            self.state[i] = State::InProgress;
            let raw = var.value.clone();
            expand::expand(&raw, &mut |n| self.get(n)).map_err(|mut e| {
                e.origin.get_or_insert(i);
                e
            })?
        } else {
            var.value.clone()
        };
        self.state[i] = State::Done(value.clone());
        Ok(value)
    }
}

fn fail(msg: &str) -> ! {
    eprintln!("dotenv: {msg}");
    process::exit(1);
}

/// Reads all files and applies the precedence rules.
///
/// Without override: the inherited environment wins, then the first file
/// defining a key. With override: the last file defining a key wins over
/// everything. Within one file the last definition of a key wins.
fn load(files: &[OsString], override_: bool, quiet: bool) -> Vec<FileVar> {
    let mut vars: Vec<FileVar> = Vec::new();
    for (file, path) in files.iter().enumerate() {
        let src = match std::fs::read(path) {
            Ok(b) => b,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => fail(&format!("{}: {e}", path.to_string_lossy())),
        };
        let src = String::from_utf8(src).unwrap_or_else(|_| {
            fail(&format!(
                "{}: file is not valid UTF-8",
                path.to_string_lossy()
            ))
        });

        // Last definition within the file wins.
        let mut entries: Vec<parse::Entry> = Vec::new();
        for e in parse::parse(&src) {
            match entries.iter_mut().find(|x| x.key == e.key) {
                Some(x) => *x = e,
                None => entries.push(e),
            }
        }
        if !quiet {
            eprintln!(
                "[dotenv] injecting env ({}) from {}",
                entries.len(),
                path.to_string_lossy()
            );
        }

        for e in entries {
            let existing = vars.iter().position(|v| v.key == e.key);
            let var = FileVar {
                file,
                key: e.key,
                value: e.value,
                expand: e.expand,
            };
            match existing {
                Some(i) if override_ => vars[i] = var,
                Some(_) => {}
                None if override_ || env::var_os(&var.key).is_none() => vars.push(var),
                None => {}
            }
        }
    }
    vars
}

fn main() {
    let args = args::parse(env::args_os().skip(1)).unwrap_or_else(|e| {
        eprintln!("dotenv: {e}\n\n{}", args::USAGE);
        process::exit(1)
    });
    let mut out = io::stdout().lock();

    if args.help {
        let _ = out.write_all(args::USAGE.as_bytes());
        return;
    }
    if args.version {
        let _ = writeln!(out, "dotenv {}", env!("CARGO_PKG_VERSION"));
        return;
    }

    let files = args.files();
    if args.debug {
        for f in &files {
            let _ = writeln!(out, "{}", f.to_string_lossy());
        }
        for (k, v) in &args.vars {
            let _ = writeln!(out, "{k}={v}");
        }
        return;
    }

    let mut vars = load(&files, args.override_, args.quiet);
    // `-v` wins over files: drop the file values it replaces, so they are
    // never evaluated (and a `${VAR:?msg}` check in them can't fail).
    vars.retain(|v| !args.vars.iter().any(|(k, _)| *k == v.key));
    let mut resolver = Resolver {
        cli: &args.vars,
        vars: &vars,
        state: vars.iter().map(|_| State::Raw).collect(),
        expand: args.expand,
    };

    // Resolve everything up front so that a failed `${VAR:?msg}` check stops
    // dotenv before it prints or runs anything, whichever variable it is in.
    let mut values = Vec::with_capacity(vars.len());
    for i in 0..vars.len() {
        match resolver.resolve(i) {
            Ok(v) => values.push(v),
            Err(e) => {
                let var = &vars[e.origin.unwrap_or(i)];
                fail(&format!(
                    "{}: {} (required by {} in {})",
                    e.name,
                    e.message,
                    var.key,
                    files[var.file].to_string_lossy()
                ))
            }
        }
    }

    if let Some(name) = &args.print {
        // Cannot fail: every `.env` variable is already resolved.
        let value = resolver.get(name).ok().flatten().unwrap_or_default();
        let _ = writeln!(out, "{value}");
        return;
    }

    let Some((program, rest)) = args.command.split_first() else {
        eprint!("{}", args::USAGE);
        process::exit(1)
    };

    let mut cmd = Command::new(program);
    cmd.args(rest);
    for (var, value) in vars.iter().zip(values) {
        cmd.env(&var.key, value);
    }
    for (k, v) in &args.vars {
        cmd.env(k, v);
    }
    drop(out);
    run(cmd, program);
}

/// Replaces this process with the command, so signals, the exit status and
/// the process id all belong to the command itself.
#[cfg(unix)]
fn run(mut cmd: Command, program: &OsString) -> ! {
    use std::os::unix::process::CommandExt;
    let mut err = cmd.exec();

    // An executable file without a `#!` line: run it with /bin/sh, as POSIX
    // `execvp` does. glibc already does this inside `exec`, musl does not;
    // doing it here makes every build behave the same.
    const ENOEXEC: i32 = 8; // the same on Linux, macOS and the BSDs
    if err.raw_os_error() == Some(ENOEXEC) {
        if let Some(path) = find_program(&cmd, program) {
            let mut sh = Command::new("/bin/sh");
            sh.arg(path).args(cmd.get_args());
            for (k, v) in cmd.get_envs() {
                if let Some(v) = v {
                    sh.env(k, v);
                }
            }
            err = sh.exec();
        }
    }

    eprintln!("dotenv: {}: {err}", program.to_string_lossy());
    process::exit(if err.kind() == io::ErrorKind::NotFound {
        127
    } else {
        126
    });
}

/// The file `exec` ran for `program`: `program` itself if it contains a `/`,
/// otherwise the first executable file named `program` in the command's PATH.
#[cfg(unix)]
fn find_program(cmd: &Command, program: &std::ffi::OsStr) -> Option<std::path::PathBuf> {
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::PermissionsExt;
    use std::path::Path;

    if program.as_bytes().contains(&b'/') {
        return Some(program.into());
    }
    let path = match cmd.get_envs().find(|(k, _)| *k == "PATH") {
        Some((_, v)) => v.map(std::ffi::OsStr::to_os_string),
        None => env::var_os("PATH"),
    }
    // The default musl uses when PATH is unset.
    .unwrap_or_else(|| "/usr/local/bin:/bin:/usr/bin".into());

    path.as_bytes()
        .split(|&c| c == b':')
        .map(|dir| match dir {
            b"" => Path::new(".").join(program),
            dir => Path::new(std::ffi::OsStr::from_bytes(dir)).join(program),
        })
        .find(|p| {
            std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        })
}

/// Windows has no exec: run the command as a child and forward its exit code.
#[cfg(not(unix))]
fn run(mut cmd: Command, program: &OsString) -> ! {
    #[cfg(windows)]
    {
        // Ctrl+C / Ctrl+Break reach every process attached to the console.
        // Ignore them here (with a handler, which, unlike the NULL handler,
        // is not inherited) and let the child decide how to exit.
        extern "system" fn ignore(_: u32) -> i32 {
            1
        }
        #[link(name = "kernel32")]
        extern "system" {
            fn SetConsoleCtrlHandler(
                handler: Option<extern "system" fn(u32) -> i32>,
                add: i32,
            ) -> i32;
        }
        unsafe {
            SetConsoleCtrlHandler(Some(ignore), 1);
        }
    }
    match cmd.status() {
        Ok(status) => process::exit(status.code().unwrap_or(1)),
        Err(e) => {
            eprintln!("dotenv: {}: {e}", program.to_string_lossy());
            process::exit(127);
        }
    }
}
