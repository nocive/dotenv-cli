//! Which value wins when a variable is defined in several places.
//!
//! From highest to lowest: `-v`, the inherited environment, then the first
//! file that defines it. With `-o`, the last file wins and files win over
//! the inherited environment (but still not over `-v`).

mod common;
use common::Dir;

#[test]
fn loads_dot_env_by_default() {
    let d = Dir::new(&[(".env", "A=default\n")]);
    assert_eq!(d.print(&[], "A"), "default");
}

#[test]
fn explicit_files_replace_the_default() {
    let d = Dir::new(&[
        (".env", "A=default\nB=default\n"),
        ("other.env", "A=other\n"),
    ]);
    assert_eq!(d.print(&["-e", "other.env"], "A"), "other");
    assert_eq!(d.print(&["-e", "other.env"], "B"), "");
}

#[test]
fn inherited_environment_wins_over_files() {
    let d = Dir::new(&[(".env", "A=file\nB=file\n")]);
    assert_eq!(d.print_env(&[], "A", &[("A", "env")]), "env");
    assert_eq!(d.print_env(&[], "B", &[("A", "env")]), "file");
    // An empty inherited value still counts as set.
    assert_eq!(d.print_env(&[], "A", &[("A", "")]), "");
}

#[test]
fn override_makes_files_win_over_the_environment() {
    let d = Dir::new(&[(".env", "A=file\n")]);
    for flag in ["-o", "--override"] {
        assert_eq!(d.print_env(&[flag], "A", &[("A", "env")]), "file");
    }
    // Variables not in any file are left alone.
    assert_eq!(d.print_env(&["-o"], "OTHER", &[("OTHER", "env")]), "env");
}

#[test]
fn first_file_wins() {
    let d = Dir::new(&[
        ("a.env", "A=a\nONLY_A=a\n"),
        ("b.env", "A=b\nONLY_B=b\n"),
        ("c.env", "A=c\n"),
    ]);
    let args = ["-e", "a.env", "-e", "b.env", "-e", "c.env"];
    assert_eq!(d.print(&args, "A"), "a");
    assert_eq!(d.print(&args, "ONLY_A"), "a");
    assert_eq!(d.print(&args, "ONLY_B"), "b");
    assert_eq!(d.print(&["-e", "c.env", "-e", "a.env"], "A"), "c");
}

#[test]
fn with_override_the_last_file_wins() {
    let d = Dir::new(&[
        ("a.env", "A=a\nONLY_A=a\n"),
        ("b.env", "A=b\n"),
        ("c.env", "A=c\n"),
    ]);
    let args = ["-o", "-e", "a.env", "-e", "b.env", "-e", "c.env"];
    assert_eq!(d.print(&args, "A"), "c");
    assert_eq!(d.print(&args, "ONLY_A"), "a");
    assert_eq!(d.print_env(&args, "A", &[("A", "env")]), "c");
}

#[test]
fn within_a_file_the_last_definition_wins() {
    let d = Dir::new(&[(".env", "A=1\nA=2\nA=3\n"), ("b.env", "A=b\n")]);
    assert_eq!(d.print(&[], "A"), "3");
    assert_eq!(d.print(&["-e", ".env", "-e", "b.env"], "A"), "3");
    assert_eq!(d.print(&["-o", "-e", "b.env", "-e", ".env"], "A"), "3");
}

#[test]
fn loading_the_same_file_twice_is_harmless() {
    let d = Dir::new(&[(".env", "A=1\n")]);
    assert_eq!(d.print(&["-e", ".env", "-e", ".env"], "A"), "1");
    assert_eq!(d.print(&["-o", "-e", ".env", "-e", ".env"], "A"), "1");
}

#[test]
fn cli_variables_win_over_everything() {
    let d = Dir::new(&[(".env", "A=file\n")]);
    assert_eq!(d.print(&["-v", "A=cli"], "A"), "cli");
    assert_eq!(d.print_env(&["-v", "A=cli"], "A", &[("A", "env")]), "cli");
    assert_eq!(
        d.print_env(&["-o", "-v", "A=cli"], "A", &[("A", "env")]),
        "cli"
    );
    assert_eq!(d.print(&["-v", "NEW=cli"], "NEW"), "cli");
}

#[test]
fn cascade_without_environment() {
    let d = Dir::new(&[(".env", "A=base\nB=base\n"), (".env.local", "A=local\n")]);
    assert_eq!(d.print(&["-c"], "A"), "local");
    assert_eq!(d.print(&["-c"], "B"), "base");
    // Without -c, .env.local is not loaded.
    assert_eq!(d.print(&[], "A"), "base");
}

#[test]
fn cascade_with_environment() {
    let d = Dir::new(&[
        (".env", "A=base\nB=base\nC=base\nD=base\n"),
        (".env.local", "A=local\nB=local\nC=local\n"),
        (".env.test", "A=test\nB=test\n"),
        (".env.test.local", "A=test.local\n"),
        (".env.other", "D=other\n"),
    ]);
    let args = ["-c", "test"];
    assert_eq!(d.print(&args, "A"), "test.local");
    assert_eq!(d.print(&args, "B"), "local");
    assert_eq!(d.print(&args, "C"), "local");
    assert_eq!(d.print(&args, "D"), "base");
    assert_eq!(d.print_env(&args, "A", &[("A", "env")]), "env");
    assert_eq!(d.print(&["-c", "test", "-v", "A=cli"], "A"), "cli");
}

#[test]
fn cascade_skips_missing_files() {
    let d = Dir::new(&[(".env.prod", "A=prod\n")]);
    assert_eq!(d.print(&["-c", "prod"], "A"), "prod");
}

#[test]
fn cascade_applies_to_each_explicit_file() {
    let d = Dir::new(&[
        ("config/app.env", "A=app\nB=app\nC=app\n"),
        ("config/app.env.local", "A=app.local\n"),
        ("config/app.env.dev", "B=app.dev\n"),
        ("db.env", "C=db\nD=db\n"),
        ("db.env.local", "D=db.local\n"),
    ]);
    let args = ["-e", "config/app.env", "-e", "db.env", "-c"];
    assert_eq!(d.print(&args, "A"), "app.local");
    assert_eq!(d.print(&args, "C"), "app");
    assert_eq!(d.print(&args, "D"), "db.local");
    assert_eq!(
        d.print(&["-e", "config/app.env", "-c", "dev"], "B"),
        "app.dev"
    );
}
