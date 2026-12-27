use flea::json::{escape, field_str};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    mpsc,
};
use std::time::{Duration, Instant};

const QUIET: Duration = Duration::from_millis(500);
const WAIT: Duration = Duration::from_secs(10);

pub(super) struct Fixture(pub(super) PathBuf);

impl Fixture {
    pub(super) fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir().join(format!(
            "flea-backend-atomicity-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed),
        ));
        fs::create_dir(&root).unwrap();
        fs::write(root.join("fixture-marker"), b"Flea atomicity fixture").unwrap();
        for dir in ["scope", "cache", "config", "state", "data", "run", "undo"] {
            fs::DirBuilder::new()
                .mode(0o700)
                .create(root.join(dir))
                .unwrap();
        }
        Self(root)
    }

    fn command(&self) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_flea"));
        cmd.env("HOME", &self.0)
            .env("XDG_CACHE_HOME", self.0.join("cache"))
            .env("XDG_CONFIG_HOME", self.0.join("config"))
            .env("XDG_STATE_HOME", self.0.join("state"))
            .env("XDG_DATA_HOME", self.0.join("data"))
            .env("XDG_RUNTIME_DIR", self.0.join("run"))
            .env("FLEA_UNDO_DIR", self.0.join("undo"));
        cmd
    }

    pub(super) fn scope(&self) -> PathBuf {
        self.0.join("scope")
    }

    pub(super) fn shelf(&self, verb: &str, paths: &[&Path]) {
        let output = self
            .command()
            .args(["shelf", verb])
            .args(paths)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        assert!(self.0.is_absolute() && self.0.join("fixture-marker").is_file());
        fs::remove_dir_all(&self.0).unwrap();
    }
}

pub(super) struct Wire {
    child: Child,
    replies: mpsc::Receiver<String>,
}

impl Wire {
    pub(super) fn new(f: &Fixture) -> Self {
        let mut child = f
            .command()
            .arg("--backend")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let stdout = child.stdout.take().unwrap();
        let (tx, replies) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines() {
                if tx.send(line.unwrap()).is_err() {
                    break;
                }
            }
        });
        Self { child, replies }
    }

    pub(super) fn send(&mut self, line: &str) {
        writeln!(self.child.stdin.as_mut().unwrap(), "{line}").unwrap();
    }

    pub(super) fn until(&self, matches: impl Fn(&str) -> bool) -> Vec<String> {
        let end = Instant::now() + WAIT;
        let mut batch = Vec::new();
        loop {
            let line = self
                .replies
                .recv_timeout(end.saturating_duration_since(Instant::now()))
                .unwrap_or_else(|err| panic!("{err}: {batch:?}"));
            assert_ne!(kind(&line), "error", "{line}");
            let done = matches(&line);
            batch.push(line);
            if done {
                return batch;
            }
        }
    }

    pub(super) fn settled(&self) -> Vec<String> {
        let mut batch = Vec::new();
        let end = Instant::now() + QUIET;
        while let Ok(line) = self
            .replies
            .recv_timeout(end.saturating_duration_since(Instant::now()))
        {
            batch.push(line);
        }
        batch
    }

    pub(super) fn list(&mut self, path: &Path, hidden: bool) {
        self.send(&format!(
            r#"{{"c":"list","path":"{}","hidden":{hidden},"first":16}}"#,
            path_text(path)
        ));
        self.until(|line| kind(line) == "rows");
    }

    pub(super) fn peek(&mut self, path: &Path, hidden: bool) {
        self.send(&format!(
            r#"{{"c":"peek","path":"{}","hidden":{hidden},"watch":true,"first":16}}"#,
            path_text(path)
        ));
        self.until(|line| kind(line) == "peeked");
    }

    pub(super) fn pause(&mut self, work: impl FnOnce()) {
        let pid = self.child.id() as libc::pid_t;
        // SAFETY: pid belongs to the fixture child, which has not been reaped.
        assert_eq!(unsafe { libc::kill(pid, libc::SIGSTOP) }, 0);
        let mut status = 0;
        // SAFETY: pid names our child and status is writable for one c_int.
        assert_eq!(
            unsafe { libc::waitpid(pid, &mut status, libc::WUNTRACED) },
            pid
        );
        assert!(libc::WIFSTOPPED(status));
        work();
        // SAFETY: the fixture still owns the stopped child returned by waitpid.
        assert_eq!(unsafe { libc::kill(pid, libc::SIGCONT) }, 0);
    }
}

impl Drop for Wire {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub(super) fn kind(line: &str) -> String {
    field_str(line, "t").unwrap()
}

pub(super) fn kinds(batch: &[String]) -> Vec<String> {
    batch.iter().map(|line| kind(line)).collect()
}

pub(super) fn path_text(path: &Path) -> String {
    escape(path.to_str().unwrap())
}
