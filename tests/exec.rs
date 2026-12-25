//! Running the command: environment, arguments, I/O, exit status, signals.

mod common;
use common::Dir;

#[test]
fn missing_command_exits_127() {
    let d = Dir::new(&[]);
    let out = d.dotenv(&["--", "dotenv-test-no-such-command"]).run();
    out.assert_code(127);
    assert!(
        out.stderr
            .starts_with("dotenv: dotenv-test-no-such-command: "),
        "{out:?}"
    );
    d.dotenv(&["--", "./no/such/path"]).run().assert_code(127);
}

#[cfg(unix)]
mod unix {
    use super::common::{json_document, path_str, spawn, Dir, JSON_PAYLOAD};
    use std::ffi::OsStr;
    use std::io::{BufRead, BufReader};
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::process::ExitStatusExt;
    use std::process::{Command, Stdio};

    fn sh(d: &Dir, args: &[&str], script: &str) -> super::common::Out {
        let mut a = args.to_vec();
        a.extend(["--", "sh", "-c", script]);
        d.dotenv(&a).run()
    }

    #[test]
    fn command_sees_file_and_cli_variables() {
        let d = Dir::new(&[(".env", "FOO=\"hello world\"\nBAR=$FOO!\nEMPTY=\n")]);
        let out = sh(
            &d,
            &["-v", "CLI=yes"],
            "printf '%s|%s|%s|%s' \"$FOO\" \"$BAR\" \"$CLI\" \"${EMPTY+set}\"",
        );
        out.assert_code(0);
        assert_eq!(out.stdout, "hello world|hello world!|yes|set");
    }

    #[test]
    fn command_inherits_the_rest_of_the_environment() {
        let d = Dir::new(&[(".env", "FOO=file\n")]);
        let out = d
            .dotenv(&["--", "sh", "-c", "printf '%s|%s' \"$INHERITED\" \"$FOO\""])
            .env("INHERITED", "kept")
            .env("FOO", "env")
            .run();
        assert_eq!(out.stdout, "kept|env");
    }

    #[test]
    fn command_sees_the_same_values_as_print() {
        let d = Dir::new(&[(".env", "A=a$B\nB=b$C\nC=c$A\n")]);
        let out = sh(&d, &[], "printf '%s|%s|%s' \"$A\" \"$B\" \"$C\"");
        let printed: Vec<String> = ["A", "B", "C"].iter().map(|n| d.print(&[], n)).collect();
        assert_eq!(out.stdout, printed.join("|"));
    }

    #[test]
    fn failed_check_does_not_run_the_command() {
        let d = Dir::new(&[(".env", "A=${MISSING_VAR:?required}\n")]);
        let marker = d.path.join("ran");
        let out = sh(
            &d,
            &[],
            &format!("touch '{}'", super::common::path_str(&marker)),
        );
        out.assert_error("MISSING_VAR: required");
        assert!(!marker.exists());
    }

    #[test]
    fn multiline_values_reach_the_command_intact() {
        let d = Dir::new(&[(".env", "KEY=\"line1\nline2\"\n")]);
        assert_eq!(sh(&d, &[], "printf '%s' \"$KEY\"").stdout, "line1\nline2");
    }

    #[test]
    fn arguments_are_passed_verbatim() {
        let d = Dir::new(&[]);
        let args = [
            "with space",
            "",
            "'quoted'",
            "\"dq\"",
            "--",
            "-e",
            "$HOME",
            "*",
            "ünï",
        ];
        let mut a = vec![
            "--",
            "sh",
            "-c",
            "for a in \"$@\"; do printf '[%s]' \"$a\"; done",
            "sh",
        ];
        a.extend(args);
        let out = d.dotenv(&a).run();
        assert_eq!(
            out.stdout,
            "[with space][]['quoted'][\"dq\"][--][-e][$HOME][*][ünï]"
        );
    }

