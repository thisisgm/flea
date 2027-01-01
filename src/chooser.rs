// flea --picker: the per-user step that routes the desktop's file chooser here, see docs/install.md.
use crate::claims::{bound_utf8, read_regular_text, shown_path, StreamBudget};
use crate::error::io_message;
use crate::hyprkeys;
use crate::userfile::{config_home, create_file, data_file, replace_file};
use flea::chooser_startup as startup;
use std::borrow::Cow;
use std::fs;
use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[path = "chooser_conf.rs"]
mod conf;
#[path = "chooser_inherited.rs"]
mod inherited;

use conf::{drop_preferred, is_fleas, key_value, preferred_value, set_preferred, GROUP};

// The interface Flea's backend implements, and the only key in portals.conf that is Flea's to write.
const IFACE: &str = "org.freedesktop.impl.portal.FileChooser";
// gtk stays behind flea, so a box whose flea.portal went missing still has a chooser at all.
const PREFERRED: &str = "flea;gtk";
// What tools/flea-portal registers as; xdg-desktop-portal names a backend by this file's stem.
const PORTAL_FILE: &str = "flea.portal";
const TEMPLATE_LIMIT: u64 = 64 * 1024;
const PORTAL_CONF_MAX: u64 = 1024 * 1024;
const CHOOSER_DEFAULT_BUDGET: Duration = Duration::from_secs(10);
const ROUTE_DISPLAY_MAX: usize = 256;
const CHOOSER_REPORT_MAX: usize = 8 * 1024;
const CHOOSER_SUMMARY_RESERVE: usize = 96;
const UNKNOWN_PATHS_MAX: usize = 3;
const RESTARTED: &str = "xdg-desktop-portal restarted if it was running, so file dialogs follow now";
const AT_STARTUP: &str = "xdg-desktop-portal reads this at startup: systemctl --user restart xdg-desktop-portal";
const SESSION_RESTART: &str = "xdg-desktop-portal reads this at startup. Sign out and back in to apply the change.";
const FOLLOW_LINE_RESERVE: usize = AT_STARTUP.len() + 1;
const WINDOW_LINE_RESERVE: usize = 384;

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct ReleaseRouting {
    pub(crate) report: Option<String>,
    pub(crate) error: Option<String>,
}

impl ReleaseRouting {
    fn from_result(res: Result<String, String>) -> Self {
        match res {
            Ok(report) => Self { report: Some(report), error: None },
            Err(error) => Self { report: None, error: Some(error) },
        }
    }

    pub(crate) fn stdout_reserve(&self) -> usize {
        match &self.report {
            Some(report) => report.len() + 1 + WINDOW_LINE_RESERVE + FOLLOW_LINE_RESERVE,
            None if self.error.is_none() => WINDOW_LINE_RESERVE + FOLLOW_LINE_RESERVE,
            None => 0,
        }
    }
}

// flea --picker
// --default asks this before claiming, because a box with no flea.portal has nothing to prefer.
pub fn backend_installed() -> bool {
    installed_portal().is_some()
}

// `command` is the one the user ran, so a refusal that asks for a rerun names the right one.
pub fn claim(command: &str) -> i32 {
    claim_before(command, Instant::now() + CHOOSER_DEFAULT_BUDGET, &mut StreamBudget::new())
}

pub(crate) fn claim_before(command: &str, deadline: Instant, budget: &mut StreamBudget) -> i32 {
    if installed_portal().is_none() {
        budget.refusal(&format!(
            "{} is not installed in any portal folder, so the file chooser was not changed. Install the package first.",
            PORTAL_FILE
        ));
        return 1;
    }
    // A portal file that cannot be named is refused before either half, so a refused claim writes nothing.
    let desktops = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    let target = match portal_dir().and_then(|dir| {
        inherited::effective_conf(&dir, command, &desktops, Some(deadline), inherited::resolve_before)
    }) {
        Ok(target) => target,
        Err(why) => {
            budget.refusal(&why);
            return 1;
        }
    };
    report(
        ReleaseRouting::from_result(claim_chooser(target, preferred_for(&desktops))),
        hyprkeys::float_claim_before(deadline),
        deadline,
        budget,
    )
}

