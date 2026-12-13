//! Helpers shared by the integration tests: a temporary working directory
//! with `.env` files, and a builder to run the `dotenv` binary in it.
//!
//! The binary under test is the one Cargo builds, unless `DOTENV_TEST_BIN`
//! names another one: CI uses that to run the suite against the release
//! binaries inside containers (see `scripts/container-test.sh`).
#![allow(dead_code)]

use std::ffi::OsStr;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{PoisonError, RwLock};

/// Writing files and starting processes must not overlap. Tests run in
/// parallel threads of one process: a child started while another thread
/// has a file open for writing inherits that descriptor until it execs, and
/// if the file is a script a test is about to run, running it fails with
/// "Text file busy" (ETXTBSY). Writes hold this lock exclusively; starting
/// a process shares it, and `spawn` returns once the child has exec'd, by
/// which point it no longer holds any inherited descriptor.
static FILES: RwLock<()> = RwLock::new(());

/// Starts `cmd`. Every process a test starts must go through this.
pub fn spawn(cmd: &mut Command) -> Child {
    let _guard = FILES.read().unwrap_or_else(PoisonError::into_inner);
    cmd.spawn().expect("spawn")
}

/// Variables kept from the test runner's environment; everything else is
/// cleared so results don't depend on the shell the tests run in.
const KEEP: &[&str] = &[
    "PATH",
    "SystemRoot",
    "SYSTEMROOT",
    "ComSpec",
    "PATHEXT",
    "TEMP",
    "TMP",
];

pub struct Dir {
    pub path: PathBuf,
}

impl Dir {
    pub fn new(files: &[(&str, &str)]) -> Dir {
        static N: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "dotenv-test-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        let dir = Dir { path };
        for (name, content) in files {
            dir.write(name, content);
        }
        dir
    }

    pub fn write(&self, name: &str, content: impl AsRef<[u8]>) -> PathBuf {
        let p = self.path.join(name);
        if let Some(parent) = p.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        let _guard = FILES.write().unwrap_or_else(PoisonError::into_inner);
        fs::write(&p, content).unwrap();
        p
    }

    /// A `dotenv` invocation in this directory with the given arguments.
    pub fn dotenv<S: AsRef<OsStr>>(&self, args: &[S]) -> Run {
        let mut cmd = Command::new(binary());
        cmd.current_dir(&self.path).args(args).env_clear();
        for k in KEEP {
            if let Some(v) = std::env::var_os(k) {
                cmd.env(k, v);
            }
        }
        Run { cmd, stdin: None }
    }

    /// `dotenv <args> -p <name>`: the value the command would see for `name`.
    pub fn print(&self, args: &[&str], name: &str) -> String {
        self.print_env(args, name, &[])
    }

    pub fn print_env(&self, args: &[&str], name: &str, env: &[(&str, &str)]) -> String {
        let mut a = args.to_vec();
        a.extend(["-p", name]);
        let out = self.dotenv(&a).envs(env).run();
        out.assert_code(0);
        out.stdout
            .strip_suffix('\n')
            .expect("-p output ends with a newline")
            .to_owned()
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

pub struct Run {
    pub cmd: Command,
    stdin: Option<Vec<u8>>,
}

impl Run {
    pub fn envs(mut self, env: &[(&str, &str)]) -> Run {
        self.cmd.envs(env.iter().copied());
        self
    }

    pub fn env(mut self, k: impl AsRef<OsStr>, v: impl AsRef<OsStr>) -> Run {
        self.cmd.env(k, v);
        self
    }

    pub fn stdin(mut self, data: &str) -> Run {
        self.stdin = Some(data.as_bytes().to_vec());
        self
    }

    pub fn run(mut self) -> Out {
        self.cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
        self.cmd.stdin(if self.stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        });
        let mut child = spawn(&mut self.cmd);
        if let Some(data) = self.stdin.take() {
            child.stdin.take().unwrap().write_all(&data).unwrap();
        }
        let out = child.wait_with_output().unwrap();
        Out {
            status: out.status,
            stdout: String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"),
            stderr: String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n"),
        }
    }
}

#[derive(Debug)]
pub struct Out {
    pub status: ExitStatus,
    pub stdout: String,
    pub stderr: String,
}

impl Out {
    #[track_caller]
    pub fn assert_code(&self, code: i32) -> &Out {
        assert_eq!(
            self.status.code(),
            Some(code),
            "unexpected exit status: {self:#?}"
        );
        self
    }

    /// Asserts a usage-style failure: exit 1 with `message` on stderr and
    /// nothing on stdout.
    #[track_caller]
    pub fn assert_error(&self, message: &str) {
        self.assert_code(1);
        assert!(self.stdout.is_empty(), "stdout should be empty: {self:#?}");
        assert!(
            self.stderr.contains(message),
            "stderr should contain {message:?}: {self:#?}"
        );
    }
}

pub fn path_str(p: &Path) -> &str {
    p.to_str().unwrap()
}

/// The `dotenv` binary under test.
pub fn binary() -> PathBuf {
    std::env::var_os("DOTENV_TEST_BIN")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_BIN_EXE_dotenv")))
}

/// A realistic multiline JSON document with the characters that matter to
/// the `.env` format inside it: `$`, `${...}`, `#`, backslashes, JSON
/// escapes, double quotes and non-ASCII text. In single quotes it must
/// arrive byte for byte.
pub const JSON_PAYLOAD: &str = r#"{
  "service": "billing",
  "version": 3,
  "enabled": true,
  "ratio": -0.25e3,
  "nothing": null,
  "price": "$9.99 # not a comment",
  "template": "Hello ${NAME}, total: $TOTAL",
  "path": "C:\\Users\\app\\config",
  "escapes": "line1\nline2\t\"quoted\" \u00e9",
  "unicode": "naïve café 日本 🚀",
  "url": "https://example.com/a?b=1&c=2#frag",
  "empty": {},
  "list": [1, 2, [3, {"deep": [true, false]}]],

  "hosts": [
    {"name": "a", "port": 8080},
    {"name": "b", "port": 8081}
  ]
}"#;

/// A pretty-printed JSON array of `items` objects (about 76 bytes each),
/// for testing large multiline values.
pub fn json_document(items: usize) -> String {
    let mut s = String::from("[\n");
    for i in 0..items {
        let sep = if i + 1 < items { "," } else { "" };
        s += &format!(
            "  {{\n    \"id\": {i},\n    \"name\": \"item #{i}\",\n    \"tags\": [\"$x\", \"a\\\\b\"]\n  }}{sep}\n"
        );
    }
    s + "]"
}
