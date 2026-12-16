// The Hyprland config Flea writes: the two Omarchy file-manager keys for flea --default, and the
// picker's floating treatment for flea --picker, each one additive block in ~/.config/hypr/bindings.lua.
use crate::error::io_message;
use crate::userfile::{config_home, replace_file};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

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

pub fn claim() -> Result<String, String> {
    let path = bindings_path()?;
    let Some(text) = read(&path)? else {
        return Ok(KEYS_SKIPPED.into());
    };
    let Some((claimed, placed)) = claimed(&text)? else {
        return Ok(format!("keys: already Flea's, the flea --default block is in {}", path.display()));
    };
    if let Some(errors) = configerrors().filter(|e| !e.is_empty()) {
        return Err(already_broken(&errors));
    }
    let were = were_line(current_descriptions());
    replace_file(&path, &claimed)?;
    let keys = format!("{} and {}", BINDS[0].0, BINDS[1].0);
    if !reload() {
        return Ok(format!(
            "keys: {} open Flea, {}; block {} {}. Hyprland could not be reached, so run hyprctl reload inside the session.",
            keys, were, placed, path.display()
        ));
    }
    if let Some(errors) = configerrors().filter(|e| !e.is_empty()) {
        // Never leave a config that does not load: put the file back as it was and reload that.
        replace_file(&path, &text)?;
        reload();
        return Err(block_broke(&errors));
    }
    Ok(format!("keys: {} open Flea, {}; block {} {} and reloaded", keys, were, placed, path.display()))
}

pub fn release() -> Result<String, String> {
    let path = bindings_path()?;
    let Some(text) = read(&path)? else {
        return Ok(KEYS_SKIPPED.into());
    };
    let Some(without) = without_block(&text)? else {
        return Ok(format!("keys: nothing to undo, no flea --default block in {}", path.display()));
    };
    replace_file(&path, &without)?;
    if !reload() {
        return Ok(format!(
            "keys: block removed from {}. Hyprland could not be reached, so run hyprctl reload inside the session.",
            path.display()
        ));
    }
    Ok(format!("keys: block removed from {} and reloaded, so Omarchy's own bindings are back", path.display()))
}

// flea --picker's half: Omarchy tags xdg-desktop-portal-gtk's windows "+floating-window" because
// prompts belong in the floating treatment, and its own tag rules then float, centre and size them.
// A chooser is that same kind of window, so this asks for the same tag rather than inventing a size.
pub fn float_claim() -> Result<String, String> {
    let path = bindings_path()?;
    let Some(text) = read(&path)? else {
        return Ok(WINDOW_SKIPPED.into());
    };
    if begin_at(&text, FLOAT_BEGIN).is_some() {
        return Ok(format!("window: already floating, the flea --picker block is in {}", path.display()));
    }
    if let Some(errors) = configerrors().filter(|e| !e.is_empty()) {
        return Err(already_broken(&errors));
    }
    replace_file(&path, &appended(&text, &float_block()))?;
    if !reload() {
        return Ok(format!(
            "window: the picker takes Omarchy's floating treatment; block appended to {}. Hyprland could not be reached, so run hyprctl reload inside the session.",
            path.display()
        ));
    }
    if let Some(errors) = configerrors().filter(|e| !e.is_empty()) {
        // Never leave a config that does not load: put the file back as it was and reload that.
        replace_file(&path, &text)?;
        reload();
        return Err(block_broke(&errors));
    }
    Ok(format!("window: the picker takes Omarchy's floating treatment; block appended to {} and reloaded", path.display()))
}

pub fn float_release() -> Result<String, String> {
    let path = bindings_path()?;
    let Some(text) = read(&path)? else {
        return Ok(WINDOW_SKIPPED.into());
    };
    let Some(without) = cut(&text, FLOAT_BEGIN, FLOAT_END)? else {
        return Ok(format!("window: nothing to undo, no flea --picker block in {}", path.display()));
    };
    replace_file(&path, &without)?;
    reload();
    Ok(format!("window: block removed from {}, so the picker tiles like any other window", path.display()))
}

pub fn float_block() -> String {
    format!("\n{}\no.window(\"{}\", {{ tag = \"+floating-window\" }})\n{}\n", FLOAT_BEGIN, PICKER_APP_ID, FLOAT_END)
}

fn bindings_path() -> Result<PathBuf, String> {
    Ok(config_home()?.join("hypr/bindings.lua"))
}