    #[test]
    fn non_utf8_arguments_are_passed_verbatim() {
        let d = Dir::new(&[]);
        let raw = OsStr::from_bytes(b"\xff\xfe");
        let args: Vec<&OsStr> = ["--", "sh", "-c", "printf '%s' \"$1\"", "sh"]
            .iter()
            .map(OsStr::new)
            .chain([raw])
            .collect();
        let mut run = d.dotenv(&args);
        let out = spawn(run.cmd.stdout(Stdio::piped()))
            .wait_with_output()
            .unwrap();
        assert_eq!(out.stdout, b"\xff\xfe");
    }

    #[test]
    fn options_after_the_command_belong_to_the_command() {
        let d = Dir::new(&[(".env", "FOO=1\n")]);
        let out = d
            .dotenv(&["sh", "-c", "printf '%s %s' \"$FOO\" \"$1\"", "sh", "-p"])
            .run();
        assert_eq!(out.stdout, "1 -p");
    }

    #[test]
    fn exit_status_is_the_commands() {
        let d = Dir::new(&[]);
        for code in [0, 1, 7, 126, 127, 255] {
            sh(&d, &[], &format!("exit {code}")).assert_code(code);
        }
    }

    #[test]
    fn stdin_stdout_and_stderr_are_the_commands() {
        let d = Dir::new(&[]);
        let out = d
            .dotenv(&["--", "sh", "-c", "cat; echo err >&2"])
            .stdin("from stdin\n")
            .run();
        assert_eq!(out.stdout, "from stdin\n");
        assert_eq!(out.stderr, "err\n");
    }

    #[test]
    fn the_command_replaces_the_dotenv_process() {
        let d = Dir::new(&[]);
        let mut run = d.dotenv(&["--", "sh", "-c", "echo $$"]);
        let child = spawn(run.cmd.stdout(Stdio::piped()));
        let pid = child.id();
        let out = child.wait_with_output().unwrap();
        assert_eq!(
            String::from_utf8(out.stdout).unwrap().trim(),
            pid.to_string()
        );
    }

    #[test]
    fn death_by_signal_is_reported_as_such() {
        let d = Dir::new(&[]);
        let out = sh(&d, &[], "kill -TERM $$");
        assert_eq!(out.status.signal(), Some(15), "{out:?}");
    }

    #[test]
    fn signals_sent_to_dotenv_reach_the_command() {
        let d = Dir::new(&[]);
        let script = "trap 'echo got-term; exit 42' TERM; echo ready; while :; do sleep 0.05; done";
        let mut run = d.dotenv(&["--", "sh", "-c", script]);
        let mut child = spawn(run.cmd.stdout(Stdio::piped()));
        let mut stdout = BufReader::new(child.stdout.take().unwrap());
        let mut line = String::new();
        stdout.read_line(&mut line).unwrap();
        assert_eq!(line, "ready\n");
        // The shell's built-in kill: minimal images may not ship /bin/kill.
        let killed = spawn(Command::new("sh").args(["-c", &format!("kill -TERM {}", child.id())]))
            .wait()
            .unwrap();
        assert!(killed.success());
        line.clear();
        stdout.read_line(&mut line).unwrap();
        assert_eq!(line, "got-term\n");
        assert_eq!(child.wait().unwrap().code(), Some(42));
    }

    fn script(d: &Dir, name: &str, body: &str, mode: u32) -> std::path::PathBuf {
        raw_script(d, name, &format!("#!/bin/sh\n{body}\n"), mode)
    }

