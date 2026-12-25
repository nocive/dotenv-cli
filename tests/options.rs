//! Command-line options: accepted forms, informational modes and errors.

mod common;
use common::Dir;

const MISSING_CMD: &str = "dotenv-test-no-such-command";

#[test]
fn help() {
    let d = Dir::new(&[]);
    for flag in ["--help", "-h"] {
        let out = d.dotenv(&[flag]).run();
        out.assert_code(0);
        assert!(
            out.stdout
                .starts_with("Usage: dotenv [options] [--] <command> [args...]"),
            "{out:?}"
        );
        assert!(out.stderr.is_empty());
    }
    // Help never runs the command.
    d.dotenv(&["--help", "--", MISSING_CMD])
        .run()
        .assert_code(0);
}

#[test]
fn version() {
    let d = Dir::new(&[]);
    for flag in ["--version", "-V"] {
        let out = d.dotenv(&[flag]).run();
        out.assert_code(0);
        assert_eq!(
            out.stdout,
            format!("dotenv {}\n", env!("CARGO_PKG_VERSION"))
        );
    }
}

#[test]
fn no_command_prints_usage_and_fails() {
    let d = Dir::new(&[(".env", "A=1\n")]);
    for args in [&[][..], &["--"][..], &["-e", ".env"][..]] {
        let out = d.dotenv(args).run();
        out.assert_error("Usage: dotenv");
    }
}

#[test]
fn unknown_options_are_rejected() {
    let d = Dir::new(&[]);
    d.dotenv(&["--bogus", "--", "x"])
        .run()
        .assert_error("unknown option `--bogus`");
    d.dotenv(&["-x"]).run().assert_error("unknown option `-x`");
    d.dotenv(&["--e", "f"])
        .run()
        .assert_error("unknown option `--e`");
}

#[test]
fn options_require_values() {
    let d = Dir::new(&[]);
    for opt in ["-e", "-v", "-p"] {
        d.dotenv(&[opt])
            .run()
            .assert_error(&format!("option `{opt}` requires a value"));
    }
}

#[test]
fn invalid_cli_variables_are_rejected() {
    let d = Dir::new(&[]);
    for bad in ["NOEQUALS", "=value", "A B=x", "A$=x", "A/B=x", ""] {
        d.dotenv(&["-v", bad, "-p", "A"])
            .run()
            .assert_error("invalid variable");
    }
}

#[test]
fn cli_variable_values_are_taken_verbatim() {
    let d = Dir::new(&[]);
    assert_eq!(d.print(&["-v", "A=x=y=z"], "A"), "x=y=z");
    assert_eq!(d.print(&["-v", "A="], "A"), "");
    assert_eq!(
        d.print(&["-v", "A= spaced # not a comment "], "A"),
        " spaced # not a comment "
    );
    assert_eq!(d.print(&["-v", "A_1=ok"], "A_1"), "ok");
}

#[test]
fn inline_option_values() {
    let d = Dir::new(&[("a.env", "A=from-a\n"), (".env.dev", "B=dev\n")]);
    assert_eq!(d.print(&["-e=a.env"], "A"), "from-a");
    assert_eq!(d.print(&["-v=A=x"], "A"), "x");
    assert_eq!(d.print(&["-c=dev"], "B"), "dev");
    let out = d.dotenv(&["-p=A", "-e", "a.env"]).run();
    assert_eq!(out.stdout, "from-a\n");
}

#[test]
fn repeated_options() {
    let d = Dir::new(&[]);
    // The last -v for a name wins.
    assert_eq!(d.print(&["-v", "A=1", "-v", "A=2"], "A"), "2");
    // The last -p wins.
    let out = d
        .dotenv(&["-v", "A=a", "-v", "B=b", "-p", "A", "-p", "B"])
        .run();
    assert_eq!(out.stdout, "b\n");
}

#[test]
fn print_never_runs_the_command() {
    let d = Dir::new(&[]);
    let out = d.dotenv(&["-v", "A=1", "-p", "A", "--", MISSING_CMD]).run();
    out.assert_code(0);
    assert_eq!(out.stdout, "1\n");
}

#[test]
fn print_unset_variable_prints_empty_line() {
    let d = Dir::new(&[]);
    let out = d.dotenv(&["-p", "DOTENV_TEST_UNSET"]).run();
    out.assert_code(0);
    assert_eq!(out.stdout, "\n");
}

#[test]
fn cascade_takes_an_optional_environment_name() {
    let d = Dir::new(&[]);
    let debug = |args: &[&str]| {
        let mut a = vec!["--debug"];
        a.extend_from_slice(args);
        let out = d.dotenv(&a).run();
        out.assert_code(0);
        out.stdout
    };
    assert_eq!(debug(&["-c"]), ".env.local\n.env\n");
    assert_eq!(debug(&["-c", "--"]), ".env.local\n.env\n");
    assert_eq!(debug(&["-c", "-v", "A=1"]), ".env.local\n.env\nA=1\n");
    assert_eq!(debug(&["-c="]), ".env.local\n.env\n");
    assert_eq!(
        debug(&["-c", "staging"]),
        ".env.staging.local\n.env.local\n.env.staging\n.env\n"
    );
    // A word after -c is the environment name, not the command.
    assert_eq!(
        debug(&["-c", "make", "run"]),
        ".env.make.local\n.env.local\n.env.make\n.env\n"
    );
}

