use crate::defaults::{self, omarchyicons, REFUSED};
use crate::{chooser, usage};
use flea::udiskierule;
use std::borrow::Cow;
use std::io::{Read, Write};
use std::path::Path;
use std::time::{Duration, Instant};

// Aggregate output budgets strictly inside Settings' 64 KiB pipe limit (40 KiB max helper stderr + 12 KiB Flea stderr <= 52 KiB).
pub(crate) const STDOUT_CAP: usize = 16 * 1024;
pub(crate) const STDERR_CAP: usize = 12 * 1024;
const MAX_REFUSAL_LINE: usize = 4 * 1024;
const PORTAL_WARNING_RESERVE: usize = 256;
pub(crate) const PATH_DISPLAY_MAX: usize = 256;
const PORTAL_RELEASE_BUDGET: Duration = Duration::from_secs(2);

pub(crate) fn bound_utf8(text: &str, max: usize) -> Cow<'_, str> {
    if text.len() <= max { return Cow::Borrowed(text); }
    if max <= 3 {
        let mut end = max;
        while !text.is_char_boundary(end) { end -= 1; }
        return Cow::Borrowed(&text[..end]);
    }
    let mut end = max - 3;
    while !text.is_char_boundary(end) { end -= 1; }
    Cow::Owned(format!("{}...", &text[..end]))
}

pub(crate) fn bound_path(path: &Path, max: usize) -> Cow<'_, str> {
    match path.to_str() {
        Some(text) => bound_utf8(text, max),
        None => Cow::Owned(bound_utf8(&path.display().to_string(), max).into_owned()),
    }
}

pub(crate) fn shown_path(path: &Path) -> Cow<'_, str> { bound_path(path, PATH_DISPLAY_MAX) }

// Nonblocking regular-file text read preserving NotFound, regular symlinks, and directory errors.
pub(crate) fn read_regular_text(path: &Path, limit: u64) -> Result<Option<String>, String> {
    let meta = match std::fs::metadata(path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(crate::error::io_message(&e)),
    };
    if meta.is_dir() {
        return Err("item is a folder".to_string());
    }
    if !meta.is_file() {
        return Err("not a regular file".to_string());
    }
    let (file, fmeta) = crate::backend::regfile::open_if_regular_with_meta(path, 0)
        .map_err(|e| crate::error::io_message(&e))?;
    if fmeta.len() > limit {
        return Err(format!("larger than {limit} bytes"));
    }
    let mut text = String::new();
    let read_len = file.take(limit + 1).read_to_string(&mut text).map_err(|e| crate::error::io_message(&e))?;
    if read_len as u64 > limit { return Err(format!("larger than {limit} bytes")); }
    Ok(Some(text))
}

pub(crate) struct StreamBudget {
    stdout_rem: usize,
    stderr_rem: usize,
    warning_rem: usize,
    #[cfg(test)]
    captured: Option<(Vec<u8>, Vec<u8>)>,
}

impl StreamBudget {
    pub(crate) fn new() -> Self {
        Self {
            stdout_rem: STDOUT_CAP,
            stderr_rem: STDERR_CAP - PORTAL_WARNING_RESERVE,
            warning_rem: PORTAL_WARNING_RESERVE,
            #[cfg(test)]
            captured: None,
        }
    }

    #[cfg(test)]
    pub(crate) fn buffered() -> Self { Self { captured: Some((Vec::new(), Vec::new())), ..Self::new() } }

