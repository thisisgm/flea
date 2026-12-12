use super::{Job, Pending};
use crate::backend::{child, jail, sandbox};
use flea::bytename::ExactText as _;
use std::ffi::OsStr;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{LazyLock, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

const QT6_LOCATIONS: &[&str] = &["/usr/lib/qt6/bin/qml", "/usr/lib64/qt6/bin/qml"];
const PROBE_LIMIT: Duration = Duration::from_secs(2);
const RETRY_AFTER: Duration = Duration::from_secs(30);
const VERSION_BYTES: u64 = 256;

#[derive(Default)]
pub(super) struct ProgramCache {
    found: OnceLock<PathBuf>,
    state: Mutex<Discovery>,
}

#[derive(Default)]
struct Discovery {
    retry_at: Option<Instant>,
    // Some reserves the single probe and holds the latest jobs until it completes.
    pending: Option<Pending>,
}

pub(super) enum Lookup<'a> {
    Ready(Job, Option<&'a Path>),
    Probe(Probe<'a>),
    Deferred,
}

pub(super) struct Probe<'a>(Option<&'a ProgramCache>);

impl ProgramCache {
    fn state(&self) -> MutexGuard<'_, Discovery> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    // Requests arriving during discovery need neither a worker nor an open input file.
    pub(super) fn defer_if_probing(&self, job: Job) -> Option<Job> {
        if self.found.get().is_none() {
            if let Some(pending) = &mut self.state().pending {
                pending.insert(job);
                return None;
            }
        }
        Some(job)
    }

    pub(super) fn cancel(&self, job: &Job) {
        if let Some(pending) = &mut self.state().pending {
            pending.cancel(job);
        }
    }

    pub(super) fn lookup(&self, job: Job, now: Instant) -> Lookup<'_> {
        if let Some(path) = self.found.get() {
            return Lookup::Ready(job, Some(path));
        }
        let mut state = self.state();
        if let Some(path) = self.found.get() {
            return Lookup::Ready(job, Some(path));
        }
        if let Some(pending) = &mut state.pending {
            pending.insert(job);
            return Lookup::Deferred;
        }
        if state.retry_at.is_some_and(|at| now < at) {
            return Lookup::Ready(job, None);
        }
        let mut pending = Pending::default();
        pending.insert(job);
        state.pending = Some(pending);
        Lookup::Probe(Probe(Some(self)))
    }

    fn publish(&self, path: Option<PathBuf>, now: Instant) -> (Option<&Path>, Pending) {
        let mut state = self.state();
        let found = path.map(|path| self.found.get_or_init(|| path).as_path());
        state.retry_at = found.is_none().then(|| now + RETRY_AFTER);
        (found, state.pending.take().expect("probe reservation"))
    }
}

impl<'a> Probe<'a> {
    pub(super) fn run(
        mut self,
        now: impl FnOnce() -> Instant,
        discover: impl FnOnce() -> Option<PathBuf>,
    ) -> (Option<&'a Path>, Pending) {
        let path = discover();
        let completed = self.0.unwrap().publish(path, now());
        self.0 = None;
        completed
    }
}

impl Drop for Probe<'_> {
    fn drop(&mut self) {
        if let Some(cache) = self.0 {
            let (_, pending) = cache.publish(None, Instant::now());
            pending.fail();
        }
    }
}

pub(super) static PROGRAM: LazyLock<ProgramCache> = LazyLock::new(ProgramCache::default);

pub(super) fn discover() -> Option<PathBuf> {
    program_for(
        &std::env::var_os("PATH").unwrap_or_default(),
        QT6_LOCATIONS.iter().map(PathBuf::from),
        sandbox::programs::visible,
        qt6_in_jail,
    )
}

fn program_for(
    path: &OsStr,
    packaged: impl IntoIterator<Item = PathBuf>,
    visible: impl Fn(PathBuf) -> Option<PathBuf>,
    is_qt6: impl Fn(&Path) -> bool,
) -> Option<PathBuf> {
    ["qml6", "qml-qt6", "qml"]
        .into_iter()
        .flat_map(|name| sandbox::programs::candidates(path, name).map(move |path| (name, path)))
        .filter_map(|(name, path)| visible(path).map(|program| (name, program)))
        .find_map(|(name, program)| (name != "qml" || is_qt6(&program)).then_some(program))
        .or_else(|| packaged.into_iter().find_map(visible))
}