// flea --picker off
pub fn release() -> i32 {
    release_before(Instant::now() + CHOOSER_DEFAULT_BUDGET, &mut StreamBudget::new())
}

pub(crate) fn release_routing_before(deadline: Instant) -> ReleaseRouting {
    match portal_dir() {
        Ok(dir) => release_chooser_before(&dir, Some(deadline)),
        Err(error) => ReleaseRouting { report: None, error: Some(error) },
    }
}

pub(crate) fn finish_release_before(routing: ReleaseRouting, deadline: Instant, budget: &mut StreamBudget) -> i32 {
    report(routing, hyprkeys::float_release_before(deadline), deadline, budget)
}

pub(crate) fn release_before(deadline: Instant, budget: &mut StreamBudget) -> i32 {
    let routing = release_routing_before(deadline);
    finish_release_before(routing, deadline, budget)
}

// Each half stands on its own, so a failure in one still leaves the other's line on screen.
fn report(routing: ReleaseRouting, window: Result<String, String>, deadline: Instant, budget: &mut StreamBudget) -> i32 {
    report_with(routing, window, deadline, budget, std::io::stdout().is_terminal())
}

fn report_with(
    routing: ReleaseRouting,
    window: Result<String, String>,
    deadline: Instant,
    budget: &mut StreamBudget,
    terminal: bool,
) -> i32 {
    let routed = routing.error.is_none() || routing.report.is_some();
    let mut status = 0;
    if let Some(line) = routing.report { budget.println(&line); }
    if let Some(why) = routing.error {
        budget.refusal(&why);
        status = 1;
    }
    let follow_reserved = if routed { budget.reserve_stdout(FOLLOW_LINE_RESERVE) } else { 0 };
    match window {
        Ok(line) => budget.println(&line),
        Err(why) => {
            budget.refusal(&why);
            status = 1;
        }
    }
    budget.restore_stdout(follow_reserved);
    // The portal reads its configuration once, at startup; emit restart guidance whenever any routing updated.
    if routed {
        let systemctl = startup::systemctl();
        let line = follow_line(terminal, systemctl.as_deref(), |bin| match startup::restart_with_before(bin, deadline) {
            Ok(()) => true,
            Err(warning) => { budget.portal_warning(warning); false }
        });
        budget.println(line);
    }
    status
}

// Output on a terminal gets the restart done; piped or redirected output is Settings > About or a script, which own theirs.
fn follow_line(
    terminal: bool,
    systemctl: Option<&Path>,
    restart: impl FnOnce(&Path) -> bool,
) -> &'static str {
    let Some(systemctl) = systemctl else {
        return SESSION_RESTART;
    };
    if terminal && restart(systemctl) {
        RESTARTED
    } else {
        AT_STARTUP
    }
}

// Sample input: XDG_CURRENT_DESKTOP=ubuntu:GNOME maps to flea;gnome;gtk.
fn preferred_for(desktops: &str) -> &'static str {
    for desktop in desktops.split(':') {
        if desktop.eq_ignore_ascii_case("kde") {
            return "flea;kde;gtk";
        }
        if desktop.eq_ignore_ascii_case("gnome") {
            return "flea;gnome;gtk";
        }
    }
    PREFERRED
}

