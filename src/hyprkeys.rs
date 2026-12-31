// The Hyprland config Flea writes: the two Omarchy file-manager keys for flea --default, and the
// picker's floating treatment for flea --picker, each one additive block in ~/.config/hypr/bindings.lua.
use crate::claims::{read_regular_text, shown_path};
use crate::userfile::{
    FileVersion, ReadTextError, VersionError, config_home, read_text_versioned,
    replace_file_versioned,
};
use std::borrow::Cow;
use std::fs;
use std::io::ErrorKind;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

// Markers at line start, so the inverse finds the block whatever the user wrote after it.
const BEGIN: &str = "-- flea --default: begin. Written by `flea --default`; `flea --default off` removes the block whole.";
const END: &str = "-- flea --default: end.";
const FLOAT_BEGIN: &str = "-- flea --picker: begin. Written by `flea --picker`; `flea --picker off` removes the block whole.";
const FLOAT_END: &str = "-- flea --picker: end.";
// The picker app id in crates/flea-gui/src/g2/picker_portal/launch.rs is separate from the main window's.
const PICKER_APP_ID: &str = "com.thisisgm.flea.picker";
// Omarchy 4.6 binds both to Folio; the cwd binding opens the active terminal's directory.
const BINDS: [(&str, &str, &str); 2] = [
    ("SUPER + SHIFT + F", "File manager", "flea --gui"),
    ("SUPER + ALT + SHIFT + F", "File manager (cwd)", "flea --gui \"$(omarchy-cmd-terminal-cwd)\""),
];
// hyprctl binds reports a chord as a mask: SUPER is 64, ALT is 8, SHIFT is 1.
const MODMASKS: [u32; 2] = [65, 73];
const KEYS_SKIPPED: &str = "keys: skipped (not an Omarchy Hyprland session)";
const WINDOW_SKIPPED: &str = "window: skipped (not an Omarchy Hyprland session)";
const LOADER_MAX_BYTES: u64 = 1024 * 1024;
const HYPRCTL_DEFAULT_BUDGET: Duration = Duration::from_secs(10);
const HYPRCTL_CLEANUP_MARGIN: Duration = Duration::from_secs(1);
const MIN_REVERSIBLE_WINDOW: Duration = Duration::from_millis(1500);
const HYPRCTL_OUTPUT_MAX: usize = 64 * 1024;
const HYPRCTL_DESC_DISPLAY_MAX: usize = 128;
const HYPRCTL_ERROR_DISPLAY_MAX: usize = 1024;

struct BindingsSnapshot { text: String, mode: u32, version: FileVersion }
struct WriteGuard<'a> { path: &'a Path, prior: &'a BindingsSnapshot, published: &'a FileVersion, claimed: &'a str }

#[allow(dead_code)]
pub fn claim() -> Result<String, String> { claim_before(Instant::now() + HYPRCTL_DEFAULT_BUDGET) }

pub fn claim_before(deadline: Instant) -> Result<String, String> {
    let path = bindings_path()?;
    let Some(snap) = read_versioned(&path)? else { return Ok(KEYS_SKIPPED.into()); };
    let Some((claimed, placed)) = claimed(&snap.text)? else {
        return Ok(format!("keys: already Flea's, the flea --default block is in {}", shown_path(&path)));
    };
    check_bindings_size(&path, &claimed)?;
    let check_dl = check_deadline(deadline);
    ensure_reversible_window(deadline)?;
    check_preexisting_errors(check_dl)?;
    let were = were_line(current_descriptions_before(check_dl));
    ensure_reversible_window(deadline)?;
    let published = replace_file_versioned(&path, &snap.version, &claimed, Some(snap.mode))
        .map_err(VersionError::into_message)?;
    let guard = WriteGuard { path: &path, prior: &snap, published: &published, claimed: &claimed };
    let keys = format!("{} and {}", BINDS[0].0, BINDS[1].0);
    if reload_and_verify(&guard, check_dl, deadline)? {
        Ok(format!("keys: {} open Flea, {}; block {} {} and reloaded", keys, were, placed, shown_path(&path)))
    } else {
        Ok(format!("keys: {} open Flea, {}; block {} {}. Hyprland could not be reached, so run hyprctl reload inside the session.", keys, were, placed, shown_path(&path)))
    }
}