fn qt6_in_jail(program: &Path) -> bool {
    let inner = [
        program.exact_text().into_owned(),
        "--apptype".into(),
        "core".into(),
        "--version".into(),
    ];
    let mut argv = sandbox::wrap_readonly_extra(&inner, &[]);
    sandbox::add_status(&mut argv, inner.len());
    let Ok(mut jailed) = jail::spawn_jailed(&argv, |command| {
        command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
    }) else {
        return false;
    };
    if !matches!(
        child::wait_for_exit(&jailed.child, Instant::now() + PROBE_LIMIT),
        child::Woke::Exited
    ) {
        jail::kill_tree(&mut jailed);
        return false;
    }
    if !jailed.child.wait().is_ok_and(|status| status.success()) {
        return false;
    }
    let Some(stdout) = jailed.child.stdout.take() else {
        return false;
    };
    let mut version = String::new();
    stdout
        .take(VERSION_BYTES)
        .read_to_string(&mut version)
        .is_ok()
        && qt6_version(&version)
}

// Sample input: Qml Runtime 6.8.2
fn qt6_version(output: &str) -> bool {
    output
        .trim()
        .strip_prefix("Qml Runtime 6.")
        .is_some_and(|version| version.as_bytes().first().is_some_and(u8::is_ascii_digit))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::htmlreq::Ask;
    use crate::backend::testdir::TestDir;
    use std::sync::mpsc;

    #[test]
    fn failed_probe_retries_after_cooldown_and_keeps_a_found_program() {
        use std::cell::Cell;

        let cache = ProgramCache::default();
        let start = Instant::now();
        let clock = Cell::new(start);
        let probes = Cell::new(0);
        let qml = Path::new("/usr/bin/qml");
        let resolve = || {
            let (tx, _rx) = mpsc::channel();
            let job = Job::new(Ask::parse(r#"{"slot":"qml-cooldown"}"#), tx);
            match cache.lookup(job, clock.get()) {
                Lookup::Ready(job, path) => {
                    job.ticket.discard();
                    path
                }
                Lookup::Probe(probe) => {
                    let (path, pending) = probe.run(
                        || clock.get(),
                        || {
                            program_for(
                                OsStr::new("/usr/bin"),
                                [],
                                |path| (path == qml).then_some(path),
                                |_| {
                                    probes.set(probes.get() + 1);
                                    if probes.get() == 1 {
                                        clock.set(start + PROBE_LIMIT);
                                        return false;
                                    }
                                    true
                                },
                            )
                        },
                    );
                    pending.fail();
                    path
                }
                Lookup::Deferred => panic!("unexpected in-flight probe"),
            }
        };

        assert_eq!(resolve(), None);
        clock.set(start + RETRY_AFTER);
        assert_eq!(resolve(), None);
        assert_eq!(probes.get(), 1);
        clock.set(start + PROBE_LIMIT + RETRY_AFTER);
        assert_eq!(resolve(), Some(qml));
        clock.set(clock.get() + RETRY_AFTER);
        assert_eq!(resolve(), Some(qml));
        assert_eq!(probes.get(), 2);
    }

    #[test]
    fn qml_prefers_versioned_aliases_and_requires_proof_for_plain_qml() {
        let root = TestDir::new("qml-program");
        let search = root.path().as_os_str();
        let qml = root.script("qml", "#!/bin/sh\nprintf 'Qml Runtime 5.15.18\\n'\n");
        let packaged32 = root.script("lib-qml", "#!/bin/sh\nexit 0\n");
        let packaged64 = root.script("lib64-qml", "#!/bin/sh\nexit 0\n");
        let resolve = || {
            program_for(
                search,
                [packaged32.clone(), packaged64.clone()],
                |program| jail::executable_file(&program).then_some(program),
                |program| {
                    let output = std::process::Command::new(program)
                        .arg("--version")
                        .output()
                        .unwrap();
                    let version = std::str::from_utf8(&output.stdout).unwrap();
                    output.status.success() && qt6_version(version)
                },
            )
        };
        assert_eq!(resolve(), Some(packaged32.clone()));
        std::fs::remove_file(&packaged32).unwrap();
        assert_eq!(resolve(), Some(packaged64.clone()));
        std::fs::remove_file(&packaged64).unwrap();
        assert_eq!(resolve(), None);
        root.script("qml", "#!/bin/sh\nprintf 'Qml Runtime 6.8.3\\n'\n");
        assert_eq!(resolve(), Some(qml));
        let qt6 = root.script("qml-qt6", "#!/bin/sh\nexit 0\n");
        assert_eq!(resolve(), Some(qt6));
        let preferred = root.script("qml6", "#!/bin/sh\nexit 0\n");
        assert_eq!(resolve(), Some(preferred));
    }
}
