//! Permissions, custom actions, printing and links.
use super::platform::{Os, Platform};
use super::undo::Step;
use super::wire::{error_line, number, text, texts};
use crate::json::escape;
use crate::jsondoc::Json;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

const MAX_SCRIPTS: usize = 64;

pub fn paths(doc: &Json) -> Vec<PathBuf> {
    texts(doc, "paths").filter_map(Os::to_native).collect()
}

fn set_mode(path: &str, mode: &str) -> Result<(), String> {
    let path = Os::to_native(path).ok_or("Invalid path.")?;
    let mode = u32::from_str_radix(mode, 8).map_err(|_| "Invalid mode.")?;
    Os::set_mode(&path, mode).map_err(|e| e.to_string())
}

pub fn permissions(doc: &Json) -> String {
    let id = number(doc, "id").unwrap_or(0);
    let op = text(doc, "op").unwrap_or("");
    let path = text(doc, "path").unwrap_or("");
    let fields = match op {
        "close" => Ok(String::new()),
        "inspect" => Os::to_native(path).ok_or_else(|| "Invalid path.".to_string()).and_then(|path| {
            let dir = fs::symlink_metadata(&path).map_err(|_| "Could not inspect item.")?.is_dir();
            let mode = Os::mode(&path).map_err(|e| e.to_string())?;
            Ok(format!(
                r#","path":"{}","directory":{dir},"mode":"{mode:04o}","uid":0,"gid":0,"owner":"{}","group":"","reason":"""#,
                escape(&Os::to_wire(&path)),
                escape(&Os::user_name())
            ))
        }),
        "apply" => {
            let mode = text(doc, "mode").unwrap_or("0644");
            set_mode(path, mode).map(|()| format!(r#","mode":"{}""#, escape(mode)))
        }
        _ => Err("Unknown permissions operation.".into()),
    };
    let (ok, fields) = match fields {
        Ok(fields) => (true, fields),
        Err(error) => (false, format!(r#","error":"{}""#, escape(&error))),
    };
    format!(
        r#"{{"t":"permissions","id":{id},"op":"{}","ok":{ok}{fields}}}"#,
        escape(op)
    )
}

pub fn permissions_batch(doc: &Json) -> String {
    let id = number(doc, "id").unwrap_or(0);
    let results = texts(doc, "paths")
        .zip(texts(doc, "modes"))
        .map(|(path, mode)| set_mode(path, mode));
    let error = results.filter_map(Result::err).next().unwrap_or_default();
    format!(
        r#"{{"t":"permissions","id":{id},"op":"applyMany","ok":{},"mode":"{}","error":"{}"}}"#,
        error.is_empty(),
        escape(texts(doc, "modes").next().unwrap_or("0644")),
        escape(&error)
    )
}

fn scripts_dir() -> Option<PathBuf> {
    Some(
        crate::userfile::config_home()
            .ok()?
            .join("flea")
            .join("scripts"),
    )
}

fn run_action(action: &str, paths: &[PathBuf]) {
    let first = paths.first();
    match action {
        "os:terminal" => {
            let dir = first.map(|path| {
                if path.is_dir() {
                    path
                } else {
                    path.parent().unwrap_or(path)
                }
            });
            Os::terminal(dir.unwrap_or(Path::new(".")));
        }
        "os:reveal" => {
            if let Some(path) = first {
                Os::reveal(path);
            }
        }
        _ => {
            // Only a plain name inside the scripts folder: never a path out of it.
            let name = action.strip_prefix("script:").map(Path::new);
            let name = name.filter(|name| name.file_name() == Some(name.as_os_str()));
            let script = name.zip(scripts_dir()).map(|(name, dir)| dir.join(name));
            if let Some(script) = script.filter(|script| script.is_file() && Os::is_script(script))
            {
                Os::run_script(&script, paths);
            }
        }
    }
}

pub fn custom(doc: &Json) -> String {
    let id = number(doc, "id").unwrap_or(0);
    if text(doc, "op") == Some("run") {
        run_action(text(doc, "action").unwrap_or(""), &paths(doc));
        return format!(
            r#"{{"t":"actions","id":{id},"ok":true,"actions":[],"errors":[],"error":""}}"#
        );
    }
    let mut actions = vec![
        r#"{"id":"os:terminal","name":"Open in Terminal","mode":"terminal","script":false}"#
            .to_string(),
        format!(
            r#"{{"id":"os:reveal","name":"Reveal in {}","mode":"background","script":false}}"#,
            Os::FILE_MANAGER
        ),
    ];
    let scripts = scripts_dir()
        .and_then(|dir| fs::read_dir(dir).ok())
        .into_iter()
        .flatten()
        .flatten();
    let runnable = scripts
        .map(|entry| entry.path())
        .filter(|path| path.is_file() && Os::is_script(path));
    actions.extend(runnable.take(MAX_SCRIPTS).map(|path| {
        format!(
            r#"{{"id":"script:{}","name":"{}","mode":"background","script":true}}"#,
            escape(&path.file_name().unwrap_or_default().to_string_lossy()),
            escape(&path.file_stem().unwrap_or_default().to_string_lossy())
        )
    }));
    format!(
        r#"{{"t":"actions","id":{id},"actions":[{}],"errors":[],"error":""}}"#,
        actions.join(",")
    )
}

pub fn print_options(doc: &Json) -> String {
    let id = number(doc, "id").unwrap_or(0);
    let (printer, destinations, message) =
        match Os::default_printer().filter(|name| !name.is_empty()) {
            Some(name) => {
                let name = escape(&name);
                let one = format!(r#"{{"name":"{name}","default":true}}"#);
                (name, one, "")
            }
            None => (
                String::new(),
                String::new(),
                "No default printer configured.",
            ),
        };
    format!(
        r#"{{"t":"printoptions","id":{id},"ok":true,"destinations":[{destinations}],"printer":"{printer}","printerName":"{printer}","duplex":false,"twoSided":false,"color":true,"grayscale":false,"message":"{message}","setupArgv":[],"err":""}}"#
    )
}

pub fn print(doc: &Json) -> Vec<String> {
    let request = number(doc, "requestId").unwrap_or(0);
    let mut paths = paths(doc);
    if doc.get("paths").is_none() {
        paths.extend(text(doc, "path").and_then(Os::to_native));
    }
    let mut sent = 0usize;
    let mut lines: Vec<String> = Vec::with_capacity(paths.len() + 1);
    for path in &paths {
        let ok = Os::print(path);
        sent += usize::from(ok);
        lines.push(format!(
            r#"{{"t":"printed","id":1,"requestId":{request},"path":"{}","ok":{ok},"message":""}}"#,
            escape(&Os::to_wire(path))
        ));
    }
    lines.push(format!(
        r#"{{"t":"printdone","id":1,"requestId":{request},"ok":{},"sent":{sent},"message":"","err":""}}"#,
        sent == paths.len()
    ));
    lines
}

fn link_one(hard: bool, src: &Path, dst: &Path) -> io::Result<()> {
    if hard {
        fs::hard_link(src, dst)
    } else {
        Os::symlink(src, dst, src.is_dir())
    }
}

pub fn link(op: &str, sources: &[PathBuf], dest: &Path) -> (String, Vec<Step>) {
    let (mut failed, mut skipped, mut steps) = (0usize, 0usize, Vec::new());
    for src in sources {
        let Some(name) = src.file_name() else {
            failed += 1;
            continue;
        };
        let dst = dest.join(name);
        if dst.symlink_metadata().is_ok() {
            skipped += 1;
        } else if link_one(op == "hard", src, &dst).is_ok() {
            steps.push(Step::Created { path: dst });
        } else {
            failed += 1;
        }
    }
    (
        format!(
            r#"{{"t":"linked","ok":{},"failed":{failed},"skipped":{skipped}}}"#,
            steps.len()
        ),
        steps,
    )
}

pub fn link_target(doc: &Json) -> String {
    let id = number(doc, "id").unwrap_or(0);
    let asked = text(doc, "path").unwrap_or("");
    let Some(path) = Os::to_native(asked) else {
        return error_line("linktarget", asked, "Invalid path.");
    };
    let Ok(target) = fs::read_link(&path) else {
        return error_line("linktarget", asked, "Not a symbolic link.");
    };
    let target = path.parent().unwrap_or(Path::new(".")).join(target);
    format!(
        r#"{{"t":"linktarget","path":"{}","directory":"{}","name":"{}","id":{id}}}"#,
        escape(asked),
        escape(&target.parent().map_or_else(|| "/".into(), Os::to_wire)),
        escape(&target.file_name().unwrap_or_default().to_string_lossy())
    )
}