pub(crate) enum PendingRelease { Reload(PathBuf), Done(Result<String, String>) }

impl PendingRelease {
    pub(crate) fn finish(self, deadline: Instant) -> Result<String, String> {
        match self {
            Self::Reload(path) => Ok(reload_removed("keys", &path, "so Omarchy's own bindings are back", deadline)),
            Self::Done(result) => result,
        }
    }
}

pub(crate) fn release_file_only() -> PendingRelease {
    let step = || -> Result<PendingRelease, String> {
        let path = bindings_path()?;
        let Some(snap) = read_versioned(&path)? else { return Ok(PendingRelease::Done(Ok(KEYS_SKIPPED.into()))); };
        let Some(without) = without_block(&snap.text)? else {
            return Ok(PendingRelease::Done(Ok(format!("keys: nothing to undo, no flea --default block in {}", shown_path(&path)))));
        };
        replace_file_versioned(&path, &snap.version, &without, Some(snap.mode)).map_err(VersionError::into_message)?;
        Ok(PendingRelease::Reload(path))
    };
    match step() { Ok(pending) => pending, Err(err) => PendingRelease::Done(Err(err)) }
}

#[allow(dead_code)]
pub fn release() -> Result<String, String> { release_before(Instant::now() + HYPRCTL_DEFAULT_BUDGET) }

pub fn release_before(deadline: Instant) -> Result<String, String> { release_file_only().finish(deadline) }

// flea --picker's half: Omarchy tags xdg-desktop-portal-gtk's windows "+floating-window" because
// prompts belong in the floating treatment, and its own tag rules then float, centre and size them.
// A chooser is that same kind of window, so this asks for the same tag rather than inventing a size.
#[allow(dead_code)]
pub fn float_claim() -> Result<String, String> { float_claim_before(Instant::now() + HYPRCTL_DEFAULT_BUDGET) }

pub fn float_claim_before(deadline: Instant) -> Result<String, String> {
    let check_dl = check_deadline(deadline);
    let path = bindings_path()?;
    let Some(snap) = read_versioned(&path)? else { return Ok(WINDOW_SKIPPED.into()); };
    if begin_at(&snap.text, FLOAT_BEGIN).is_some() {
        return Ok(format!("window: already floating, the flea --picker block is in {}", shown_path(&path)));
    }
    let claimed = appended(&snap.text, &float_block());
    check_bindings_size(&path, &claimed)?;
    ensure_reversible_window(deadline)?;
    check_preexisting_errors(check_dl)?;
    ensure_reversible_window(deadline)?;
    let published = replace_file_versioned(&path, &snap.version, &claimed, Some(snap.mode))
        .map_err(VersionError::into_message)?;
    let guard = WriteGuard { path: &path, prior: &snap, published: &published, claimed: &claimed };
    if reload_and_verify(&guard, check_dl, deadline)? {
        Ok(format!("window: the picker takes Omarchy's floating treatment; block appended to {} and reloaded", shown_path(&path)))
    } else {
        Ok(format!("window: the picker takes Omarchy's floating treatment; block appended to {}. Hyprland could not be reached, so run hyprctl reload inside the session.", shown_path(&path)))
    }
}

#[allow(dead_code)]
pub fn float_release() -> Result<String, String> { float_release_before(Instant::now() + HYPRCTL_DEFAULT_BUDGET) }

