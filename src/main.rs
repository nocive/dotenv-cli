mod args;
mod expand;
mod parse;

use std::env;
use std::ffi::{OsStr, OsString};
use std::io::{self, Write};
use std::process;
#[cfg(not(unix))]
use std::process::Command;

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

/// The inherited environment, as `(name, value)` pairs.
type Env = Vec<(OsString, OsString)>;

/// The inherited environment the command starts from: all of it, or with
/// `-i` only the variables kept with `-k`. Precedence, interpolation and the
/// command all see this, never the process environment directly, so a
/// dropped variable can't reach the command through a `.env` reference.
fn inherited(args: &args::Args) -> Env {
    env::vars_os()
        .filter(|(k, _)| !args.ignore_env || args.keep.iter().any(|p| keeps(p, k)))
        .collect()
}

/// Whether the `-k` pattern (a name, or a prefix followed by `*`) matches
/// `name`.
fn keeps(pattern: &str, name: &OsStr) -> bool {
    let name = name.as_encoded_bytes();
    match pattern.strip_suffix('*') {
        Some(prefix) => {
            name.len() >= prefix.len() && same_name(&name[..prefix.len()], prefix.as_bytes())
        }
        None => same_name(name, pattern.as_bytes()),
    }
}

/// Whether two environment variable names are the same: Windows ignores
/// case (`Path` is `PATH`), Unix doesn't.
fn same_name(a: &[u8], b: &[u8]) -> bool {
    if cfg!(windows) {
        a.eq_ignore_ascii_case(b)
    } else {
        a == b
    }
}

/// The value of `name` in the inherited environment.
fn lookup<'a>(env: &'a Env, name: &str) -> Option<&'a OsString> {
    env.iter()
        .find(|(k, _)| same_name(k.as_encoded_bytes(), name.as_bytes()))
        .map(|(_, v)| v)
}

/// Resolves names against the environment the command will see:
/// `-v` variables, then `.env` variables, then the inherited environment.
struct Resolver<'a> {
    cli: &'a [(String, String)],
    vars: &'a [FileVar],
    inherited: &'a Env,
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
        Ok(lookup(self.inherited, name).map(|v| v.to_string_lossy().into_owned()))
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

/// A command-line usage error.
fn usage_error(msg: &str) -> ! {
    eprintln!(
        "dotenv: {msg}\n{}\nTry 'dotenv --help' for more information.",
        args::USAGE_LINE
    );
    process::exit(1);
}

/// Reads all files and applies the precedence rules.
///
/// `-v` variables win over everything, so file values for them are dropped.
/// Without override: the inherited environment wins, then the first file
/// defining a key. With override: the last file defining a key wins over
/// the environment. Within one file the last definition of a key wins.
/// Variables dropped by `-i` don't count as inherited.
fn load(files: &[OsString], args: &args::Args, inherited: &Env) -> Vec<FileVar> {
    let override_ = args.override_;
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
        let mut applied = 0;
        for e in entries {
            if args.vars.iter().any(|(k, _)| *k == e.key) {
                continue;
            }
            let existing = vars.iter().position(|v| v.key == e.key);
            let var = FileVar {
                file,
                key: e.key,
                value: e.value,
                expand: e.expand,
            };
            match existing {
                Some(i) if override_ => vars[i] = var,
                Some(_) => continue,
                None if override_ || lookup(inherited, &var.key).is_none() => vars.push(var),
                None => continue,
            }
            applied += 1;
        }
        if !args.quiet {
            eprintln!(
                "[dotenv] injecting env ({applied}) from {}",
                path.to_string_lossy()
            );
        }
    }
    vars
}

