//! End-to-end tests against the compiled `dotenv` binary.

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

struct Dir(PathBuf);

impl Dir {
    fn new(files: &[(&str, &str)]) -> Dir {
        static N: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "dotenv-cli-test-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        for (name, content) in files {
            fs::write(dir.join(name), content).unwrap();
        }
        Dir(dir)
    }

    fn run(&self, args: &[&str]) -> Output {
        self.run_env(args, &[])
    }

    fn run_env(&self, args: &[&str], env: &[(&str, &str)]) -> Output {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_dotenv"));
        cmd.current_dir(&self.0).args(args);
        for var in ["FOO", "BAR", "BAZ", "A", "B", "C", "MODE"] {
            cmd.env_remove(var);
        }
        cmd.envs(env.iter().copied());
        cmd.output().unwrap()
    }

    /// `dotenv <args> -p <name>`, returning the printed value.
    fn print(&self, args: &[&str], name: &str) -> String {
        self.print_env(args, name, &[])
    }

    fn print_env(&self, args: &[&str], name: &str, env: &[(&str, &str)]) -> String {
        let mut a = args.to_vec();
        a.extend(["-p", name]);
        let out = self.run_env(&a, env);
        assert!(out.status.success(), "{out:?}");
        let s = String::from_utf8(out.stdout).unwrap();
        s.strip_suffix('\n').unwrap_or(&s).to_owned()
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn loads_dot_env_by_default() {
    let d = Dir::new(&[(".env", "FOO=from-dotenv\n")]);
    assert_eq!(d.print(&[], "FOO"), "from-dotenv");
    assert_eq!(d.print(&[], "UNSET_VARIABLE"), "");
}

#[test]
fn missing_files_are_ignored() {
    let d = Dir::new(&[]);
    assert_eq!(d.print(&["-e", "nope.env"], "FOO"), "");
}

#[test]
fn existing_env_wins_unless_override() {
    let d = Dir::new(&[(".env", "FOO=file\n")]);
    assert_eq!(d.print_env(&[], "FOO", &[("FOO", "shell")]), "shell");
    assert_eq!(d.print_env(&["-o"], "FOO", &[("FOO", "shell")]), "file");
    assert_eq!(
        d.print_env(&["--override"], "FOO", &[("FOO", "shell")]),
        "file"
    );
}

#[test]
fn file_precedence() {
    let d = Dir::new(&[("a.env", "FOO=a\n"), ("b.env", "FOO=b\nBAR=b\n")]);
    assert_eq!(d.print(&["-e", "a.env", "-e", "b.env"], "FOO"), "a");
    assert_eq!(d.print(&["-e", "a.env", "-e", "b.env"], "BAR"), "b");
    assert_eq!(d.print(&["-o", "-e", "a.env", "-e", "b.env"], "FOO"), "b");
}

#[test]
fn last_definition_in_a_file_wins() {
    let d = Dir::new(&[(".env", "FOO=1\nFOO=2\n")]);
    assert_eq!(d.print(&[], "FOO"), "2");
}

#[test]
fn cli_vars_win_over_everything() {
    let d = Dir::new(&[(".env", "FOO=file\n")]);
    assert_eq!(
        d.print_env(&["-v", "FOO=cli"], "FOO", &[("FOO", "shell")]),
        "cli"
    );
    assert_eq!(
        d.print_env(&["-o", "-v", "FOO=cli"], "FOO", &[("FOO", "shell")]),
        "cli"
    );
}

#[test]
fn cascade() {
    let d = Dir::new(&[
        (".env", "A=env\nB=env\nC=env\nMODE=env\n"),
        (".env.local", "A=local\nB=local\n"),
        (".env.test", "A=test\nB=test\nC=test\n"),
        (".env.test.local", "A=test.local\n"),
    ]);
    assert_eq!(d.print(&["-c"], "A"), "local");
    assert_eq!(d.print(&["-c", "test"], "A"), "test.local");
    assert_eq!(d.print(&["-c", "test"], "B"), "local");
    assert_eq!(d.print(&["-c", "test"], "C"), "test");
    assert_eq!(d.print(&["-c", "test"], "MODE"), "env");
    assert!(!d.run(&["-c", "-o", "-p", "A"]).status.success());
}

#[test]
fn interpolation() {
    let d = Dir::new(&[
        (
            ".env",
            "HOST=localhost\n\
             URL=http://${HOST}:${PORT}/$NAME\n\
             PORT=8080\n\
             DEF=${MISSING:-fallback}\n\
             LIT='${HOST}'\n\
             ESC=\\$HOST\n\
             SHELLVAR=${FROM_SHELL}\n\
             CYCLE_A=$CYCLE_B\n\
             CYCLE_B=$CYCLE_A\n",
        ),
        ("other.env", "NAME=${HOST}-app\n"),
    ]);
    let a = ["-e", ".env", "-e", "other.env"];
    assert_eq!(d.print(&a, "URL"), "http://localhost:8080/localhost-app");
    assert_eq!(d.print(&a, "DEF"), "fallback");
    assert_eq!(d.print(&a, "LIT"), "${HOST}");
    assert_eq!(d.print(&a, "ESC"), "$HOST");
    assert_eq!(d.print_env(&a, "SHELLVAR", &[("FROM_SHELL", "x")]), "x");
    assert_eq!(d.print(&a, "CYCLE_A"), "");
    // The inherited environment wins over the file in references as well.
    assert_eq!(
        d.print_env(&a, "URL", &[("HOST", "example.com")]),
        "http://example.com:8080/example.com-app"
    );
    // ... and so do -v variables.
    assert_eq!(d.print(&["-v", "PORT=1"], "URL"), "http://localhost:1/");
    // Values from the inherited environment are never expanded.
    assert_eq!(d.print_env(&[], "RAW", &[("RAW", "$HOST")]), "$HOST");
}

#[test]
fn no_expand() {
    let d = Dir::new(&[(".env", "A=1\nB=$A-${A}\n")]);
    assert_eq!(d.print(&["--no-expand"], "B"), "$A-${A}");
}

#[test]
fn debug_lists_files_and_vars() {
    let d = Dir::new(&[]);
    let out = d.run(&["--debug", "-e", "x", "-c", "dev", "-v", "K=V"]);
    assert!(out.status.success());
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        "x.dev.local\nx.local\nx.dev\nx\nK=V\n"
    );
}

