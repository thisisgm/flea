use crate::backend::{child, jail, sandbox};
use flea::bytename::ExactText as _;
use std::ffi::OsStr;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

const QT6_LOCATIONS: &[&str] = &["/usr/lib/qt6/bin/qml", "/usr/lib64/qt6/bin/qml"];
const PROBE_LIMIT: Duration = Duration::from_secs(2);
const VERSION_BYTES: u64 = 256;

pub(super) fn program() -> Option<&'static Path> {
    static PROGRAM: OnceLock<Option<PathBuf>> = OnceLock::new();
    PROGRAM
        .get_or_init(|| {
            program_for(
                &std::env::var_os("PATH").unwrap_or_default(),
                QT6_LOCATIONS.iter().map(PathBuf::from),
                sandbox::programs::visible,
                qt6_in_jail,
            )
        })
        .as_deref()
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
    use crate::backend::testdir::TestDir;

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