fn main() {
    let args = args::parse(env::args_os().skip(1)).unwrap_or_else(|e| usage_error(&e));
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
        if args.ignore_env {
            // Names only: the values may be secrets.
            for (k, _) in inherited(&args) {
                let _ = writeln!(out, "{} (inherited)", k.to_string_lossy());
            }
        }
        return;
    }

    let inherited = inherited(&args);
    let vars = load(&files, &args, &inherited);
    let mut resolver = Resolver {
        cli: &args.vars,
        vars: &vars,
        inherited: &inherited,
        state: vars.iter().map(|_| State::Raw).collect(),
        expand: args.expand,
    };

    // Resolve everything up front so that a failed `${VAR:?msg}` check stops
    // dotenv before it prints or runs anything, whichever variable it is in.
    let mut values = Vec::with_capacity(vars.len());
    for i in 0..vars.len() {
        match resolver.resolve(i) {
            Ok(v) if v.contains('\0') => {
                let var = &vars[i];
                fail(&format!(
                    "{}: {}: value contains a NUL byte, which can't be passed to a command",
                    files[var.file].to_string_lossy(),
                    var.key
                ))
            }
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
        usage_error("no command given")
    };

    let mut env: Vec<(&str, &str)> = vars
        .iter()
        .map(|v| v.key.as_str())
        .zip(values.iter().map(String::as_str))
        .collect();
    env.extend(args.vars.iter().map(|(k, v)| (k.as_str(), v.as_str())));
    drop(out);
    // On Windows the child otherwise inherits this process's environment
    // as it is: only replace it with `-i`.
    #[cfg(not(unix))]
    let inherited = args.ignore_env.then_some(inherited);
    run(program, rest, inherited, &env);
}

#[cfg(unix)]
use unix::run;

/// Running the command on Unix: `exec` in place of this process, so signals,
/// the exit status and the process id all belong to the command itself.
///
/// This calls `execve` directly instead of `execvp`, so that the PATH search
/// and the handling of files without `#!` are the same with every libc:
/// glibc's `execvp` hands *any* file the kernel rejects to /bin/sh (even a
/// binary for another architecture), musl's never does. Here only files that
/// look like scripts go to /bin/sh, as POSIX intends.
#[cfg(unix)]
mod unix {
    use std::ffi::{c_char, c_int, CString, OsStr, OsString};
    use std::io;
    use std::os::unix::ffi::OsStrExt;
    use std::path::{Path, PathBuf};
    use std::{process, ptr};

    extern "C" {
        fn execve(
            path: *const c_char,
            argv: *const *const c_char,
            envp: *const *const c_char,
        ) -> c_int;
        fn signal(signum: c_int, handler: usize) -> usize;
    }
    const SIGPIPE: c_int = 13; // the same on Linux, macOS and the BSDs
    const SIG_DFL: usize = 0;
    // errno values, the same on Linux, macOS and the BSDs.
    const ENOENT: i32 = 2;
    const ENOEXEC: i32 = 8;
    const EACCES: i32 = 13;
    const ENOTDIR: i32 = 20;
    const E2BIG: i32 = 7;
    /// The search path when PATH is unset (musl's default).
    const DEFAULT_PATH: &[u8] = b"/usr/local/bin:/bin:/usr/bin";

    fn cstring(s: &OsStr) -> CString {
        // Arguments and environment can't contain NUL: the OS passed them
        // to us as C strings, and `.env` values were checked.
        CString::new(s.as_bytes()).expect("no NUL bytes")
    }

    /// A NULL-terminated array of pointers into `strings`.
    fn pointers(strings: &[CString]) -> Vec<*const c_char> {
        strings
            .iter()
            .map(|s| s.as_ptr())
            .chain([ptr::null()])
            .collect()
    }

    /// Replaces the process with `path`, or returns the error.
    fn exec(path: &Path, argv: &[CString], envp: &[*const c_char]) -> io::Error {
        let path = cstring(path.as_os_str());
        let argv = pointers(argv);
        unsafe { execve(path.as_ptr(), argv.as_ptr(), envp.as_ptr()) };
        io::Error::last_os_error()
    }

