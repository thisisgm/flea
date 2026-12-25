// The backend reads the clipboard image and saves it as a named file without sending bytes over JSON.
use crate::backend::menu_actions::Selected;
use crate::backend::opsreq::destdir::{dest_or_later, held_dest, spelled, DestDir, Later};
use crate::backend::opsreq::{op_err, OpMsg};
use crate::backend::proto::{error_line, error_line_with_code};
use crate::backend::undo::{Entry, Step, PASTE_OP};
use crate::clip::x11::PngReadError;
use crate::error::FleaError;
use crate::json::escape;
use crate::jsondoc::{self, Json};
use flea::bytename::ExactText as _;
use flea::ui_logic_file_clipboard::image_hash;
use std::ffi::{OsStr, OsString};
use std::io::{self, Write};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::Stdio;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

#[path = "pasteimage_landing.rs"]
mod landing;

// The code an empty clipboard answers with; the UI shows Menu.EMPTY_CLIPBOARD for it, so the sentence has one copy.
const EMPTY_CODE: &str = "emptyclipboard";
// What a client that ignores the code reads; the UI never shows it.
const EMPTY_MSG: &str = "the clipboard holds no image";
const CHANGED_MSG: &str = "the clipboard image changed before it was pasted";
const WAYLAND_TOOL: &str = "wl-paste";
const X11_TOOL: &str = "xclip";
const WAYLAND_PACKAGE: &str = "wl-clipboard";
// A clipboard image bigger than this is refused rather than buffered, so it is headroom and not a limit anyone reaches.
const IMAGE_MAX_BYTES: usize = 256 * 1024 * 1024;
// A clipboard owner that never answers must not hold the paste thread indefinitely.
const PASTE_TIMEOUT: Duration = Duration::from_secs(30);
// One pipe read, so a huge image crosses the cap in bounded steps rather than one allocation.
const PASTE_READ_CHUNK: usize = 65536;
// The suffixes unique() tries past the leaf: stem (2) through stem (999), so a second paste in the same second lands beside the first.
const PASTE_UNIQUE_END: u32 = 1000;

// The folder that takes the image, the name it takes, and the hash of the one image that may be written.
pub struct Ask {
    dest: String,
    name: String,
    held: Result<Option<(u64, u64)>, FleaError>,
    sha256: Option<String>,
}

impl Ask {
    pub(crate) fn dest(&self) -> &str {
        &self.dest
    }
    // Sample input: {"c":"pasteimage","dest":"/home/gm/Pictures","name":"Pasted image 2026-09-23 at 10.14.32.png"}
    pub fn parse(line: &str) -> Ask {
        let doc = jsondoc::parse(line).unwrap_or(Json::Null);
        let text = |key| doc.get(key).and_then(Json::as_str).unwrap_or_default();
        Ask {
            dest: text("dest").to_string(),
            name: text("name").to_string(),
            held: held_dest(&doc).map_err(|why| op_err("pasteimage", text("dest"), why)),
            sha256: doc.get("sha256").and_then(Json::as_str).map(str::to_string),
        }
    }
}

pub fn start(out: &mut impl Write, ops: &mut super::opsdispatch::Ops, ask: Ask) {
    start_with(out, ops, ask, read_now);
}
#[cfg(test)]
pub(crate) fn start_with_for_test(
    out: &mut impl Write,
    ops: &mut super::opsdispatch::Ops,
    ask: Ask,
    read: impl FnOnce() -> Result<Vec<u8>, String> + Send + 'static,
) {
    start_with(out, ops, ask, read);
}

// Reads the PNG offered now only to name it, beside the loop as the paste itself does.
pub fn request_hash(replies: Sender<OpMsg>, id: usize) {
    std::thread::spawn(move || {
        let line = hash_line(id, read_now());
        let _ = replies.send(OpMsg::Meta { line });
    });
}

