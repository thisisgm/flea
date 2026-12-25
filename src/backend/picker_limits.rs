// Linux open-file limits use the system libc already linked by std, without a new crate.
use crate::error::io_message;
use std::os::raw::{c_int, c_ulong};
use std::sync::Once;

pub(super) const RLIMIT_NOFILE: c_int = 7;
// Leave room for standard streams, listing workers and thumbnail pipes.
pub(super) const DESCRIPTOR_RESERVE: usize = 64;
pub(super) const SYMLINK_DESCRIPTORS: usize = 2;
static RAISED: Once = Once::new();

#[repr(C)]
pub(super) struct Limit {
    pub(super) soft: c_ulong,
    pub(super) hard: c_ulong,
}
#[allow(clashing_extern_declarations)]
unsafe extern "C" {
    fn getrlimit(resource: c_int, limit: *mut Limit) -> c_int;
    pub(super) fn setrlimit(resource: c_int, limit: *const Limit) -> c_int;
}
fn current() -> Result<Limit, String> {
    let mut limit = Limit { soft: 0, hard: 0 };
    if unsafe { getrlimit(RLIMIT_NOFILE, &mut limit) } != 0 {
        return Err(format!("Cannot select items. The file chooser could not read how many it can take: {}.", io_message(&std::io::Error::last_os_error())));
    }
    Ok(limit)
}
pub(super) fn soft_limit() -> Result<usize, String> {
    current().map(|limit| limit.soft as usize)
}
// One re-exec shape for every child-process test, so the parent/child split reads once.
#[cfg(test)]
pub(crate) fn run_in_child(test: &str, env: &str) -> bool {
    if std::env::var_os(env).is_none() {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", test, "--nocapture"])
            .env(env, "1").output().unwrap();
        let report = format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
        assert!(output.status.success() && report.contains("1 passed"), "{}", report);
        return true;
    }
    false
}
pub(super) fn raise_soft_to_hard() {
    RAISED.call_once(|| {
        let result = current().and_then(|limit| {
            if limit.soft == limit.hard { return Ok(()); }
            let raised = Limit { soft: limit.hard, hard: limit.hard };
            if unsafe { setrlimit(RLIMIT_NOFILE, &raised) } != 0 {
                return Err(format!("Could not raise the file chooser's limit to {}: {}.", limit.hard, io_message(&std::io::Error::last_os_error())));
            }
            Ok(())
        });
        if let Err(error) = result { eprintln!("flea: {}", error); }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, Read, Write};
    use std::process::{Command, Stdio};
    const CHILD_ENV: &str = "FLEA_PICKER_RAISE_LIMIT_CHILD";
    const INITIAL_SOFT: c_ulong = 80;
    const HARD_LIMIT: c_ulong = 96;

    fn read_listing_reply(output: &mut impl BufRead, report: &mut String, directory: &str) -> std::io::Result<bool> {
        loop {
            let mut line = String::new();
            if output.read_line(&mut line)? == 0 {
                return Ok(false);
            }
            // Sample replies: {"t":"rows","start":0,"rows":[]} or {"t":"error","where":"scan","path":"/missing","msg":"..."}.
            let reply = crate::json::field_str(&line, "t");
            let listed = reply.as_deref() == Some("rows");
            let failed = reply.as_deref() == Some("error")
                && crate::json::field_str(&line, "path").as_deref() == Some(directory);
            report.push_str(&line);
            if listed || failed {
                return Ok(listed);
            }
        }
    }

    #[test]
    fn picker_listing_reader_stops_at_each_terminal_reply_and_keeps_its_report() {
        const DIRECTORY: &str = "/missing";
        const ROWS: &[u8] = b"{\"t\":\"listed\",\"path\":\"/missing\",\"n\":0}\n{\"t\":\"rows\",\"start\":0,\"rows\":[]}\n";
        const ERROR: &[u8] = b"{\"t\":\"error\",\"where\":\"scan\",\"path\":\"/missing\",\"msg\":\"No such file or directory\"}\n";
        const OTHER_ERROR: &[u8] = b"{\"t\":\"error\",\"where\":\"scan\",\"path\":\"/other\",\"msg\":\"unrelated failure\"}\n";
        const UNREAD: &[u8] = b"the backend is still waiting for stdin\n";
        for (terminal, expected_listed) in [(ROWS, true), (ERROR, false)] {
            let mut expected_report = OTHER_ERROR.to_vec();
            expected_report.extend_from_slice(terminal);
            let mut fixture = expected_report.clone();
            fixture.extend_from_slice(UNREAD);
            let mut output = std::io::Cursor::new(fixture);
            let mut report = String::new();
            let listed = read_listing_reply(&mut output, &mut report, DIRECTORY).unwrap();
            assert_eq!(listed, expected_listed, "{}", report);
            assert_eq!(report.as_bytes(), expected_report, "listing reader must stop at its terminal reply: {}", report);
        }
    }

    #[test]
    fn picker_raises_soft_limit_to_hard_only_once_in_a_child() {
        if super::run_in_child("backend::picker::limits::tests::picker_raises_soft_limit_to_hard_only_once_in_a_child", CHILD_ENV) {
            return;
        }
        let limit = Limit { soft: INITIAL_SOFT, hard: HARD_LIMIT };
        assert_eq!(unsafe { setrlimit(RLIMIT_NOFILE, &limit) }, 0);
        raise_soft_to_hard();
        let raised = current().unwrap();
        assert_eq!(raised.soft, HARD_LIMIT);
        assert_eq!(raised.hard, HARD_LIMIT);
        assert_eq!(unsafe { setrlimit(RLIMIT_NOFILE, &limit) }, 0);
        raise_soft_to_hard();
        assert_eq!(current().unwrap().soft, INITIAL_SOFT, "startup raise runs only once");
    }

    #[test]
    fn non_picker_backend_keeps_soft_limit_after_a_listing_in_a_child() {
        const LIST_CHILD_ENV: &str = "FLEA_NON_PICKER_LIMIT_CHILD";
        if std::env::var_os(LIST_CHILD_ENV).is_some() {
            let limit = Limit { soft: INITIAL_SOFT, hard: HARD_LIMIT };
            assert_eq!(unsafe { setrlimit(RLIMIT_NOFILE, &limit) }, 0);
            assert_eq!(crate::backend::run::run(), 0);
            assert_eq!(current().unwrap().soft, INITIAL_SOFT, "non-picker backend must keep its soft limit after listing");
            return;
        }
        let directory = std::env::current_dir().unwrap().join("src/backend");
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "backend::picker::limits::tests::non_picker_backend_keeps_soft_limit_after_a_listing_in_a_child", "--nocapture"])
            .env(LIST_CHILD_ENV, "1")
            .env("XDG_CACHE_HOME", std::env::temp_dir())
            .env_remove(crate::prefetch::LIST_ENV)
            .env_remove("FLEA_UNDO_DIR")
            .env_remove("XDG_RUNTIME_DIR")
            .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped())
            .spawn().unwrap();
        let mut input = child.stdin.take().unwrap();
        writeln!(input, r#"{{"c":"list","path":"{}"}}"#, crate::json::escape(&directory.to_string_lossy())).unwrap();
        let mut output = std::io::BufReader::new(child.stdout.take().unwrap());
        let mut report = String::new();
        let listed = read_listing_reply(&mut output, &mut report, &directory.to_string_lossy());
        let quit = if matches!(listed, Ok(true)) {
            writeln!(input, r#"{{"c":"quit"}}"#)
        } else {
            Ok(())
        };
        drop(input);
        let drained = output.read_to_string(&mut report);
        let result = child.wait_with_output().unwrap();
        report.push_str(&String::from_utf8_lossy(&result.stderr));
        assert!(matches!(listed, Ok(true)) && quit.is_ok() && drained.is_ok() && result.status.success() && report.contains("1 passed"),
            "listing read: {:?}, quit: {:?}, drain: {:?}\n{}", listed, quit, drained, report);
    }

    #[test]
    fn picker_budget_uses_the_hard_limit_in_a_child() {
        const BUDGET_CHILD_ENV: &str = "FLEA_PICKER_HARD_BUDGET_CHILD";
        if super::run_in_child("backend::picker::limits::tests::picker_budget_uses_the_hard_limit_in_a_child", BUDGET_CHILD_ENV) {
            return;
        }
        let limit = Limit { soft: INITIAL_SOFT, hard: HARD_LIMIT };
        assert_eq!(unsafe { setrlimit(RLIMIT_NOFILE, &limit) }, 0);
        let budget = HARD_LIMIT as usize - DESCRIPTOR_RESERVE;
        let paths: Vec<_> = std::fs::read_dir(std::env::current_dir().unwrap().join("src/backend")).unwrap()
            .map(|entry| entry.unwrap().path()).filter(|path| path.is_file()).take(budget + 1).collect();
        assert_eq!(paths.len(), budget + 1, "read-only source files supply both sides of the budget boundary");
        let state = super::super::State::default();
        let soft_budget = INITIAL_SOFT as usize - DESCRIPTOR_RESERVE;
        let cancel = super::super::Cancellation::default();
        let within_hard = state.check_budget(&paths[..soft_budget + 1], false, &cancel);
        assert!(within_hard.is_ok(), "picker budget must use the hard limit: {:?}", within_hard);
        assert_eq!(current().unwrap().soft, HARD_LIMIT);
        let error = state.check_budget(&paths, false, &cancel).unwrap_err();
        assert!(error.ends_with(&format!("The file chooser takes at most {}.", budget)), "{}", error);
    }
}