pub fn float_release_before(deadline: Instant) -> Result<String, String> {
    let path = bindings_path()?;
    let Some(snap) = read_versioned(&path)? else { return Ok(WINDOW_SKIPPED.into()); };
    let Some(without) = cut(&snap.text, FLOAT_BEGIN, FLOAT_END)? else {
        return Ok(format!("window: nothing to undo, no flea --picker block in {}", shown_path(&path)));
    };
    replace_file_versioned(&path, &snap.version, &without, Some(snap.mode)).map_err(VersionError::into_message)?;
    Ok(reload_removed("window", &path, "so the picker tiles like any other window", deadline))
}

fn check_bindings_size(path: &Path, proposed: &str) -> Result<(), String> {
    if proposed.len() as u64 > LOADER_MAX_BYTES {
        return Err(format!("{} would exceed the 1 MiB ({LOADER_MAX_BYTES}-byte) bindings.lua size limit, so nothing was changed.", shown_path(path)));
    }
    Ok(())
}

fn reload_removed(prefix: &str, path: &Path, ok_tail: &str, deadline: Instant) -> String {
    match run_hyprctl("reload", false, deadline) {
        Hyprctl::Ok(_) => format!("{prefix}: block removed from {} and reloaded, {ok_tail}", shown_path(path)),
        Hyprctl::TimedOut => format!("{prefix}: block removed from {}. Hyprland reload timed out, so run hyprctl reload inside the session.", shown_path(path)),
        Hyprctl::Unavailable | Hyprctl::Inconclusive => format!("{prefix}: block removed from {}. Hyprland could not be reached, so run hyprctl reload inside the session.", shown_path(path)),
    }
}

pub fn float_block() -> String {
    format!("\n{}\no.window(\"{}\", {{ tag = \"+floating-window\" }})\n{}\n", FLOAT_BEGIN, PICKER_APP_ID, FLOAT_END)
}

fn bindings_path() -> Result<PathBuf, String> { Ok(config_home()?.join("hypr/bindings.lua")) }

#[cfg(test)]
fn read(path: &Path) -> Result<Option<String>, String> { read_versioned(path).map(|opt| opt.map(|snap| snap.text)) }

fn read_versioned(path: &Path) -> Result<Option<BindingsSnapshot>, String> {
    let read_result = match read_text_versioned(path, LOADER_MAX_BYTES) {
        Ok((text, mode, version)) if omarchy_bindings(&text) => return Ok(Some(BindingsSnapshot { text, mode, version })),
        Err(error) if !matches!(&error, ReadTextError::Io(e) if e.kind() == ErrorKind::NotFound) => return Err(bindings_error(path, error)),
        result => result,
    };
    // A missing or empty bindings file can still belong to an Omarchy session.
    let loader = path.with_file_name("hyprland.lua");
    match read_regular_text(&loader, LOADER_MAX_BYTES) {
        Ok(Some(config)) if omarchy_loader(&config) => read_result
            .map(|(text, mode, version)| Some(BindingsSnapshot { text, mode, version }))
            .map_err(|error| bindings_error(path, error)),
        Ok(_) => Ok(None),
        Err(error) => Err(format!("{} could not be read: {}", shown_path(&loader), error)),
    }
}

fn bindings_error(path: &Path, error: ReadTextError) -> String {
    let detail = match &error {
        ReadTextError::Io(e) if e.kind() == ErrorKind::InvalidInput && fs::metadata(path).is_ok_and(|m| m.is_dir()) => "item is a folder".to_string(),
        _ => error.message(),
    };
    format!("{} could not be read: {}. Omarchy keeps the key bindings there.", shown_path(path), detail)
}

// Sample input: `-- o.rebind("SUPER + F", "Files", { launch = "flea" })`.
fn omarchy_bindings(text: &str) -> bool {
    begin_at(text, BEGIN).is_some() || begin_at(text, FLOAT_BEGIN).is_some() || text.lines().any(|line| {
        let line = line.trim_start();
        let example = line.strip_prefix("--").unwrap_or(line).trim_start();
        ["o.bind(", "o.rebind(", "o.window("].iter().any(|call| example.starts_with(call))
    })
}

