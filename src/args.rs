//! Command-line parsing.
//!
//! Options are only recognized before the command: parsing stops at `--` or
//! at the first argument that is not an option, so the command's own flags
//! are always passed through untouched.

use std::ffi::OsString;

pub const USAGE: &str = "\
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
";

/// The first line of [`USAGE`].
pub const USAGE_LINE: &str = "Usage: dotenv [options] [--] <command> [args...]";

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Args {
    pub paths: Vec<OsString>,
    /// `None`: no cascade. `Some(None)`: `-c`. `Some(Some(env))`: `-c env`.
    pub cascade: Option<Option<String>>,
    pub vars: Vec<(String, String)>,
    pub print: Option<String>,
    pub override_: bool,
    pub expand: bool,
    pub ignore_env: bool,
    /// `-k` patterns: a name, or a prefix followed by `*`.
    pub keep: Vec<String>,
    pub quiet: bool,
    pub debug: bool,
    pub help: bool,
    pub version: bool,
    pub command: Vec<OsString>,
}

impl Args {
    /// The files to load, in precedence order (cascade applied).
    pub fn files(&self) -> Vec<OsString> {
        let base: Vec<OsString> = if self.paths.is_empty() {
            vec![OsString::from(".env")]
        } else {
            self.paths.clone()
        };
        let Some(cascade) = &self.cascade else {
            return base;
        };
        let with = |p: &OsString, suffix: &str| {
            let mut s = p.clone();
            s.push(suffix);
            s
        };
        let mut out = Vec::new();
        for p in &base {
            if let Some(env) = cascade {
                out.push(with(p, &format!(".{env}.local")));
                out.push(with(p, ".local"));
                out.push(with(p, &format!(".{env}")));
            } else {
                out.push(with(p, ".local"));
            }
            out.push(p.clone());
        }
        out
    }
}

fn parse_bool(v: &str) -> Result<bool, String> {
    match v {
        "true" | "1" | "yes" => Ok(true),
        "false" | "0" | "no" => Ok(false),
        _ => Err(format!("invalid boolean value `{v}`")),
    }
}

/// A `-k` pattern: a variable name, optionally ending in `*` (a prefix).
fn parse_keep(s: &str) -> Result<String, String> {
    let name = s.strip_suffix('*').unwrap_or(s);
    if name.is_empty() || name.contains('*') || name.contains('=') {
        return Err(format!(
            "invalid pattern `-k {s}`, expected a variable name, optionally ending in `*`"
        ));
    }
    Ok(s.to_owned())
}

fn parse_var(s: &str) -> Result<(String, String), String> {
    match s.split_once('=') {
        Some((k, v)) if crate::parse::is_valid_key(k) => Ok((k.to_owned(), v.to_owned())),
        _ => Err(format!(
            "invalid variable, expected `-v name=value` but got `-v {s}`"
        )),
    }
}

/// Short options that take a value (`-c`'s is optional).
fn takes_value(c: char) -> bool {
    matches!(c, 'e' | 'v' | 'p' | 'c' | 'k')
}

type Argv<I> = std::iter::Peekable<I>;

pub fn parse<I: IntoIterator<Item = OsString>>(argv: I) -> Result<Args, String> {
    let mut args = Args {
        expand: true,
        quiet: true,
        ..Args::default()
    };
    let mut it = argv.into_iter().peekable();

    while let Some(raw) = it.next() {
        let is_option = {
            let b = raw.as_encoded_bytes();
            b.len() > 1 && b[0] == b'-'
        };
        if !is_option {
            args.command.push(raw);
            break;
        }
        if raw == "--" {
            break;
        }
        let arg = raw
            .to_str()
            .ok_or_else(|| format!("unknown option `{}`", raw.to_string_lossy()))?;

        if arg.starts_with("--") {
            let (name, inline) = match arg.split_once('=') {
                Some((n, v)) => (n, Some(v)),
                None => (arg, None),
            };
            apply(&mut args, name, inline, &mut it)?;
            continue;
        }

        // Short options: possibly combined (`-oq`), with an attached value
        // (`-e.env.local`, `-ctest`) or with `=` (`-e=x`, `-q=false`).
        let body = &arg[1..];
        for (idx, c) in body.char_indices() {
            let rest = &body[idx + c.len_utf8()..];
            let name = format!("-{c}");
            if takes_value(c) {
                let inline = match rest.strip_prefix('=') {
                    Some(v) => Some(v),
                    None if rest.is_empty() => None,
                    None => Some(rest),
                };
                apply(&mut args, &name, inline, &mut it)?;
                break;
            }
            if let Some(v) = rest.strip_prefix('=') {
                apply(&mut args, &name, Some(v), &mut it)?;
                break;
            }
            apply(&mut args, &name, None, &mut it)?;
        }
    }
    args.command.extend(it);

    if args.cascade.is_some() && args.override_ {
        return Err("cascading env variables (-c) conflicts with overrides (-o)".into());
    }
    if !args.keep.is_empty() && !args.ignore_env {
        return Err("`-k` only applies with `-i` (--ignore-env)".into());
    }
    Ok(args)
}

