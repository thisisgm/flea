//! The clipboard: files cut or copied to and from other programs, and pasted pictures.
use super::platform::{Os, Platform};
use super::transfer::unique;
use super::undo::Step;
use super::wire::{error_line, number, quoted, text};
use crate::json::escape;
use crate::jsondoc::Json;
use crate::ui_logic_file_clipboard::image_hash;
use std::collections::HashSet;
use std::io::Write;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

pub fn get() -> String {
    let (kind, paths) = match Os::clip_files() {
        Some((cut, paths)) if !paths.is_empty() => (if cut { "cut" } else { "copy" }, paths),
        _ => ("none", Vec::new()),
    };
    let paths = quoted(paths.iter().map(|path| Os::to_wire(path)));
    format!(
        r#"{{"t":"clip","op":"get","ok":true,"clip":"{kind}","paths":[{paths}],"token":"","skipped":0}}"#
    )
}

pub fn set(doc: &Json) -> String {
    let cut = text(doc, "op") == Some("cut");
    match Os::set_clip_files(cut, &super::actions::paths(doc)) {
        Ok(()) => {
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.as_millis());
            format!(r#"{{"t":"clip","op":"set","ok":true,"token":"native-{now}"}}"#)
        }
        Err(error) => format!(
            r#"{{"t":"clip","op":"set","ok":false,"error":"{}"}}"#,
            escape(&error)
        ),
    }
}

pub fn clear() -> &'static str {
    Os::clear_clip();
    r#"{"t":"clip","op":"clear","ok":true,"cleared":true}"#
}

pub fn image(doc: &Json) -> String {
    let id = number(doc, "id").unwrap_or(0);
    let hash = |png: Vec<u8>| {
        if png.is_empty() {
            String::new()
        } else {
            image_hash(&png).to_string()
        }
    };
    match Os::clip_image() {
        Ok(png) => format!(
            r#"{{"t":"clip","op":"image","id":{id},"ok":true,"sha256":"{}"}}"#,
            hash(png)
        ),
        Err(error) => format!(
            r#"{{"t":"clip","op":"image","id":{id},"ok":false,"error":"{}"}}"#,
            escape(&error)
        ),
    }
}

pub fn paste_image(dest: Option<&Path>, name: &str, expected: &str) -> (String, Option<Step>) {
    match paste(dest, name, expected) {
        Ok((line, step)) => (line, step),
        Err(error) => (error_line("pasteimage", name, &error), None),
    }
}

fn paste(
    dest: Option<&Path>,
    name: &str,
    expected: &str,
) -> Result<(String, Option<Step>), String> {
    let dest = dest
        .filter(|dest| dest.is_dir())
        .ok_or("Destination folder does not exist.")?;
    if !Os::valid_leaf(name) {
        return Err("Invalid filename for pasted image.".into());
    }
    let png = Os::clip_image()?;
    if png.is_empty() {
        let line = format!(
            r#"{{"t":"error","where":"pasteimage","path":"{}","msg":"the clipboard holds no image","mode":0,"code":"emptyclipboard"}}"#,
            escape(name)
        );
        return Ok((line, None));
    }
    if !expected.is_empty() && image_hash(&png) != expected {
        return Err("the clipboard image changed before it was pasted".into());
    }
    let mut target = dest.join(name);
    if target.symlink_metadata().is_ok() {
        let next = |stem: &str, n: usize| format!("{stem} ({})", n + 1);
        target = unique(dest, Path::new(name), &HashSet::new(), next)
            .ok_or("No free name for the image.")?;
    }
    let written = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&target)
        .and_then(|mut file| {
            file.write_all(&png).inspect_err(|_| {
                let _ = std::fs::remove_file(&target);
            })
        });
    written.map_err(|e| format!("Could not write {}: {e}", target.display()))?;
    let line = format!(
        r#"{{"t":"made","ok":true,"path":"{}"}}"#,
        escape(&Os::to_wire(&target))
    );
    Ok((line, Some(Step::Created { path: target })))
}