// Sample input: `dofile((os.getenv("OMARCHY_PATH") or "/usr/share/omarchy") .. "/default/hypr/bootstrap.lua")`.
fn omarchy_loader(text: &str) -> bool {
    text.lines().map(str::trim_start).any(|line| {
        !line.starts_with("--")
            && (line.starts_with("require") && line.contains("default.hypr.omarchy")
                || line.starts_with("dofile") && line.contains("default/hypr/bootstrap.lua"))
    })
}

// A config error that was there before this change, so the change was not made.
fn already_broken(errors: &str) -> String {
    format!("Hyprland already reports a config error, so nothing was changed. Fix it first: {}", errors)
}

// A config error this change caused, so the block was taken out again.
fn block_broke(errors: &str) -> String {
    format!("The new block caused a Hyprland config error, so it was removed. Hyprland said: {}", errors)
}

// o.rebind exists from Omarchy 4.5; 4.0 gets its unbind then bind, inside do so the local shadows nothing after it.
pub fn block() -> String {
    let mut out = format!("\n{}\ndo\n", BEGIN);
    out.push_str("  local rebind = o.rebind or function(keys, ...) hl.unbind(keys) o.bind(keys, ...) end\n");
    for (key, description, command) in BINDS {
        out.push_str(&format!("  rebind(\"{}\", \"{}\", {{ launch = '{}' }})\n", key, description, command));
    }
    out.push_str("end\n");
    out.push_str(END);
    out.push('\n');
    out
}

// An earlier Flea's block is replaced where it stands, so lines the user put after it keep their order.
pub fn claimed(text: &str) -> Result<Option<(String, &'static str)>, String> {
    match span(text, BEGIN, END)? {
        Some((start, end)) if text[start..end].trim_end_matches('\n') == block().trim_matches('\n') => Ok(None),
        Some((start, end)) => Ok(Some((format!("{}{}{}", &text[..start], &block()[1..], &text[end..]), "updated in"))),
        None => Ok(Some((with_block(text), "appended to"))),
    }
}

// The marker counts only at the start of a line, so a comment that quotes it is not a block.
fn begin_at(text: &str, begin: &str) -> Option<usize> {
    text.match_indices(begin).map(|(i, _)| i).find(|&i| i == 0 || text.as_bytes()[i - 1] == b'\n')
}

pub fn with_block(text: &str) -> String { appended(text, &block()) }

fn appended(text: &str, block: &str) -> String {
    let mut out = text.to_string();
    if !out.is_empty() && !out.ends_with('\n') { out.push('\n'); }
    out.push_str(block);
    out
}

// Removes the block and the blank line with_block put in front of it; Err names a begin marker with no end.
pub fn without_block(text: &str) -> Result<Option<String>, String> { cut(text, BEGIN, END) }

fn cut(text: &str, begin: &str, end_marker: &str) -> Result<Option<String>, String> {
    let Some((mut start, end)) = span(text, begin, end_marker)? else { return Ok(None); };
    let bytes = text.as_bytes();
    if start >= 1 && bytes[start - 1] == b'\n' && (start == 1 || bytes[start - 2] == b'\n') { start -= 1; }
    Ok(Some(format!("{}{}", &text[..start], &text[end..])))
}

// The block from its begin marker through the end marker's line break; Err names a begin marker with no end.
fn span(text: &str, begin: &str, end_marker: &str) -> Result<Option<(usize, usize)>, String> {
    let Some(start) = begin_at(text, begin) else { return Ok(None); };
    let Some(end_offset) = text[start..].find(end_marker) else {
        return Err(format!("the begin marker \"{}\" has no end marker, so remove the block by hand", begin));
    };
    let mut end = start + end_offset + end_marker.len();
    if text[end..].starts_with('\n') { end += 1; }
    Ok(Some((start, end)))
}