fn read(path: &Path) -> Result<Option<String>, String> {
    let text = match fs::read_to_string(path) {
        Ok(text) if omarchy_bindings(&text) => return Ok(Some(text)),
        Err(error) if error.kind() != ErrorKind::NotFound => {
            return Err(bindings_error(path, &error))
        }
        result => result,
    };
    // A missing or empty bindings file can still belong to an Omarchy session.
    let loader = path.with_file_name("hyprland.lua");
    match flea::userfile::read_text(&loader, LOADER_MAX_BYTES) {
        Ok(config) if omarchy_loader(&config) => {
            text.map(Some).map_err(|error| bindings_error(path, &error))
        }
        Ok(_) => Ok(None),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!(
            "{} could not be read: {}",
            loader.display(),
            io_message(&error)
        )),
    }
}

fn bindings_error(path: &Path, error: &std::io::Error) -> String {
    format!(
        "{} could not be read: {}. Omarchy keeps the key bindings there.",
        path.display(),
        io_message(error)
    )
}

// Sample input: `-- o.rebind("SUPER + F", "Files", { launch = "flea" })`.
fn omarchy_bindings(text: &str) -> bool {
    begin_at(text, BEGIN).is_some()
        || begin_at(text, FLOAT_BEGIN).is_some()
        || text.lines().any(|line| {
            let line = line.trim_start();
            let example = line.strip_prefix("--").unwrap_or(line).trim_start();
            ["o.bind(", "o.rebind(", "o.window("]
                .iter()
                .any(|call| example.starts_with(call))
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

pub fn with_block(text: &str) -> String {
    appended(text, &block())
}

fn appended(text: &str, block: &str) -> String {
    let mut out = text.to_string();
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(block);
    out
}

// Removes the block and the blank line with_block put in front of it; Err names a begin marker with no end.
pub fn without_block(text: &str) -> Result<Option<String>, String> {
    cut(text, BEGIN, END)
}

fn cut(text: &str, begin: &str, end_marker: &str) -> Result<Option<String>, String> {
    let Some((mut start, end)) = span(text, begin, end_marker)? else {
        return Ok(None);
    };
    let bytes = text.as_bytes();
    let after_blank_line = start >= 1 && bytes[start - 1] == b'\n' && (start == 1 || bytes[start - 2] == b'\n');
    if after_blank_line {
        start -= 1;
    }
    Ok(Some(format!("{}{}", &text[..start], &text[end..])))
}

// The block from its begin marker through the end marker's line break; Err names a begin marker with no end.
fn span(text: &str, begin: &str, end_marker: &str) -> Result<Option<(usize, usize)>, String> {
    let Some(start) = begin_at(text, begin) else {
        return Ok(None);
    };
    let Some(end_offset) = text[start..].find(end_marker) else {
        return Err(format!("the begin marker \"{}\" has no end marker, so remove the block by hand", begin));
    };
    let mut end = start + end_offset + end_marker.len();
    if text[end..].starts_with('\n') {
        end += 1;
    }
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
        if field("key:").as_deref() != Some("F") {
            continue;
        }
        let Some(mask) = field("modmask:").and_then(|m| m.parse::<u32>().ok()) else {
            continue;
        };
        for (slot, wanted) in MODMASKS.iter().enumerate() {
            if mask == *wanted && found[slot].is_none() {
                found[slot] = Some(field("description:").unwrap_or_default());
            }
        }
    }
    found
}

fn current_descriptions() -> Option<[Option<String>; 2]> {
    let out = crate::backend::locale::command("hyprctl").arg("binds").stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    if !out.status.success() {
        return None;
    }
    Some(descriptions(&String::from_utf8_lossy(&out.stdout)))
}

fn were_line(before: Option<[Option<String>; 2]>) -> String {
    let Some(before) = before else {
        return "what they ran before could not be read because hyprctl is not reachable from here".to_string();
    };
    let name = |d: &Option<String>| d.as_deref().map(|s| format!("\"{}\"", s)).unwrap_or_else(|| "nothing".to_string());
    format!("were {} and {}", name(&before[0]), name(&before[1]))
}

fn reload() -> bool {
    Command::new("hyprctl")
        .arg("reload")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

// None when hyprctl cannot be reached, otherwise what configerrors printed, which is empty when the config loads.
fn configerrors() -> Option<String> {
    let out = crate::backend::locale::command("hyprctl").arg("configerrors").stdin(Stdio::null()).stderr(Stdio::null()).output().ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

#[cfg(test)]
#[path = "hyprkeys_tests.rs"]
mod tests;