fn claim_chooser(
    (path, desktop_file, template): (PathBuf, bool, Option<PathBuf>),
    preferred: &str,
) -> Result<String, String> {
    let text = match read_regular_text(&path, PORTAL_CONF_MAX)
        .map_err(|e| format!("{} could not be read: {}", shown_path(&path), e))?
    {
        Some(t) => t,
        None => {
            let initial = match template {
                Some(template) => inherit_chooser(&template, preferred)?,
                None => format!("{GROUP}\n{IFACE}={preferred}\n"),
            };
            check_portal_size(&path, &initial)?;
            let dir = path.parent().ok_or_else(|| format!("{} has no parent folder", shown_path(&path)))?;
            fs::create_dir_all(dir).map_err(|e| format!("{} could not be created: {}", shown_path(dir), io_message(&e)))?;
            create_file(&path, &initial)?;
            return Ok(format!("{}: {}, written to {}", IFACE, preferred, shown_path(&path)));
        }
    };
    let before = preferred_value(&text, IFACE);
    // Older claims may have left a bare user override that shadows all vendor routing.
    if !desktop_file
        && legacy_override(&text)
        && path.symlink_metadata().is_ok_and(|meta| meta.is_file())
        && let Some(template) = template {
            let next = inherit_chooser(&template, preferred)?;
            check_portal_size(&path, &next)?;
            replace_file(&path, &next)?;
            return Ok(format!("{}: {}, written to {}", IFACE, preferred, shown_path(&path)));
        }
    let Some(next) = set_preferred(&text, IFACE, preferred) else {
        return Ok(format!("{}: already {} in {}", IFACE, preferred, shown_path(&path)));
    };
    check_portal_size(&path, &next)?;
    replace_file(&path, &next)?;
    let mut line = format!("{}: {}, written to {}", IFACE, preferred, shown_path(&path));
    if desktop_file {
        line.push_str(", the file xdg-desktop-portal reads on this desktop");
    }
    match before.filter(|had| !is_fleas(had)) {
        Some(had) => line.push_str(&format!(
            "; it named {} before, and the undo below puts that back",
            bound_route(&had)
        )),
        None => line.push_str("; every other interface keeps the routing it had"),
    }
    Ok(line)
}

// Sample input: "[preferred]\norg.freedesktop.impl.portal.FileChooser=flea;gtk\n" is a legacy override.
fn legacy_override(text: &str) -> bool {
    let mut lines = text.lines();
    lines.next() == Some(GROUP)
        && matches!(
            lines.next().and_then(|line| key_value(line, IFACE)),
            Some(PREFERRED | "flea;kde;gtk" | "flea;gnome;gtk")
        )
        && lines.next().is_none()
}

fn inherit_chooser(template: &Path, preferred: &str) -> Result<String, String> {
    let base = read_regular_text(template, TEMPLATE_LIMIT)
        .and_then(|opt| opt.ok_or_else(|| "item not found".to_string()))
        .map_err(|e| format!("{} could not be read: {}", shown_path(template), e))?;
    let claimed = set_preferred(&base, IFACE, preferred).unwrap_or(base);
    let restored = drop_preferred(&claimed, IFACE);
    Ok(inherited::mark(
        &claimed,
        restored.as_deref().unwrap_or(&claimed),
    ))
}

fn check_portal_size(path: &Path, proposed: &str) -> Result<(), String> {
    if proposed.len() as u64 > PORTAL_CONF_MAX {
        return Err(format!(
            "{} would exceed the 1 MiB ({PORTAL_CONF_MAX}-byte) portal configuration size limit, so nothing was changed",
            shown_path(path)
        ));
    }
    Ok(())
}

// Every user portal file is cleaned: an older Flea wrote portals.conf even where a desktop file hid it.
#[cfg(test)]
fn release_chooser(dir: &Path) -> Result<String, String> {
    match release_chooser_before(dir, None) {
        ReleaseRouting { error: Some(err), .. } => Err(err),
        ReleaseRouting { report, .. } => Ok(report.unwrap_or_default()),
    }
}

fn release_chooser_before(dir: &Path, deadline: Option<Instant>) -> ReleaseRouting {
    release_chooser_with(dir, deadline, Instant::now)
}