    fn raw_script(d: &Dir, name: &str, content: &str, mode: u32) -> std::path::PathBuf {
        let p = d.write(name, content);
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(mode)).unwrap();
        p
    }

    #[test]
    fn scripts_without_shebang_run_with_bin_sh() {
        let d = Dir::new(&[(".env", "WHO=plain\n")]);
        raw_script(
            &d,
            "plain.sh",
            "echo \"$WHO script: $1 $2\"\nexit 5\n",
            0o755,
        );
        let out = d.dotenv(&["--", "./plain.sh", "a b", "c"]).run();
        out.assert_code(5);
        assert_eq!(out.stdout, "plain script: a b c\n");

        // Found through PATH, including a PATH set in the .env file.
        raw_script(
            &d,
            "bin/dotenv-test-plain",
            "echo \"from path $WHO\"\n",
            0o755,
        );
        let bin = d.path.join("bin");
        d.write(
            ".env",
            format!("WHO=plain\nPATH={}:$PATH\n", path_str(&bin)),
        );
        let out = d.dotenv(&["-o", "--", "dotenv-test-plain"]).run();
        out.assert_code(0);
        assert_eq!(out.stdout, "from path plain\n");
    }

    #[test]
    fn command_gets_default_sigpipe_handling() {
        // `yes` must be killed by SIGPIPE when its reader goes away (an
        // ignored SIGPIPE would make it fail with EPIPE instead, or loop).
        let d = Dir::new(&[]);
        let mut run = d.dotenv(&["--", "yes"]);
        let mut child = spawn(run.cmd.stdout(Stdio::piped()));
        let mut line = String::new();
        BufReader::new(child.stdout.take().unwrap())
            .read_line(&mut line)
            .unwrap();
        assert_eq!(line, "y\n");
        // The reader is dropped here.
        let status = child.wait().unwrap();
        assert_eq!(status.signal(), Some(13), "{status:?}");
    }

    #[test]
    fn path_search_skips_entries_that_cannot_run() {
        let d = Dir::new(&[]);
        script(&d, "noexec/dotenv-test-tool", "echo wrong", 0o644);
        std::fs::create_dir_all(d.path.join("dir/dotenv-test-tool")).unwrap();
        d.write("notadir", "file");
        script(&d, "good/dotenv-test-tool", "echo right", 0o755);
        let path = ["noexec", "dir", "notadir", "missing", "good"]
            .map(|p| path_str(&d.path.join(p)).to_owned())
            .join(":");
        let out = d
            .dotenv(&["--", "dotenv-test-tool"])
            .env("PATH", &path)
            .run();
        out.assert_code(0);
        assert_eq!(out.stdout, "right\n");
    }

    #[test]
    fn only_non_executable_matches_exit_126() {
        let d = Dir::new(&[]);
        script(&d, "noexec/dotenv-test-tool", "echo wrong", 0o644);
        let path = path_str(&d.path.join("noexec")).to_owned();
        let out = d
            .dotenv(&["--", "dotenv-test-tool"])
            .env("PATH", &path)
            .run();
        out.assert_code(126);
        assert!(out.stderr.contains("ermission denied"), "{out:?}");
        let out = d
            .dotenv(&["--", "dotenv-test-nowhere"])
            .env("PATH", &path)
            .run();
        out.assert_code(127);
    }

    #[test]
    fn multiline_json_reaches_the_command_intact() {
        let d = Dir::new(&[(".env", &format!("JSON='{JSON_PAYLOAD}'\n"))]);
        let out = sh(&d, &[], r#"printf %s "$JSON""#);
        out.assert_code(0);
        assert_eq!(out.stdout, JSON_PAYLOAD);
    }

    #[test]
    fn large_json_reaches_the_command_intact() {
        // About 100 KB, under Linux's 128 KiB limit for one variable.
        let json = json_document(1_300);
        assert!(
            json.len() > 90_000 && json.len() < 120_000,
            "{}",
            json.len()
        );
        let d = Dir::new(&[(".env", &format!("JSON='{json}'\n"))]);
        let out = sh(&d, &[], r#"printf %s "$JSON""#);
        out.assert_code(0);
        assert_eq!(out.stdout, json);
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn variable_too_large_for_the_kernel_is_named() {
        // Bigger than the per-variable limit even with 64 KiB pages (2 MiB).
        let json = json_document(30_000);
        assert!(json.len() > 2_200_000);
        let d = Dir::new(&[(".env", &format!("SMALL=1\nJSON='{json}'\n"))]);
        let out = d.dotenv(&["--", "true"]).run();
        out.assert_code(126);
        assert!(
            out.stderr.starts_with(&format!(
                "dotenv: true: can't run it: variable JSON is {} bytes, more than the ",
                json.len()
            )) && out.stderr.ends_with(" bytes Linux allows per variable\n"),
            "{}",
            out.stderr
        );
    }

    #[test]
    fn empty_command_name_is_not_found() {
        let d = Dir::new(&[]);
        let out = d.dotenv(&["--", ""]).run();
        out.assert_code(127);
        assert_eq!(out.stderr, "dotenv: : command not found\n");
    }

    #[test]
    fn binary_for_another_architecture_is_not_run_with_sh() {
        let d = Dir::new(&[]);
        // An ELF header the kernel can't run: `exec` fails with ENOEXEC,
        // which must be reported rather than handed to /bin/sh.
        let mut elf = b"\x7fELF\x02\x01\x01".to_vec();
        elf.resize(256, 0xff);
        let p = d.write("foreign-binary", &elf);
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        let out = d.dotenv(&["--", "./foreign-binary"]).run();
        out.assert_code(126);
        assert!(
            out.stderr.starts_with("dotenv: ./foreign-binary: ")
                && out.stderr.contains("format error"),
            "{out:?}"
        );
    }

    #[test]
    fn non_executable_script_without_shebang_still_exits_126() {
        let d = Dir::new(&[]);
        raw_script(&d, "plain.sh", "echo nope\n", 0o644);
        d.dotenv(&["--", "./plain.sh"]).run().assert_code(126);
    }

    #[test]
    fn works_with_an_empty_environment() {
        // Minimal container images may start with almost nothing set,
        // not even PATH: commands are then looked up in the default path.
        let d = Dir::new(&[(".env", "FOO=bar\n")]);
        let mut run = d.dotenv(&["--", "sh", "-c", "printf '%s' \"$FOO\""]);
        run.cmd.env_clear();
        let out = run.run();
        out.assert_code(0);
        assert_eq!(out.stdout, "bar");
        let mut run = d.dotenv(&["-p", "FOO"]);
        run.cmd.env_clear();
        assert_eq!(run.run().stdout, "bar\n");
    }

    #[test]
    fn command_is_looked_up_in_the_path_from_env_files() {
        let d = Dir::new(&[]);
        script(&d, "bin/dotenv-test-hello", "echo hello from bin", 0o755);
        let bin = d.path.join("bin");
        d.write(".env", format!("PATH={}:$PATH\n", path_str(&bin)));
        let out = d.dotenv(&["-o", "--", "dotenv-test-hello"]).run();
        out.assert_code(0);
        assert_eq!(out.stdout, "hello from bin\n");
        // The rest of the inherited PATH is still there.
        let out = d.dotenv(&["-o", "--", "sh", "-c", "echo ok"]).run();
        assert_eq!(out.stdout, "ok\n");
    }

    #[test]
    fn relative_and_absolute_command_paths() {
        let d = Dir::new(&[(".env", "WHO=script\n")]);
        let p = script(&d, "run.sh", "echo \"$WHO $1\"", 0o755);
        assert_eq!(d.dotenv(&["./run.sh", "rel"]).run().stdout, "script rel\n");
        assert_eq!(
            d.dotenv(&[path_str(&p), "abs"]).run().stdout,
            "script abs\n"
        );
    }

    #[test]
    fn command_that_cannot_be_executed_exits_126() {
        let d = Dir::new(&[]);
        script(&d, "not-executable.sh", "echo nope", 0o644);
        let out = d.dotenv(&["--", "./not-executable.sh"]).run();
        out.assert_code(126);
        assert!(
            out.stderr.starts_with("dotenv: ./not-executable.sh: "),
            "{out:?}"
        );
        std::fs::create_dir(d.path.join("a-dir")).unwrap();
        d.dotenv(&["--", "./a-dir"]).run().assert_code(126);
    }

    #[test]
    fn ignore_env_hides_inherited_variables_from_the_command() {
        let d = Dir::new(&[(".env", "FOO=file\nREF=[$SECRET]\n")]);
        let script = "printf '%s|%s|%s|%s|%s' \
            \"${SECRET-unset}\" \"${APP_X-unset}\" \"$FOO\" \"$CLI\" \"$REF\"";
        let run = |args: &[&str]| {
            let mut a = args.to_vec();
            a.extend(["-v", "CLI=cli", "--", "sh", "-c", script]);
            let out = d.dotenv(&a).env("SECRET", "s3cr3t").env("APP_X", "x").run();
            out.assert_code(0);
            out.stdout
        };
        assert_eq!(run(&[]), "s3cr3t|x|file|cli|[s3cr3t]");
        assert_eq!(run(&["-i"]), "unset|unset|file|cli|[]");
        assert_eq!(run(&["-i", "-k", "APP_*"]), "unset|x|file|cli|[]");
    }

    #[test]
    fn ignore_env_looks_up_commands_in_the_kept_path() {
        let d = Dir::new(&[]);
        script(&d, "bin/dotenv-test-kept", "echo kept path", 0o755);
        let path = format!(
            "{}:{}",
            path_str(&d.path.join("bin")),
            std::env::var("PATH").unwrap_or_default()
        );
        // Without PATH the default search path still finds `sh`.
        let out = d
            .dotenv(&["-i", "--", "sh", "-c", "exit 3"])
            .env("PATH", &path)
            .run();
        out.assert_code(3);
        // A dropped PATH is not searched...
        d.dotenv(&["-i", "--", "dotenv-test-kept"])
            .env("PATH", &path)
            .run()
            .assert_code(127);
        // ...a kept one is.
        let out = d
            .dotenv(&["-i", "-k", "PATH", "--", "dotenv-test-kept"])
            .env("PATH", &path)
            .run();
        out.assert_code(0);
        assert_eq!(out.stdout, "kept path\n");
    }

    #[test]
    fn keep_is_case_sensitive_on_unix() {
        let d = Dir::new(&[]);
        let out = d
            .dotenv(&[
                "-i",
                "-k",
                "app_*",
                "--",
                "sh",
                "-c",
                "printf '%s' \"${APP_X-unset}\"",
            ])
            .env("APP_X", "x")
            .run();
        assert_eq!(out.stdout, "unset");
    }
}

#[cfg(windows)]
mod windows {
    use super::common::Dir;

    #[test]
    fn command_sees_variables() {
        let d = Dir::new(&[(".env", "FOO=from-file\n")]);
        let out = d
            .dotenv(&["-v", "BAR=from-cli", "--", "cmd", "/C", "echo %FOO% %BAR%"])
            .run();
        out.assert_code(0);
        assert_eq!(out.stdout.trim_end(), "from-file from-cli");
    }

    #[test]
    fn exit_status_is_the_commands() {
        let d = Dir::new(&[]);
        for code in [0, 1, 7, 255] {
            d.dotenv(&["--", "cmd", "/C", &format!("exit {code}")])
                .run()
                .assert_code(code);
        }
    }

    #[test]
    fn stdin_is_the_commands() {
        let d = Dir::new(&[]);
        let out = d
            .dotenv(&["--", "findstr", "x"])
            .stdin("x marks\nnothing\n")
            .run();
        assert_eq!(out.stdout.trim_end(), "x marks");
    }

    #[test]
    fn ignore_env_hides_inherited_variables_from_the_command() {
        let d = Dir::new(&[(".env", "FOO=file\n")]);
        let check = "if defined SECRET (echo secret) else (echo no-secret) \
            & if defined APP_X (echo app) else (echo no-app) & echo %FOO%";
        let run = |args: &[&str]| {
            let mut a = args.to_vec();
            a.extend(["--", "cmd", "/C", check]);
            let out = d.dotenv(&a).env("SECRET", "s").env("APP_X", "x").run();
            out.assert_code(0);
            out.stdout.split_whitespace().collect::<Vec<_>>().join(" ")
        };
        assert_eq!(run(&[]), "secret app file");
        assert_eq!(run(&["-i", "-k", "SystemRoot"]), "no-secret no-app file");
        // Names are case-insensitive on Windows.
        assert_eq!(
            run(&["-i", "-k", "SystemRoot", "-k", "app_*"]),
            "no-secret app file"
        );
    }
}