#[test]
fn cascade_conflicts_with_override() {
    let d = Dir::new(&[]);
    for args in [
        ["-c", "-o"],
        ["-o", "-c"],
        ["--override", "-c"],
        ["-c=dev", "-o"],
    ] {
        d.dotenv(&args)
            .run()
            .assert_error("conflicts with overrides");
    }
    // An explicitly disabled override is fine.
    d.dotenv(&["-o=false", "-c", "-p", "A"])
        .run()
        .assert_code(0);
}

#[test]
fn boolean_option_values() {
    let d = Dir::new(&[(".env", "A=1\nB=$A\n")]);
    assert_eq!(d.print(&["--expand"], "B"), "1");
    assert_eq!(d.print(&["--expand=true"], "B"), "1");
    assert_eq!(d.print(&["--expand=false"], "B"), "$A");
    assert_eq!(d.print(&["--no-expand"], "B"), "$A");
    // The last occurrence wins.
    assert_eq!(d.print(&["--no-expand", "--expand"], "B"), "1");
    assert_eq!(d.print_env(&["-o=0"], "A", &[("A", "env")]), "env");
    assert_eq!(d.print_env(&["-o=yes"], "A", &[("A", "env")]), "1");
    d.dotenv(&["--expand=maybe"])
        .run()
        .assert_error("invalid boolean value `maybe`");
    d.dotenv(&["--quiet=maybe"])
        .run()
        .assert_error("invalid boolean value `maybe`");
}

#[test]
fn quiet_is_the_default() {
    let d = Dir::new(&[(".env", "A=1\n")]);
    for args in [
        &[][..],
        &["-q"][..],
        &["--quiet"][..],
        &["--quiet=true"][..],
    ] {
        let mut a = args.to_vec();
        a.extend(["-p", "A"]);
        let out = d.dotenv(&a).run();
        out.assert_code(0);
        assert_eq!(out.stderr, "", "{args:?}");
    }
}

#[test]
fn not_quiet_reports_each_loaded_file_on_stderr() {
    let d = Dir::new(&[(".env", "A=1\nB=2\nA=3\n"), ("b.env", "# empty\n")]);
    for flag in ["--quiet=false", "-q=false", "--no-quiet", "-q=0"] {
        let out = d
            .dotenv(&[
                flag,
                "-e",
                ".env",
                "-e",
                "missing.env",
                "-e",
                "b.env",
                "-p",
                "A",
            ])
            .run();
        out.assert_code(0);
        assert_eq!(out.stdout, "3\n");
        assert_eq!(
            out.stderr,
            "[dotenv] injecting env (2) from .env\n[dotenv] injecting env (0) from b.env\n",
            "{flag}"
        );
    }
}

#[test]
fn debug_lists_files_and_cli_variables_without_reading_or_running() {
    let d = Dir::new(&[]);
    // An unreadable path would be an error if it were read.
    std::fs::create_dir(d.path.join("dir.env")).unwrap();
    let out = d
        .dotenv(&[
            "--debug",
            "-e",
            "dir.env",
            "-e",
            "x",
            "-c",
            "dev",
            "-v",
            "K=V",
            "-v",
            "E=",
            "--",
            MISSING_CMD,
        ])
        .run();
    out.assert_code(0);
    assert_eq!(
        out.stdout,
        "dir.env.dev.local\ndir.env.local\ndir.env.dev\ndir.env\nx.dev.local\nx.local\nx.dev\nx\nK=V\nE=\n"
    );
    let out = d.dotenv(&["--debug"]).run();
    assert_eq!(out.stdout, ".env\n");
}

#[test]
fn option_parsing_stops_at_double_dash() {
    let d = Dir::new(&[]);
    let out = d.dotenv(&["--", "--help"]).run();
    out.assert_code(127);
    assert!(out.stderr.contains("--help"), "{out:?}");
}

#[test]
fn option_parsing_stops_at_the_command() {
    let d = Dir::new(&[]);
    // `--bogus` belongs to the command, so this fails to find the command
    // (127) rather than rejecting the option (1).
    d.dotenv(&[MISSING_CMD, "--bogus"]).run().assert_code(127);
    // A lone `-` is an argument, not an option.
    d.dotenv(&["-"]).run().assert_code(127);
}

#[cfg(unix)]
#[test]
fn non_utf8_option_is_rejected() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    let d = Dir::new(&[]);
    let arg = OsStr::from_bytes(b"--\xff");
    d.dotenv(&[arg]).run().assert_error("unknown option");
    let out = d
        .dotenv(&[OsStr::new("-v"), OsStr::from_bytes(b"A=\xff")])
        .run();
    out.assert_error("not valid UTF-8");
}