    pub fn run(
        program: &OsString,
        args: &[OsString],
        mut environ: super::Env,
        vars: &[(&str, &str)],
    ) -> ! {
        // The environment: inherited, then our variables on top.
        for (k, v) in vars {
            match environ.iter_mut().find(|(ek, _)| ek == k) {
                Some(e) => e.1 = (*v).into(),
                None => environ.push(((*k).into(), (*v).into())),
            }
        }
        let path_var = environ
            .iter()
            .find(|(k, _)| k == "PATH")
            .map(|(_, v)| v.clone());
        let env_strings: Vec<CString> = environ
            .iter()
            .map(|(k, v)| {
                let mut kv = k.clone();
                kv.push("=");
                kv.push(v);
                cstring(&kv)
            })
            .collect();
        let envp = pointers(&env_strings);

        let argv: Vec<CString> = std::iter::once(program)
            .chain(args)
            .map(|a| cstring(a))
            .collect();

        // Rust ignores SIGPIPE; the command must start with the default.
        unsafe { signal(SIGPIPE, SIG_DFL) };

        // Candidates, as `execvp` searches them.
        let candidates: Vec<PathBuf> = if program.is_empty() {
            Vec::new()
        } else if program.as_bytes().contains(&b'/') {
            vec![PathBuf::from(program)]
        } else {
            let search = path_var.as_ref().map_or(DEFAULT_PATH, |p| p.as_bytes());
            search
                .split(|&c| c == b':')
                .map(|dir| match dir {
                    b"" => Path::new(".").join(program),
                    dir => Path::new(OsStr::from_bytes(dir)).join(program),
                })
                .collect()
        };

        // Like `execvp`: keep looking past "not found" and "permission
        // denied" (reported if nothing else is found), stop at anything else.
        let mut not_found = None;
        let mut denied = None;
        let mut failed = None;
        for path in &candidates {
            let e = exec(path, &argv, &envp);
            match e.raw_os_error() {
                Some(ENOEXEC) if looks_like_script(path) => {
                    let mut sh_argv =
                        vec![cstring(OsStr::new("/bin/sh")), cstring(path.as_os_str())];
                    sh_argv.extend(argv[1..].iter().cloned());
                    failed = Some(exec(Path::new("/bin/sh"), &sh_argv, &envp));
                    break;
                }
                Some(ENOENT | ENOTDIR) => not_found = Some(e),
                Some(EACCES) => denied = Some(e),
                _ => {
                    failed = Some(e);
                    break;
                }
            }
        }
        let err = failed
            .or(denied)
            .or(not_found)
            .unwrap_or_else(|| io::Error::new(io::ErrorKind::NotFound, "command not found"));

        if err.raw_os_error() == Some(E2BIG) {
            too_big(program, &env_strings);
        }
        eprintln!("dotenv: {}: {err}", program.to_string_lossy());
        process::exit(if err.kind() == io::ErrorKind::NotFound {
            127
        } else {
            126
        });
    }

    /// Explains an E2BIG ("Argument list too long") that's really about the
    /// environment: Linux limits each variable (`NAME=value`) to 32 pages,
    /// usually 128 KiB, on top of the total for arguments and environment.
    #[cfg(target_os = "linux")]
    fn too_big(program: &OsString, env: &[CString]) {
        extern "C" {
            fn sysconf(name: c_int) -> std::ffi::c_long;
        }
        const _SC_PAGESIZE: c_int = 30;
        let limit = 32 * unsafe { sysconf(_SC_PAGESIZE) }.max(4096) as usize;
        // The kernel counts the terminating NUL.
        if let Some(var) = env.iter().find(|s| s.as_bytes().len() + 1 > limit) {
            let bytes = var.as_bytes();
            let name = &bytes[..bytes.iter().position(|&c| c == b'=').unwrap_or(0)];
            eprintln!(
                "dotenv: {}: can't run it: variable {} is {} bytes, more than the {limit} bytes Linux allows per variable",
                program.to_string_lossy(),
                String::from_utf8_lossy(name),
                bytes.len() - name.len() - 1,
            );
            process::exit(126);
        }
    }
    #[cfg(not(target_os = "linux"))]
    fn too_big(_: &OsString, _: &[CString]) {}

    /// Whether a file that `execve` rejected is a script without `#!`
    /// rather than, say, a binary for another architecture (whose "exec
    /// format error" is the useful message): it must not start with a known
    /// binary magic number or contain NUL bytes near the start.
    fn looks_like_script(path: &Path) -> bool {
        use std::io::Read;
        let mut head = [0u8; 512];
        let Ok(n) = std::fs::File::open(path).and_then(|mut f| f.read(&mut head)) else {
            return false;
        };
        let head = &head[..n];
        const MAGIC: &[&[u8]] = &[
            b"\x7fELF",
            b"\xfe\xed\xfa\xce",
            b"\xfe\xed\xfa\xcf",
            b"\xce\xfa\xed\xfe",
            b"\xcf\xfa\xed\xfe",
            b"\xca\xfe\xba\xbe",
            b"MZ",
        ];
        !MAGIC.iter().any(|m| head.starts_with(m)) && !head.contains(&0)
    }
}

/// Windows has no exec: run the command as a child and forward its exit code.
/// `inherited` replaces the environment the child would inherit (`-i`).
#[cfg(not(unix))]
fn run(program: &OsString, args: &[OsString], inherited: Option<Env>, vars: &[(&str, &str)]) -> ! {
    let mut cmd = Command::new(program);
    if let Some(inherited) = inherited {
        cmd.env_clear().envs(inherited);
    }
    cmd.args(args).envs(vars.iter().copied());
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