// One record per binding, blank-line separated, as hyprctl binds prints it:
//   bindd
//   	modmask: 65
//   	key: F
//   	description: File manager
// Returns the description on each chord in BINDS, in that order; None is a chord nothing is bound to.
pub fn descriptions(binds: &str) -> [Option<String>; 2] {
    let mut found: [Option<String>; 2] = [None, None];
    for record in binds.split("\n\n") {
        let field = |name: &str| record.lines().find_map(|l| l.trim().strip_prefix(name).map(|v| v.trim().to_string()));
        if field("key:").as_deref() != Some("F") { continue; }
        let Some(mask) = field("modmask:").and_then(|m| m.parse::<u32>().ok()) else { continue; };
        for (slot, wanted) in MODMASKS.iter().enumerate() {
            if mask == *wanted && found[slot].is_none() { found[slot] = Some(field("description:").unwrap_or_default()); }
        }
    }
    found
}

enum Hyprctl { Ok(String), Unavailable, TimedOut, Inconclusive }

fn check_deadline(deadline: Instant) -> Instant { deadline.checked_sub(HYPRCTL_CLEANUP_MARGIN).unwrap_or(deadline) }

fn ensure_reversible_window(deadline: Instant) -> Result<(), String> {
    if deadline.saturating_duration_since(Instant::now()) < MIN_REVERSIBLE_WINDOW {
        return Err("Hyprland bindings were not edited because too little time remained to verify and roll back the change.".into());
    }
    Ok(())
}

fn bound_text(text: &str, max: usize) -> Cow<'_, str> { crate::claims::bound_utf8(text, max) }

fn bound_error(errors: &str) -> Cow<'_, str> { bound_text(errors, HYPRCTL_ERROR_DISPLAY_MAX) }

fn check_preexisting_errors(deadline: Instant) -> Result<(), String> {
    match run_hyprctl("configerrors", true, deadline) {
        Hyprctl::Ok(out) if !out.trim().is_empty() => Err(already_broken(&bound_error(out.trim()))),
        Hyprctl::Ok(_) | Hyprctl::Unavailable => Ok(()),
        Hyprctl::TimedOut => Err("Hyprland configerrors timed out before editing bindings.lua, so nothing was changed.".into()),
        Hyprctl::Inconclusive => Err("Hyprland configerrors could not be read before editing bindings.lua, so nothing was changed.".into()),
    }
}

fn restore_bindings(guard: &WriteGuard<'_>, deadline: Instant, cause: &str, removed_msg: String, detail: Option<&str>) -> Result<bool, String> {
    restore_bindings_with(guard, deadline, cause, removed_msg, detail, |dl| run_hyprctl("reload", false, dl))
}

fn restore_bindings_with(
    guard: &WriteGuard<'_>,
    deadline: Instant,
    cause: &str,
    removed_msg: String,
    detail: Option<&str>,
    reload: impl FnOnce(Instant) -> Hyprctl,
) -> Result<bool, String> {
    let suffix = detail.map(|d| format!(" Hyprland said: {d}")).unwrap_or_default();
    let shown = shown_path(guard.path);
    let conflict = || format!("{cause}, and {shown} was modified concurrently, so it was left untouched.{suffix}");
    match read_text_versioned(guard.path, LOADER_MAX_BYTES) {
        Ok((live_text, _, live_ver)) if live_ver == *guard.published && live_text == guard.claimed => {}
        Ok(_) => return Err(conflict()),
        Err(ReadTextError::Io(e)) if e.kind() == ErrorKind::NotFound => return Err(conflict()),
        Err(err) => return Err(format!("{cause}, and {shown} could not be verified ({}), so it was left untouched.{suffix}", err.message())),
    }
    match replace_file_versioned(guard.path, guard.published, &guard.prior.text, Some(guard.prior.mode)) {
        Ok(_) => Err(match reload(deadline) {
            Hyprctl::Ok(_) => removed_msg,
            Hyprctl::TimedOut => format!("{removed_msg} Hyprland reload timed out after restoring bindings.lua, so run hyprctl reload inside the session."),
            Hyprctl::Unavailable | Hyprctl::Inconclusive => format!("{removed_msg} Hyprland could not be reached after restoring bindings.lua, so run hyprctl reload inside the session."),
        }),
        Err(err) if err.is_conflict() => Err(conflict()),
        Err(err) => Err(format!("{cause}, and {shown} could not be restored ({}), so it was left untouched.{suffix}", err.into_message())),
    }
}