#[test]
fn flags_do_not_take_values() {
    let d = Dir::new(&[(".env", "A=1\nB=$A\n")]);
    for flag in [
        "--no-expand=false",
        "--no-quiet=0",
        "--debug=1",
        "--help=x",
        "-V=1",
    ] {
        d.dotenv(&[flag, "-p", "B"])
            .run()
            .assert_error("does not take a value");
    }
}

#[test]
fn combined_short_options() {
    let d = Dir::new(&[("a.env", "A=file\nB=b\n"), (".env.dev", "C=dev\n")]);
    assert_eq!(d.print_env(&["-oe", "a.env"], "A", &[("A", "env")]), "file");
    assert_eq!(d.print_env(&["-oea.env"], "A", &[("A", "env")]), "file");
    assert_eq!(d.print(&["-ea.env", "-vX=1"], "X"), "1");
    assert_eq!(d.print(&["-cdev"], "C"), "dev");
    assert_eq!(d.print(&["-qc", "dev"], "C"), "dev");
    let out = d.dotenv(&["-ea.env", "-pB"]).run();
    assert_eq!(out.stdout, "b\n");
    let out = d.dotenv(&["-q=false", "-ea.env", "-pB"]).run();
    assert!(
        out.stderr.contains("injecting env (2) from a.env"),
        "{out:?}"
    );
    d.dotenv(&["-oz"]).run().assert_error("unknown option `-z`");
}

#[test]
fn cli_variable_names_follow_env_file_rules() {
    let d = Dir::new(&[]);
    assert_eq!(d.print(&["-v", "my.key=1"], "my.key"), "1");
    assert_eq!(d.print(&["-v", "my-key=2"], "my-key"), "2");
}

#[test]
fn errors_are_short() {
    let d = Dir::new(&[]);
    let out = d.dotenv(&["--bogus"]).run();
    out.assert_error("dotenv: unknown option `--bogus`");
    assert_eq!(
        out.stderr,
        "dotenv: unknown option `--bogus`\n\
         Usage: dotenv [options] [--] <command> [args...]\n\
         Try 'dotenv --help' for more information.\n"
    );
    let out = d.dotenv::<&str>(&[]).run();
    out.assert_error("dotenv: no command given\nUsage: dotenv");
    assert_eq!(out.stderr.lines().count(), 3, "{out:?}");
}

#[test]
fn not_quiet_counts_only_applied_variables() {
    let d = Dir::new(&[("a.env", "A=1\nB=2\nC=3\n"), ("b.env", "A=x\nD=4\n")]);
    let out = d
        .dotenv(&[
            "--quiet=false",
            "-e",
            "a.env",
            "-e",
            "b.env",
            "-v",
            "C=cli",
            "-p",
            "A",
        ])
        .env("B", "inherited")
        .run();
    out.assert_code(0);
    // a.env: A applied; B loses to the environment; C loses to -v.
    // b.env: A loses to a.env; D applied.
    assert_eq!(
        out.stderr,
        "[dotenv] injecting env (1) from a.env\n[dotenv] injecting env (1) from b.env\n"
    );
}

#[test]
fn keep_requires_ignore_env() {
    let d = Dir::new(&[]);
    for args in [&["-k", "PATH"][..], &["--keep=PATH", "-o"][..]] {
        d.dotenv(args)
            .run()
            .assert_error("`-k` only applies with `-i`");
    }
}

#[test]
fn invalid_keep_patterns_are_rejected() {
    let d = Dir::new(&[]);
    for pattern in ["", "*", "A*B", "*A", "A=B"] {
        d.dotenv(&["-i", "-k", pattern, "--", MISSING_CMD])
            .run()
            .assert_error(&format!("invalid pattern `-k {pattern}`"));
    }
}

#[test]
fn debug_lists_the_names_of_kept_variables() {
    let d = Dir::new(&[]);
    let out = d
        .dotenv(&["--debug", "-i", "-k", "APP_*", "-k", "ONE", "-v", "K=V"])
        .envs(&[
            ("APP_A", "secret"),
            ("APP_B", "secret"),
            ("ONE", "secret"),
            ("ONE_MORE", "x"),
            ("OTHER", "x"),
        ])
        .run();
    out.assert_code(0);
    let mut lines: Vec<&str> = out.stdout.lines().collect();
    assert_eq!(lines.drain(..2).collect::<Vec<_>>(), [".env", "K=V"]);
    lines.sort_unstable();
    assert_eq!(
        lines,
        ["APP_A (inherited)", "APP_B (inherited)", "ONE (inherited)"]
    );
    // Without -i nothing is filtered, so nothing is listed.
    let out = d.dotenv(&["--debug"]).env("APP_A", "x").run();
    assert_eq!(out.stdout, ".env\n");
}