// Sample output: {"t":"clip","op":"image","id":7,"ok":true,"sha256":"ba78..."}, with an empty sha256 where no PNG is offered.
fn hash_line(id: usize, read: Result<Vec<u8>, String>) -> String {
    let answer = match read {
        Ok(png) if png.is_empty() => r#""ok":true,"sha256":"""#.to_string(),
        Ok(png) => format!(r#""ok":true,"sha256":"{}""#, image_hash(&png)),
        Err(error) => format!(r#""ok":false,"error":"{}""#, escape(&error)),
    };
    format!(r#"{{"t":"clip","op":"image","id":{id},{answer}}}"#)
}

fn read_now() -> Result<Vec<u8>, String> {
    read_clipboard(
        std::env::var_os("WAYLAND_DISPLAY").as_deref(),
        std::env::var_os("DISPLAY").as_deref(),
        std::env::var_os("PATH").as_deref(),
        PASTE_TIMEOUT,
        || crate::clip::x11::read_png(IMAGE_MAX_BYTES, PASTE_TIMEOUT),
    )
}

fn start_with(
    out: &mut impl Write,
    ops: &mut super::opsdispatch::Ops,
    ask: Ask,
    read: impl FnOnce() -> Result<Vec<u8>, String> + Send + 'static,
) {
    let (dest, name) = (ask.dest.as_str(), ask.name.as_str());
    let checked = match &ask.held {
        Ok(held) => dest_or_later(dest, *held).map_err(|e| error_line(&e)),
        Err(malformed) => Err(error_line(malformed)),
    };
    let (dest_path, later) = match checked {
        Ok(d) => d,
        Err(line) => {
            writeln!(out, "{line}").ok();
            out.flush().ok();
            return;
        }
    };
    // The loop checks the name's shape only; unique() stats the destination, so it runs on the paste thread.
    if !quick_name_ok(name) {
        let e = op_err(
            "pasteimage",
            name,
            "a name cannot be empty, . or .., or contain /.",
        );
        writeln!(out, "{}", error_line(&e)).ok();
        out.flush().ok();
        return;
    };
    let tx = ops.tx.clone();
    let held = ask.held.as_ref().map_or(None, |held| *held);
    let shown = held.map(|held| Selected::opened(dest, held));
    std::thread::spawn(move || {
        if let Some(Err(e)) = later.map(Later::check) {
            let (line, entry) = (error_line(&e), None);
            let _ = tx.send(OpMsg::Pasted { line, entry });
            return;
        }
        let own = |png: Vec<u8>| match &ask.sha256 {
            // The clipboard is read after the paste was asked for, so it may hold a newer image by now.
            Some(hash) if !png.is_empty() && image_hash(&png) != *hash => {
                Err(CHANGED_MSG.to_string())
            }
            _ => Ok(png),
        };
        let (line, entry) =
            execute_with_reader(&dest_path, shown, &ask.name, || read().and_then(own));
        let _ = tx.send(OpMsg::Pasted { line, entry });
    });
}

// The reply lands on the loop: the entry journals beside the made line, so z undoes the file.
pub fn land(
    out: &mut impl Write,
    ops: &mut super::opsdispatch::Ops,
    line: String,
    entry: Option<Entry>,
) {
    if let Some(entry) = entry {
        ops.journal.push(entry);
    }
    writeln!(out, "{}", line).ok();
}

// The shape check with no path call, so the loop never waits on a destination.
fn quick_name_ok(name: &str) -> bool {
    !(name.is_empty() || name == "." || name == ".." || name.contains('/') || name.contains('\0'))
}

// The name the file takes: as given, FAT-sanitized on a FAT destination, made unique by a " (n)" suffix; None is a name no file can take.
fn valid_name(name: &str, dest: &Path) -> Option<String> {
    if !quick_name_ok(name) {
        return None;
    }
    let mut leaf = name.to_string();
    if super::fatnames::on_fat(dest) && super::fatnames::needs_rename(&leaf) {
        leaf = super::fatnames::sanitize(&leaf);
    }
    Some(unique(dest, &leaf))
}

// The first free name: the leaf, then "stem (n).ext", so a second paste in the same second lands beside the first.
fn unique(dest: &Path, leaf: &str) -> String {
    if dest.join(leaf).symlink_metadata().is_err() {
        return leaf.to_string();
    }
    let (stem, ext) = match leaf.rfind('.') {
        Some(at) => (&leaf[..at], &leaf[at..]),
        None => (leaf, ""),
    };
    for n in 2..PASTE_UNIQUE_END {
        let next = format!("{} ({}){}", stem, n, ext);
        if dest.join(&next).symlink_metadata().is_err() {
            return next;
        }
    }
    leaf.to_string()
}

#[cfg(test)]
fn execute(dest: &Path, name: &str, argv: &[String]) -> (String, Option<Entry>) {
    execute_with_reader(dest, None, name, || read_paste(argv, PASTE_TIMEOUT))
}

// The clipboard answers before the free name is chosen and the no-replace rename publishes the file.
pub(super) fn execute_with_reader(
    dest: &Path,
    shown: Option<Selected>,
    name: &str,
    read_bytes: impl FnOnce() -> Result<Vec<u8>, String>,
) -> (String, Option<Entry>) {
    let fail = |msg: &str| (error_line(&op_err("pasteimage", name, msg)), None);
    if !quick_name_ok(name) {
        return fail("a name cannot be empty, . or .., or contain /.");
    }
    let bytes = match read_bytes() {
        Ok(bytes) if !bytes.is_empty() => bytes,
        Ok(_) => {
            return (
                error_line_with_code(&op_err("pasteimage", name, EMPTY_MSG), EMPTY_CODE),
                None,
            )
        }
        Err(e) => return fail(&e),
    };
    // The read can take the whole timeout, so the shown folder is opened only now, and every step below goes through it.
    let folder = match shown.map(DestDir::open).transpose() {
        Ok(folder) => folder,
        Err(gone) => return fail(gone),
    };
    if let Some(Err(gone)) = folder.as_ref().map(DestDir::stands) {
        return fail(gone);
    }
    let dest = folder.as_ref().map_or(dest, DestDir::at);
    let Some(leaf) = valid_name(name, dest) else {
        return fail("a name cannot be empty, . or .., or contain /.");
    };
    let (target, identity, left) = match landing::place(dest, &leaf, &bytes) {
        Ok(landed) => landed,
        Err(msg) => return fail(&msg),
    };
    let path = spelled(&target).into_owned();
    let line = super::opsreq::made_note_line(&path.exact_text(), left.as_deref());
    (
        line,
        Some(Entry {
            op: PASTE_OP.to_string(),
            steps: vec![Step::MadeFile { path, identity }],
        }),
    )
}

fn read_clipboard(
    wayland: Option<&OsStr>,
    x11: Option<&OsStr>,
    path: Option<&OsStr>,
    timeout: Duration,
    native_x11: impl FnOnce() -> Result<Vec<u8>, PngReadError>,
) -> Result<Vec<u8>, String> {
    let find = |name| flea::runtime_program::find_in(OsStr::new(name), path);
    let wayland = wayland.is_some_and(|display| !display.is_empty());
    let x11 = x11.is_some_and(|display| !display.is_empty());
    if wayland {
        if let Some(program) = find(WAYLAND_TOOL) {
            let bytes = read_paste(
                &[
                    program.into_os_string(),
                    "--type".into(),
                    "image/png".into(),
                ],
                timeout,
            )?;
            if !bytes.is_empty() || !x11 {
                return Ok(bytes);
            }
        } else if !x11 {
            return Err(missing_tool(WAYLAND_PACKAGE));
        }
    }
    if x11 {
        let xclip = || {
            find(X11_TOOL).map(|program| {
                let mut argv = vec![program.into_os_string()];
                argv.extend(
                    ["-selection", "clipboard", "-t", "image/png", "-o"].map(OsString::from),
                );
                read_paste(&argv, timeout)
            })
        };
        if wayland {
            return xclip().unwrap_or_else(|| native_x11().map_err(PngReadError::into_message));
        }
        return match native_x11() {
            Ok(bytes) => Ok(bytes),
            Err(PngReadError::Unavailable(message)) => xclip().unwrap_or(Err(message)),
            Err(error) => Err(error.into_message()),
        };
    }
    Err("no Wayland or X11 display is available for pasting an image".into())
}

fn missing_tool(package: &str) -> String {
    format!("nothing on this system could paste an image; {package} is not installed")
}

// The clipboard's PNG bytes, or why there are none. The worker drains the pipe before waiting for exit.
fn read_paste(argv: &[impl AsRef<OsStr>], timeout: Duration) -> Result<Vec<u8>, String> {
    // Sample input: ["wl-paste", "--type", "image/png"] separates the executable from its options.
    let Some((program, args)) = argv.split_first() else {
        return Err("the clipboard could not be read".into());
    };
    let deadline = Instant::now() + timeout;
    let child = crate::backend::locale::command(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                let package = match Path::new(program.as_ref())
                    .file_name()
                    .and_then(OsStr::to_str)
                {
                    Some(X11_TOOL) => X11_TOOL,
                    _ => WAYLAND_PACKAGE,
                };
                missing_tool(package)
            } else {
                format!("the clipboard could not be read: {}", io_message(&e))
            }
        })?;
    let (bytes, status) =
        flea::child_output::capture(child, deadline, IMAGE_MAX_BYTES, &mut [0; PASTE_READ_CHUNK])
            .map_err(|e| match e.kind() {
            io::ErrorKind::InvalidData => "the clipboard image is too large to paste".into(),
            io::ErrorKind::TimedOut => "the clipboard did not answer".into(),
            _ => format!("the clipboard could not be read: {}", io_message(&e)),
        })?;
    // A tool that exits non-zero holds no image, which reads as the empty clipboard.
    Ok(if status.success() { bytes } else { Vec::new() })
}

fn io_message(e: &std::io::Error) -> String {
    e.to_string()
}

#[cfg(test)]
#[path = "pasteimage_tests.rs"]
mod paste_tests;

#[cfg(test)]
#[path = "pasteimage_stage_tests.rs"]
mod stage_tests;

#[cfg(test)]
#[path = "pasteimage_undo_tests.rs"]
mod undo_tests;

#[cfg(test)]
#[path = "pasteimage_helper_tests.rs"]
mod helper_tests;

#[cfg(test)]
#[path = "pasteimage_changed_tests.rs"]
mod changed_tests;