#[test]
fn usage_errors() {
    let d = Dir::new(&[]);
    assert_eq!(d.run(&[]).status.code(), Some(1));
    assert_eq!(d.run(&["--bogus"]).status.code(), Some(1));
    assert_eq!(d.run(&["-v", "nope"]).status.code(), Some(1));
    assert_eq!(
        d.run(&["--", "this-command-does-not-exist-xyz"])
            .status
            .code(),
        Some(127)
    );
    assert!(d.run(&["--help"]).status.success());
    assert!(d.run(&["--version"]).status.success());
}

#[cfg(unix)]
#[test]
fn runs_command_with_env_args_and_exit_code() {
    let d = Dir::new(&[(".env", "FOO=\"hello world\"\nBAR=$FOO!\n")]);
    let out = d.run(&[
        "--",
        "sh",
        "-c",
        "printf '%s|%s|%s' \"$FOO\" \"$BAR\" \"$1\"; exit 7",
        "sh",
        "-e",
    ]);
    assert_eq!(out.status.code(), Some(7));
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        "hello world|hello world!|-e"
    );

    // Without `--`, options after the command belong to the command.
    let out = d.run(&["sh", "-c", "printf %s \"$FOO\""]);
    assert_eq!(String::from_utf8(out.stdout).unwrap(), "hello world");
}

#[cfg(unix)]
#[test]
fn quiet_false_reports_loaded_files() {
    let d = Dir::new(&[(".env", "FOO=1\nBAR=2\n")]);
    let out = d.run(&["--quiet=false", "--", "true"]);
    assert!(out.status.success());
    assert_eq!(
        String::from_utf8(out.stderr).unwrap(),
        "[dotenv] injecting env (2) from .env\n"
    );
}