// Returns Ok(true) when reloaded cleanly, Ok(false) when Hyprland could not be reached, or restores and returns Err.
fn reload_and_verify(guard: &WriteGuard<'_>, check_dl: Instant, deadline: Instant) -> Result<bool, String> {
    match run_hyprctl("reload", false, check_dl) {
        Hyprctl::Unavailable => return Ok(false),
        Hyprctl::TimedOut => return restore_bindings(guard, deadline, "Hyprland reload timed out", "Hyprland reload timed out, so the new block was removed.".into(), None),
        Hyprctl::Inconclusive => return restore_bindings(guard, deadline, "Hyprland reload output could not be read", "Hyprland reload output could not be read, so the new block was removed.".into(), None),
        Hyprctl::Ok(_) => {}
    }
    match run_hyprctl("configerrors", true, check_dl) {
        Hyprctl::Ok(out) if out.trim().is_empty() => Ok(true),
        Hyprctl::Ok(out) => {
            let err = bound_error(out.trim());
            restore_bindings(guard, deadline, "The new block caused a Hyprland config error", block_broke(&err), Some(&err))
        }
        Hyprctl::TimedOut => restore_bindings(guard, deadline, "Hyprland configerrors timed out after reload", "Hyprland configerrors timed out after reload, so the new block was removed.".into(), None),
        Hyprctl::Unavailable | Hyprctl::Inconclusive => restore_bindings(guard, deadline, "Hyprland configerrors could not confirm a clean reload", "Hyprland configerrors could not confirm a clean reload, so the new block was removed.".into(), None),
    }
}

fn current_descriptions_before(deadline: Instant) -> Option<[Option<String>; 2]> {
    match run_hyprctl("binds", true, deadline) { Hyprctl::Ok(out) => Some(descriptions(&out)), _ => None }
}

fn were_line(before: Option<[Option<String>; 2]>) -> String {
    let Some(before) = before else {
        return "what they ran before could not be read because hyprctl is not reachable from here".to_string();
    };
    let name = |d: &Option<String>| d.as_deref().map(|s| format!("\"{}\"", bound_text(s, HYPRCTL_DESC_DISPLAY_MAX))).unwrap_or_else(|| "nothing".to_string());
    format!("were {} and {}", name(&before[0]), name(&before[1]))
}

fn run_hyprctl(arg: &str, locale: bool, deadline: Instant) -> Hyprctl {
    if Instant::now() >= deadline { return Hyprctl::TimedOut; }
    let mut cmd = if locale { crate::backend::locale::command("hyprctl") } else { Command::new("hyprctl") };
    let Ok(child) = cmd.arg(arg).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).process_group(0).spawn() else {
        return Hyprctl::Unavailable;
    };
    match flea::child_output::capture(child, deadline, HYPRCTL_OUTPUT_MAX, &mut [0; 4096]) {
        Ok((stdout, status)) if status.success() => Hyprctl::Ok(String::from_utf8_lossy(&stdout).into_owned()),
        Ok(_) => Hyprctl::Unavailable,
        Err(err) if err.kind() == ErrorKind::TimedOut => Hyprctl::TimedOut,
        Err(_) => Hyprctl::Inconclusive,
    }
}

#[cfg(test)]
#[path = "hyprkeys_tests.rs"]
mod tests;