    #[cfg(test)]
    pub(crate) fn take_captured(&mut self) -> (String, String) {
        let (out, err) = self.captured.take().unwrap_or_default();
        (String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
    }

    pub(crate) fn println(&mut self, text: &str) {
        #[cfg(test)]
        if let Some((out, _)) = &mut self.captured {
            let cap = self.stdout_rem;
            write_capped_line(&mut self.stdout_rem, "", text, cap, out);
            return;
        }
        self.write_stdout(text, &mut std::io::stdout());
    }

    pub(crate) fn refusal(&mut self, text: &str) {
        #[cfg(test)]
        if let Some((_, err)) = &mut self.captured {
            let cap = self.stderr_rem.min(MAX_REFUSAL_LINE);
            write_capped_line(&mut self.stderr_rem, "flea: ", text, cap, err);
            return;
        }
        self.write_refusal(text, &mut std::io::stderr());
    }

    pub(crate) fn portal_warning(&mut self, text: &str) {
        #[cfg(test)]
        if let Some((_, err)) = &mut self.captured {
            let cap = self.warning_rem;
            write_capped_line(&mut self.warning_rem, "flea: ", text, cap, err);
            return;
        }
        self.write_portal_warning(text, &mut std::io::stderr());
    }

    pub(crate) fn reserve_stdout(&mut self, bytes: usize) -> usize { let n = bytes.min(self.stdout_rem); self.stdout_rem -= n; n }
    pub(crate) fn restore_stdout(&mut self, reserved: usize) { self.stdout_rem += reserved; }
    fn write_stdout(&mut self, text: &str, out: &mut impl Write) { let cap = self.stdout_rem; write_capped_line(&mut self.stdout_rem, "", text, cap, out); }
    fn write_refusal(&mut self, text: &str, out: &mut impl Write) { let cap = self.stderr_rem.min(MAX_REFUSAL_LINE); write_capped_line(&mut self.stderr_rem, "flea: ", text, cap, out); }
    fn write_portal_warning(&mut self, text: &str, out: &mut impl Write) { let cap = self.warning_rem; write_capped_line(&mut self.warning_rem, "flea: ", text, cap, out); }
}

fn write_capped_line(
    remaining: &mut usize,
    prefix: &str,
    text: &str,
    line_cap: usize,
    out: &mut impl Write,
) {
    let cap = line_cap.min(*remaining);
    if cap <= prefix.len() + 1 {
        *remaining = 0;
        return;
    }
    let body_cap = cap - prefix.len() - 1;
    let body = bound_utf8(text, body_cap);
    let written = prefix.len() + body.len() + 1;
    let _ = out.write_all(prefix.as_bytes()).and_then(|()| out.write_all(body.as_bytes())).and_then(|()| out.write_all(b"\n"));
    if text.len() > body_cap && cap == *remaining { *remaining = 0; } else { *remaining = remaining.saturating_sub(written); }
}

// --default owns both per-user steps, because a user updating from 0.1.3 has no picker routing yet.
pub(super) fn default_command(args: &[String]) -> i32 {
    match args.get(1).map(String::as_str) {
        Some("--default") => default_flag(&args[2..]),
        Some("--udiskie") => udiskie_flag(&args[2..]),
        _ => usage("unknown default command"),
    }
}

fn default_flag(rest: &[String]) -> i32 {
    let words: Vec<&str> = rest.iter().map(String::as_str).collect();
    match words.as_slice() {
        [] => claim_both(true),
        ["off"] => release_both(),
        ["--no-udiskie"] => claim_both(false),
        ["off", "--no-udiskie"] => release_both_without_udiskie(),
        _ => usage("--default takes nothing, off, or --no-udiskie"),
    }
}

fn udiskie_flag(rest: &[String]) -> i32 {
    let words: Vec<&str> = rest.iter().map(String::as_str).collect();
    let done = match words.as_slice() {
        [] => udiskierule::claim(),
        ["off"] => udiskierule::release(),
        _ => usage("--udiskie takes nothing, or off"),
    };
    report(done)
}

fn report(done: Result<String, String>) -> i32 {
    let mut budget = StreamBudget::new();
    match done {
        Ok(line) => { budget.println(&line); 0 }
        Err(error) => { budget.refusal(&error); REFUSED }
    }
}

pub(super) fn claim_both(udiskie: bool) -> i32 {
    let op_deadline = Instant::now() + defaults::DEFAULT_OP_BUDGET;
    let mut budget = StreamBudget::new();
    let handler = defaults::claim_before(op_deadline, udiskie, &mut budget);
    // A refused handler claim has claimed nothing, so the picker half must not write either.
    if handler != 0 {
        return handler;
    }
    let (command, undo) = if udiskie {
        ("flea --default", "flea --default off")
    } else {
        ("flea --default --no-udiskie", "flea --default off --no-udiskie")
    };
    // A source build has no flea.portal to prefer, which is the picker's precondition, not a failure here.
    let status = if chooser::backend_installed() {
        chooser::claim_before(command, op_deadline, &mut budget)
    } else {
        budget.refusal(
            "no file chooser service is installed, so Flea could not become the file chooser",
        );
        0
    };
    // The one undo line this invocation ends on: --default off releases both halves it just claimed.
    budget.println(&format!("undo both with: {undo}"));
    status
}

// flea --picker on its own, so it owns the undo line --default must not print for it.
pub(super) fn claim_picker() -> i32 {
    let installed = chooser::backend_installed();
    let status = chooser::claim("flea --picker");
    if installed {
        StreamBudget::new().println("undo both with: flea --picker off");
    }
    status
}

pub(super) fn release_both() -> i32 {
    release_both_with(true)
}

fn release_both_without_udiskie() -> i32 {
    release_both_with(false)
}

fn release_both_with(udiskie: bool) -> i32 {
    release_both_with_steps(
        udiskie,
        &mut StreamBudget::new(),
        chooser::release_routing_before,
        defaults::release_before,
        chooser::finish_release_before,
    )
}

pub(crate) fn release_both_with_steps(
    udiskie: bool,
    budget: &mut StreamBudget,
    release_routing: impl FnOnce(Instant) -> chooser::ReleaseRouting,
    release_defaults: impl FnOnce(Instant, bool, &mut StreamBudget) -> i32,
    finish_chooser: impl FnOnce(chooser::ReleaseRouting, Instant, &mut StreamBudget) -> i32,
) -> i32 {
    let now = Instant::now();
    let op_deadline = now + defaults::DEFAULT_OP_BUDGET;
    let routing_deadline = (now + PORTAL_RELEASE_BUDGET).min(op_deadline);
    let routing = release_routing(routing_deadline);
    let reserved = budget.reserve_stdout(routing.stdout_reserve());
    let handler = release_defaults(op_deadline, udiskie, budget);
    budget.restore_stdout(reserved);
    let picker = finish_chooser(routing, op_deadline, budget);
    handler.max(picker)
}

// flea --icons [sync|off]: the Omarchy icon templates alone; sync is the quiet run a window starts after its first frame.
pub(super) fn icons(args: &[String]) -> i32 {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let done = match words.as_slice() {
        [] => omarchyicons::claim(),
        ["sync"] => omarchyicons::sync(),
        ["off"] => omarchyicons::release(),
        _ => usage("--icons takes nothing, sync, or off"),
    };
    report(done)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stream_budget_caps_stdout_and_reserves_first_actionable_refusal() {
        let mut budget = StreamBudget::new();
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        budget.write_stdout(&"s".repeat(STDOUT_CAP + 200), &mut stdout);
        budget.write_stdout("dropped after cap", &mut stdout);
        assert_eq!(stdout.len(), STDOUT_CAP);
        assert!(stdout.ends_with(b"...\n"));

        let huge_refusal = format!("XDG_MENU_PREFIX '{}' escapes", "a".repeat(65_535));
        for _ in 0..5 {
            budget.write_refusal(&huge_refusal, &mut stderr);
        }
        assert!(stderr.len() <= STDERR_CAP, "len={}", stderr.len());
        let text = std::str::from_utf8(&stderr).expect("valid UTF-8");
        let first = text.lines().next().expect("first refusal");
        assert!(first.starts_with("flea: XDG_MENU_PREFIX '"), "{first}");
        assert!(first.ends_with("..."), "{first}");
        assert_eq!(first.len() + 1, MAX_REFUSAL_LINE);
        assert!(text.ends_with('\n'));
    }

    #[test]
    fn bound_utf8_respects_multibyte_char_boundaries() {
        let mut s = "a".repeat(12);
        s.push('\u{20AC}');
        s.push_str("tail");
        let out = bound_utf8(&s, 16);
        assert!(out.len() <= 16);
        assert!(out.ends_with("..."));
        assert!(!out.contains('\u{20AC}'));
    }

    #[test]
    fn portal_warning_is_reserved_within_stderr_cap_after_exhausted_refusals() {
        let mut budget = StreamBudget::new();
        let mut stderr = Vec::new();
        let huge = "x".repeat(65_535);
        for _ in 0..5 {
            budget.write_refusal(&huge, &mut stderr);
        }
        budget.write_portal_warning(flea::chooser_startup::RESTART_WARNING, &mut stderr);
        assert!(stderr.len() <= STDERR_CAP, "len={}", stderr.len());
        let text = std::str::from_utf8(&stderr).expect("valid UTF-8");
        assert!(text.contains("systemctl --user restart xdg-desktop-portal"), "{text}");
        assert!(text.contains("journalctl --user -u xdg-desktop-portal.service"), "{text}");
    }

    #[test]
    fn read_regular_text_refuses_fifo_and_dir_and_bounds_long_paths() {
        use crate::backend::fifotest::{mkfifo, within};
        use crate::backend::testdir::TestDir;
        let dir = TestDir::new("claims-regfile");
        let file = dir.file("ok.conf", "hello\n");
        let link = dir.join("link.conf");
        std::os::unix::fs::symlink(&file, &link).unwrap();
        assert_eq!(read_regular_text(&file, 64).unwrap().as_deref(), Some("hello\n"));
        assert_eq!(read_regular_text(&link, 64).unwrap().as_deref(), Some("hello\n"));
        assert_eq!(read_regular_text(&dir.join("absent"), 64).unwrap(), None);
        let folder = dir.dir("sub");
        assert_eq!(read_regular_text(&folder, 64).unwrap_err(), "item is a folder");
        let fifo = dir.join("pipe");
        mkfifo(&fifo);
        let fifo_err = within("read_regular_text", move || read_regular_text(&fifo, 64)).unwrap_err();
        assert_eq!(fifo_err, "not a regular file");
        let big = dir.file("big", &"x".repeat(65));
        assert_eq!(read_regular_text(&big, 64).unwrap_err(), "larger than 64 bytes");
        let long_path = Path::new("/").join("a".repeat(500));
        let shown = bound_path(&long_path, PATH_DISPLAY_MAX);
        assert_eq!(shown.len(), PATH_DISPLAY_MAX);
        assert!(shown.ends_with("..."));
    }

    #[test]
    fn release_both_with_runs_bounded_routing_first_and_preserves_output_order() {
        use std::cell::RefCell;
        for want_udiskie in [true, false] {
            let (start, order, stdout) = (Instant::now(), RefCell::new(Vec::new()), RefCell::new(Vec::new()));
            let status = release_both_with_steps(
                want_udiskie,
                &mut StreamBudget::new(),
                |routing_dl| {
                    let rem = routing_dl.saturating_duration_since(Instant::now());
                    assert!(start.elapsed() < Duration::from_millis(200));
                    assert!(rem >= Duration::from_millis(1800) && rem <= PORTAL_RELEASE_BUDGET, "rem={rem:?}");
                    order.borrow_mut().push("routing");
                    chooser::ReleaseRouting { report: Some("org.freedesktop.impl.portal.FileChooser: removed".into()), error: None }
                },
                |op_dl, udiskie, budget| {
                    assert_eq!(udiskie, want_udiskie);
                    let rem = op_dl.saturating_duration_since(Instant::now());
                    assert!(rem >= Duration::from_secs(11) && rem <= defaults::DEFAULT_OP_BUDGET, "op={rem:?}");
                    order.borrow_mut().push("defaults");
                    let mut out = stdout.borrow_mut();
                    budget.write_stdout("inode/directory: removed", &mut *out);
                    budget.write_stdout("keys: removed", &mut *out);
                    1
                },
                |routing, op_dl, budget| {
                    assert!(op_dl.saturating_duration_since(Instant::now()) >= Duration::from_secs(11));
                    order.borrow_mut().push("chooser");
                    let mut out = stdout.borrow_mut();
                    budget.write_stdout(&routing.report.unwrap(), &mut *out);
                    budget.write_stdout("window: removed", &mut *out);
                    budget.write_stdout("xdg-desktop-portal reads this at startup", &mut *out);
                    0
                },
            );
            assert_eq!(status, 1);
            assert_eq!(*order.borrow(), ["routing", "defaults", "chooser"]);
            let text = String::from_utf8(stdout.into_inner()).unwrap();
            let lines: Vec<&str> = text.lines().collect();
            assert_eq!(lines, [
                "inode/directory: removed",
                "keys: removed",
                "org.freedesktop.impl.portal.FileChooser: removed",
                "window: removed",
                "xdg-desktop-portal reads this at startup",
            ]);
        }
    }
}