fn release_chooser_with(
    dir: &Path,
    deadline: Option<Instant>,
    mut now: impl FnMut() -> Instant,
) -> ReleaseRouting {
    let plain = dir.join("portals.conf");
    let limit = CHOOSER_REPORT_MAX - CHOOSER_SUMMARY_RESERVE;
    let mut out = String::new();
    let mut count = 0usize;
    let mut omitted = 0usize;
    let finish = |mut out: String, count: usize, omitted: usize, error: Option<String>| {
        if omitted > 0 {
            let plural = if omitted == 1 { "" } else { "s" };
            out.push_str(&format!("\n... and {omitted} more portal file{plural} updated"));
        }
        let report = if count > 0 {
            Some(out)
        } else if error.is_none() {
            Some(format!("{IFACE}: nothing to undo, no portal configuration names Flea"))
        } else {
            None
        };
        ReleaseRouting { report, error }
    };
    let desktops = match inherited::user_desktop_files_before(dir, deadline) {
        Ok(desktops) => desktops,
        Err(err) => return ReleaseRouting { report: None, error: Some(err) },
    };
    let record = |line: String, out: &mut String, count: &mut usize, omitted: &mut usize| {
        *count += 1;
        let sep = usize::from(!out.is_empty());
        if *omitted == 0 && out.len() + sep + line.len() <= limit {
            if sep == 1 { out.push('\n'); }
            out.push_str(&line);
        } else if out.is_empty() {
            out.push_str(&bound_utf8(&line, limit));
        } else {
            *omitted += 1;
        }
    };
    for desktop in desktops {
        if deadline.is_some_and(|dl| now() >= dl) {
            return finish(out, count, omitted, Some("portal configuration cleanup timed out".to_string()));
        }
        match release_file(&desktop, false) {
            Ok(Some(line)) => record(line, &mut out, &mut count, &mut omitted),
            Ok(None) => {}
            Err(err) => return finish(out, count, omitted, Some(err)),
        }
    }
    if deadline.is_some_and(|dl| now() >= dl) {
        return finish(out, count, omitted, Some("portal configuration cleanup timed out".to_string()));
    }
    match release_file(&plain, true) {
        Ok(Some(line)) => record(line, &mut out, &mut count, &mut omitted),
        Ok(None) => {}
        Err(err) => return finish(out, count, omitted, Some(err)),
    }
    finish(out, count, omitted, None)
}

// One file's undo; `own_file` is portals.conf, which Flea may have created and so may remove.
fn release_file(path: &Path, own_file: bool) -> Result<Option<String>, String> {
    let Some(text) = read_regular_text(path, PORTAL_CONF_MAX)
        .map_err(|e| format!("{} could not be read: {}", shown_path(path), e))?
    else {
        return Ok(None);
    };
    let Some(next) = drop_preferred(&text, IFACE) else {
        return Ok(None);
    };
    // An untouched generated override goes away so the desktop can read its own configuration again.
    if (own_file && next.trim() == GROUP) || inherited::is_unmodified_copy(&next) {
        fs::remove_file(path)
            .map_err(|e| format!("{} could not be removed: {}", shown_path(path), io_message(&e)))?;
        return Ok(Some(format!("{}: Flea's override in {} was removed", IFACE, shown_path(path))));
    }
    let restored = preferred_value(&next, IFACE);
    check_portal_size(path, &next)?;
    replace_file(path, &next)?;
    Ok(Some(match restored {
        Some(had) => format!("{}: {} put back in {}", IFACE, bound_route(&had), shown_path(path)),
        None => format!("{}: Flea's line removed from {}", IFACE, shown_path(path)),
    }))
}

fn bound_route(route: &str) -> Cow<'_, str> {
    bound_utf8(route, ROUTE_DISPLAY_MAX)
}

fn portal_dir() -> Result<PathBuf, String> {
    Ok(config_home()?.join("xdg-desktop-portal"))
}

fn unknown_desktop(found: &[PathBuf], command: &str) -> String {
    let names: Vec<String> = found.iter().take(UNKNOWN_PATHS_MAX).map(|p| shown_path(p).into_owned()).collect();
    let mut listed = names.join(" or ");
    if found.len() > UNKNOWN_PATHS_MAX {
        listed.push_str(&format!(" (and {} more)", found.len() - UNKNOWN_PATHS_MAX));
    }
    format!("The desktop is unknown, so Flea cannot tell whether this desktop reads {}. Run {} inside the desktop session.", listed, command)
}

// Proof the package landed, the same search defaults::installed_entry() makes for its own file.
// corner: xdg-desktop-portal 1.22.1 reads its own datadir too, so a session narrowing XDG_DATA_DIRS
// off /usr/share is refused here rather than claimed behind a --default that refused the same box.
fn installed_portal() -> Option<PathBuf> {
    data_file(&format!("xdg-desktop-portal/portals/{}", PORTAL_FILE))
}

#[cfg(test)]
#[path = "chooser_tests.rs"]
mod tests;
