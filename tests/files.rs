//! Locating and reading `.env` files.

mod common;
use common::{path_str, Dir};

#[test]
fn missing_files_are_skipped() {
    let d = Dir::new(&[("b.env", "B=b\n")]);
    assert_eq!(d.print(&[], "B"), "");
    assert_eq!(d.print(&["-e", "missing.env", "-e", "b.env"], "B"), "b");
    assert_eq!(
        d.print(&["-e", "no/such/dir/x.env", "-e", "b.env"], "B"),
        "b"
    );
}

#[test]
fn paths_are_relative_to_the_working_directory_or_absolute() {
    let d = Dir::new(&[
        ("sub dir/my file.env", "A=spaces\n"),
        ("nested/deep/x.env", "B=deep\n"),
    ]);
    assert_eq!(d.print(&["-e", "sub dir/my file.env"], "A"), "spaces");
    assert_eq!(d.print(&["-e", "./nested/deep/x.env"], "B"), "deep");
    let abs = d.path.join("nested").join("deep").join("x.env");
    let other = Dir::new(&[]);
    assert_eq!(other.print(&["-e", path_str(&abs)], "B"), "deep");
}

#[test]
fn empty_and_comment_only_files() {
    let d = Dir::new(&[("empty.env", ""), ("comments.env", "# a\n\n# b\n")]);
    assert_eq!(
        d.print(&["-e", "empty.env", "-e", "comments.env", "-v", "A=1"], "A"),
        "1"
    );
}

#[test]
fn a_directory_is_an_error() {
    let d = Dir::new(&[]);
    std::fs::create_dir(d.path.join("dir.env")).unwrap();
    d.dotenv(&["-e", "dir.env", "-p", "A"])
        .run()
        .assert_error("dotenv: dir.env: ");
}

#[test]
fn invalid_utf8_is_an_error() {
    let d = Dir::new(&[]);
    d.write("bad.env", b"A=\xff\xfe\n");
    d.dotenv(&["-e", "bad.env", "-p", "A"])
        .run()
        .assert_error("bad.env: file is not valid UTF-8");
}

#[cfg(unix)]
#[test]
fn an_unreadable_file_is_an_error() {
    use std::os::unix::fs::PermissionsExt;
    let d = Dir::new(&[("secret.env", "A=1\n")]);
    let p = d.path.join("secret.env");
    std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o000)).unwrap();
    if std::fs::read(&p).is_ok() {
        return; // running as root: permissions are not enforced
    }
    d.dotenv(&["-e", "secret.env", "-p", "A"])
        .run()
        .assert_error("dotenv: secret.env: ");
}

#[test]
fn errors_stop_before_running_the_command() {
    let d = Dir::new(&[]);
    d.write("bad.env", b"\xff");
    // Exit 1 (bad file), not 127 (command not found): the command is never tried.
    d.dotenv(&["-e", "bad.env", "--", "dotenv-test-no-such-command"])
        .run()
        .assert_error("not valid UTF-8");
}

#[test]
fn nul_byte_in_a_value_is_an_error() {
    let d = Dir::new(&[]);
    d.write("nul.env", b"OK=1\nBAD=a\x00b\n");
    let out = d
        .dotenv(&["-e", "nul.env", "--", "dotenv-test-no-such-command"])
        .run();
    out.assert_error("dotenv: nul.env: BAD: value contains a NUL byte");
}