/// Applies one option. `inline` is a value given in the same argument.
fn apply<I: Iterator<Item = OsString>>(
    args: &mut Args,
    name: &str,
    inline: Option<&str>,
    it: &mut Argv<I>,
) -> Result<(), String> {
    let value = |it: &mut Argv<I>| -> Result<OsString, String> {
        match inline {
            Some(v) => Ok(v.into()),
            None => it
                .next()
                .ok_or_else(|| format!("option `{name}` requires a value")),
        }
    };
    let utf8 = |v: OsString| {
        v.into_string()
            .map_err(|_| format!("value of `{name}` is not valid UTF-8"))
    };
    let flag = || match inline {
        Some(_) => Err(format!("option `{name}` does not take a value")),
        None => Ok(true),
    };
    let boolean = || inline.map_or(Ok(true), parse_bool);

    match name {
        "-e" => args.paths.push(value(it)?),
        "-v" => args.vars.push(parse_var(&utf8(value(it)?)?)?),
        "-p" => args.print = Some(utf8(value(it)?)?),
        "-k" | "--keep" => args.keep.push(parse_keep(&utf8(value(it)?)?)?),
        "-i" | "--ignore-env" => args.ignore_env = flag()?,
        "-c" => {
            // Optional value: the next argument is taken as the
            // environment name unless it looks like an option.
            let env = match inline {
                Some(v) => Some(v.to_owned()),
                None => match it.peek() {
                    Some(n) if !n.as_encoded_bytes().starts_with(b"-") => {
                        Some(utf8(it.next().unwrap())?)
                    }
                    _ => None,
                },
            };
            args.cascade = Some(env.filter(|e| !e.is_empty()));
        }
        "-o" | "--override" => args.override_ = boolean()?,
        "--expand" => args.expand = boolean()?,
        "--no-expand" => args.expand = !flag()?,
        "-q" | "--quiet" => args.quiet = boolean()?,
        "--no-quiet" => args.quiet = !flag()?,
        "--debug" => args.debug = flag()?,
        "-h" | "--help" => args.help = flag()?,
        "-V" | "--version" => args.version = flag()?,
        _ => return Err(format!("unknown option `{name}`")),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(a: &[&str]) -> Result<Args, String> {
        parse(a.iter().map(OsString::from))
    }

    fn files(a: &[&str]) -> Vec<String> {
        p(a).unwrap()
            .files()
            .into_iter()
            .map(|f| f.into_string().unwrap())
            .collect()
    }

    #[test]
    fn defaults() {
        let a = p(&["cmd", "-x", "--", "y"]).unwrap();
        assert!(a.expand && a.quiet && !a.override_);
        assert_eq!(a.command, vec!["cmd", "-x", "--", "y"]);
        assert_eq!(files(&[]), vec![".env"]);
    }

    #[test]
    fn double_dash() {
        let a = p(&["-e", "a", "--", "-e", "b"]).unwrap();
        assert_eq!(a.paths, vec!["a"]);
        assert_eq!(a.command, vec!["-e", "b"]);
    }

    #[test]
    fn options() {
        let a = p(&[
            "-e",
            "a",
            "-e=b",
            "-v",
            "X=1",
            "-v=Y=a=b",
            "-p",
            "X",
            "-o",
            "--no-expand",
            "--quiet=false",
            "--debug",
        ])
        .unwrap();
        assert_eq!(a.paths, vec!["a", "b"]);
        assert_eq!(
            a.vars,
            vec![("X".into(), "1".into()), ("Y".into(), "a=b".into())]
        );
        assert_eq!(a.print.as_deref(), Some("X"));
        assert!(a.override_ && !a.expand && !a.quiet && a.debug);
    }

    #[test]
    fn bad_input() {
        assert!(p(&["-e"]).is_err());
        assert!(p(&["--nope"]).is_err());
        assert!(p(&["-v", "NOEQ"]).is_err());
        assert!(p(&["-v", "=x"]).is_err());
        assert!(p(&["-v", "A B=x"]).is_err());
        assert!(p(&["-v", "A$=x"]).is_err());
        assert!(p(&["-c", "-o"]).is_err());
        assert!(p(&["-q=maybe"]).is_err());
        assert!(p(&["-ox"]).is_err());
    }

    #[test]
    fn flags_reject_values() {
        for a in [
            "--no-expand=false",
            "--no-quiet=1",
            "--debug=yes",
            "--help=x",
            "-h=x",
            "-V=1",
            "--version=1",
        ] {
            let e = p(&[a]).unwrap_err();
            assert!(e.contains("does not take a value"), "{a}: {e}");
        }
    }

    #[test]
    fn cli_variable_names_match_env_file_keys() {
        let a = p(&["-v", "my.key=1", "-v", "my-key=2", "-v", "_x9=3"]).unwrap();
        assert_eq!(a.vars.len(), 3);
    }

    #[test]
    fn combined_short_options() {
        let a = p(&["-oq=false", "-e.env.local", "-ea", "-vK=V", "-pK", "cmd"]).unwrap();
        assert!(a.override_ && !a.quiet);
        assert_eq!(a.paths, vec![".env.local", "a"]);
        assert_eq!(a.vars, vec![("K".into(), "V".into())]);
        assert_eq!(a.print.as_deref(), Some("K"));
        assert_eq!(a.command, vec!["cmd"]);

        let a = p(&["-oe", "x.env", "-qV"]).unwrap();
        assert!(a.override_ && a.quiet && a.version);
        assert_eq!(a.paths, vec!["x.env"]);

        assert_eq!(files(&["-ctest"]), files(&["-c", "test"]));
        assert_eq!(files(&["-qc", "dev"]), files(&["-c", "dev"]));
        assert_eq!(files(&["-qc"]), files(&["-c"]));
    }

    /// Every option the parser accepts is documented in USAGE, and the
    /// other way around.
    #[test]
    fn usage_lists_every_option() {
        const OPTIONS: &[&str] = &[
            "-e",
            "-c",
            "-v",
            "-p",
            "-o",
            "--override",
            "--expand",
            "--no-expand",
            "-i",
            "--ignore-env",
            "-k",
            "--keep",
            "-q",
            "--quiet",
            "--no-quiet",
            "--debug",
            "-h",
            "--help",
            "-V",
            "--version",
        ];
        let mut documented: Vec<&str> = USAGE
            .split(|c: char| c.is_whitespace() || "()[],=`:;".contains(c))
            .filter(|t| t.starts_with('-') && t.len() > 1 && *t != "--")
            .filter(|t| {
                t.chars()
                    .nth(1)
                    .is_some_and(|c| c.is_ascii_alphabetic() || c == '-')
            })
            .collect();
        documented.sort();
        documented.dedup();
        // Examples of combined forms in the text.
        documented.retain(|t| !["-oq", "-e.env.local"].contains(t));
        let mut expected = OPTIONS.to_vec();
        expected.sort();
        assert_eq!(documented, expected);

        for o in OPTIONS {
            let with_value = ["-e", "-v", "-p", "-k", "--keep"].contains(o);
            let mut argv: Vec<&str> = if with_value {
                vec![o, if *o == "-v" { "K=V" } else { "x" }]
            } else {
                vec![o]
            };
            if ["-k", "--keep"].contains(o) {
                argv.push("-i");
            }
            assert!(p(&argv).is_ok(), "{o} is documented but not accepted");
        }
    }

    #[test]
    fn ignore_env_and_keep() {
        let a = p(&["cmd"]).unwrap();
        assert!(!a.ignore_env && a.keep.is_empty());

        let a = p(&["-i", "-k", "PATH", "--keep=APP_*", "-kHOME", "cmd"]).unwrap();
        assert!(a.ignore_env);
        assert_eq!(a.keep, vec!["PATH", "APP_*", "HOME"]);
        assert_eq!(a.command, vec!["cmd"]);

        let a = p(&["-ik", "PATH", "--ignore-env", "--keep", "X"]).unwrap();
        assert!(a.ignore_env);
        assert_eq!(a.keep, vec!["PATH", "X"]);
        assert_eq!(p(&["-qik=A*"]).unwrap().keep, vec!["A*"]);
    }

    #[test]
    fn keep_errors() {
        let e = p(&["-k", "PATH"]).unwrap_err();
        assert!(e.contains("only applies with `-i`"), "{e}");
        assert!(p(&["-i", "-k"]).is_err());
        assert!(p(&["--ignore-env=1"]).is_err());
        for bad in ["", "*", "**", "A*B", "*A", "A**", "A=B"] {
            let e = p(&["-i", "-k", bad]).unwrap_err();
            assert!(e.contains("invalid pattern"), "{bad}: {e}");
        }
    }

    #[test]
    fn empty_var_value_allowed() {
        assert_eq!(
            p(&["-v", "A="]).unwrap().vars,
            vec![("A".into(), "".into())]
        );
    }

    #[test]
    fn cascade() {
        assert_eq!(files(&["-c"]), vec![".env.local", ".env"]);
        assert_eq!(files(&["-c", "--", "x"]), vec![".env.local", ".env"]);
        assert_eq!(
            files(&["-c", "test"]),
            vec![".env.test.local", ".env.local", ".env.test", ".env"]
        );
        assert_eq!(
            files(&["-c=prod"]),
            vec![".env.prod.local", ".env.local", ".env.prod", ".env"]
        );
        assert_eq!(files(&["-e", "../x", "-c"]), vec!["../x.local", "../x"]);
    }

    #[test]
    fn dash_alone_is_a_command() {
        assert_eq!(p(&["-"]).unwrap().command, vec!["-"]);
    }
}
