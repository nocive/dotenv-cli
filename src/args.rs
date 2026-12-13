//! Command-line parsing, mirroring the `dotenv-cli` npm package.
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
  --no-expand        disable ${VAR} interpolation in .env values
  -q, --quiet[=bool] when false, report each file loaded on stderr (default: true)
  --debug            print the files that would be loaded and the -v variables, then exit
  -h, --help         print this help
  -V, --version      print the version

Use `--` before the command so that its flags are never taken as dotenv options.
";

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Args {
    pub paths: Vec<OsString>,
    /// `None`: no cascade. `Some(None)`: `-c`. `Some(Some(env))`: `-c env`.
    pub cascade: Option<Option<String>>,
    pub vars: Vec<(String, String)>,
    pub print: Option<String>,
    pub override_: bool,
    pub expand: bool,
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

fn parse_var(s: &str) -> Result<(String, String), String> {
    match s.split_once('=') {
        Some((k, v))
            if !k.is_empty() && k.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_') =>
        {
            Ok((k.to_owned(), v.to_owned()))
        }
        _ => Err(format!(
            "invalid variable, expected `-v name=value` but got `-v {s}`"
        )),
    }
}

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
        let (name, inline) = match arg.split_once('=') {
            Some((n, v)) => (n, Some(v)),
            None => (arg, None),
        };

        // A required option value: `-e=x` or `-e x`.
        let value = |it: &mut std::iter::Peekable<I::IntoIter>| -> Result<OsString, String> {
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

        match name {
            "-e" => args.paths.push(value(&mut it)?),
            "-v" => args.vars.push(parse_var(&utf8(value(&mut it)?)?)?),
            "-p" => args.print = Some(utf8(value(&mut it)?)?),
            "-c" => {
                // Optional value, like minimist: the next argument is taken
                // as the environment name unless it looks like an option.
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
            "-o" | "--override" => args.override_ = inline.map_or(Ok(true), parse_bool)?,
            "--expand" => args.expand = inline.map_or(Ok(true), parse_bool)?,
            "--no-expand" => args.expand = false,
            "-q" | "--quiet" => args.quiet = inline.map_or(Ok(true), parse_bool)?,
            "--no-quiet" => args.quiet = false,
            "--debug" => args.debug = true,
            "-h" | "--help" => args.help = true,
            "-V" | "--version" => args.version = true,
            _ => return Err(format!("unknown option `{arg}`")),
        }
    }
    args.command.extend(it);

    if args.cascade.is_some() && args.override_ {
        return Err("cascading env variables (-c) conflicts with overrides (-o)".into());
    }
    Ok(args)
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
        assert!(p(&["-v", "A-B=x"]).is_err());
        assert!(p(&["-c", "-o"]).is_err());
        assert!(p(&["-q=maybe"]).is_err());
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
