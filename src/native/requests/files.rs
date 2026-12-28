//! Changes to files, each run in order off the request loop.
use crate::json::escape;
use crate::jsondoc::Json;
use crate::native::platform::{path_key, Os, Platform};
use crate::native::server::Server;
use crate::native::undo::Step;
use crate::native::wire::{error_line, number, numbers, quoted, text, texts};
use crate::native::{actions, bulk_rename, clip, transfer, tree};
use std::path::{Path, PathBuf};
use std::sync::{Arc, PoisonError};
use std::time::Duration;

const BUSY: &str = "an operation is already running";
/// A short move is usually over before a quick undo arrives; a long one refuses it.
const UNDO_WAIT: Duration = Duration::from_millis(300);

impl Server {
    pub(in crate::native) fn file_request(&mut self, command: &str, doc: &Json) {
        match command {
            "mkdir" | "newfile" => {
                let base = text(doc, "path")
                    .and_then(Os::to_native)
                    .or_else(|| self.shared.current().view.scope.dir.clone());
                let Some((base, name)) = base.zip(text(doc, "name").map(String::from)) else {
                    return;
                };
                let folder = command == "mkdir";
                let op = if folder { "mkdir" } else { "newfile" };
                self.journaled(op, move || {
                    let path = base.join(&name);
                    let made = if !Os::valid_leaf(&name) {
                        Err(if folder {
                            "Invalid folder name."
                        } else {
                            "Invalid file name."
                        }
                        .to_string())
                    } else if folder {
                        std::fs::create_dir(&path).map_err(|e| e.to_string())
                    } else {
                        std::fs::File::create_new(&path)
                            .map(drop)
                            .map_err(|e| e.to_string())
                    };
                    made_reply(op, "made", &name, made.map(|()| path))
                });
            }
            "duplicate" => {
                let Some(src) = text(doc, "path").and_then(Os::to_native) else {
                    return;
                };
                self.journaled("duplicate", move || {
                    let free = src.parent().zip(src.file_name()).and_then(|(dir, name)| {
                        transfer::unique(dir, Path::new(name), &Default::default(), |stem, n| {
                            match n {
                                1 => format!("{stem} (copy)"),
                                n => format!("{stem} (copy {n})"),
                            }
                        })
                    });
                    let made = free
                        .ok_or_else(|| "too many copies".to_string())
                        .and_then(|dst| {
                            tree::copy(&src, &dst)
                                .map(|()| dst)
                                .map_err(|e| e.to_string())
                        });
                    made_reply("duplicate", "duplicated", &Os::to_wire(&src), made)
                });
            }
            "rename" => {
                let from = text(doc, "from")
                    .or_else(|| text(doc, "path"))
                    .map(String::from);
                let to = text(doc, "to")
                    .or_else(|| text(doc, "name"))
                    .map(String::from);
                let Some(((wire, to), from)) = from
                    .clone()
                    .zip(to)
                    .zip(from.as_deref().and_then(Os::to_native))
                else {
                    return;
                };
                self.journaled("rename", move || {
                    let whole = to
                        .contains(['/', '\\'])
                        .then(|| Os::to_native(&to))
                        .flatten();
                    let to = whole.unwrap_or_else(|| from.with_file_name(&to));
                    // A rename must never replace another file; a change of case alone finds itself.
                    let same = path_key(&from) == path_key(&to);
                    let result = if !same && to.symlink_metadata().is_ok() {
                        Err("a file with that name already exists".to_string())
                    } else {
                        std::fs::rename(&from, &to).map_err(|e| e.to_string())
                    };
                    match result {
                        Ok(()) => {
                            let line = format!(
                                r#"{{"t":"renamed","ok":true,"path":"{}"}}"#,
                                escape(&Os::to_wire(&to))
                            );
                            (line, vec![Step::Moved { from, to }])
                        }
                        Err(error) => (error_line("rename", &wire, &error), Vec::new()),
                    }
                });
            }
            "bulkrename" => {
                let paths: Vec<Option<PathBuf>> = texts(doc, "paths").map(Os::to_native).collect();
                let names: Vec<String> = texts(doc, "names").map(String::from).collect();
                self.journaled("bulkrename", move || {
                    let names: Vec<&str> = names.iter().map(String::as_str).collect();
                    match paths.into_iter().collect::<Option<Vec<_>>>() {
                        Some(paths) => bulk_rename::run(&paths, &names),
                        None => (
                            error_line("bulkrename", "", "Bulk rename needs valid absolute paths."),
                            Vec::new(),
                        ),
                    }
                });
            }
            "link" => {
                let (op, sources) = (
                    text(doc, "op").unwrap_or("relative").to_string(),
                    self.targets(doc),
                );
                if let Some(dest) = text(doc, "dest").and_then(Os::to_native) {
                    self.journaled("link", move || actions::link(&op, &sources, &dest));
                }
            }
            "pasteimage" => {
                let dest = match text(doc, "dest") {
                    Some(dest) => Os::to_native(dest),
                    None => self.shared.current().view.scope.dir.clone(),
                };
                let name = text(doc, "name").unwrap_or("Pasted image.png").to_string();
                let expected = text(doc, "sha256").unwrap_or("").to_string();
                self.journaled("pasteimage", move || {
                    let (line, step) = clip::paste_image(dest.as_deref(), &name, &expected);
                    (line, step.into_iter().collect())
                });
            }
            "trash" => {
                let (id, targets) = (number(doc, "id").unwrap_or(0), self.targets(doc));
                self.change(move |shared| {
                    let error = Os::trash(&targets).err();
                    // What is gone from its place moved, whatever the call as a whole answered.
                    let (moved, left): (Vec<_>, Vec<_>) = targets
                        .into_iter()
                        .partition(|path| path.symlink_metadata().is_err());
                    let line = format!(
                        r#"{{"t":"trashed","id":{id},"ok":{},"failed":{}{},"moved":[{}]}}"#,
                        moved.len(),
                        left.len(),
                        match error {
                            Some(error) if !left.is_empty() =>
                                format!(r#","err":"{}""#, escape(&error.to_string())),
                            _ => String::new(),
                        },
                        quoted(moved.iter().map(|path| Os::to_wire(path)))
                    );
                    shared.record(
                        "trash",
                        moved
                            .into_iter()
                            .map(|original| Step::Trashed { original })
                            .collect(),
                    );
                    (line, true)
                });
            }
            "delete" => {
                let targets = self.shared.current().view.paths(&numbers(doc, "rows"));
                let (shared, here) = (Arc::clone(&self.shared), self.here());
                self.files.run(move || {
                    if let Some(first) = tree::delete(&targets).first() {
                        shared
                            .out
                            .error("delete", &Os::to_wire(&first.path), &first.error);
                    }
                    shared.reload(&here);
                    crate::heap::give_back();
                });
            }
            "undo" | "redo" => {
                let redo = command == "redo";
                self.change(move |shared| {
                    if !shared.jobs.idle_within(UNDO_WAIT) {
                        return (
                            error_line(if redo { "redo" } else { "undo" }, "", BUSY),
                            false,
                        );
                    }
                    let journal = &mut shared.writes().journal;
                    if redo {
                        journal.redo()
                    } else {
                        journal.undo()
                    }
                });
            }
            "emptytrash" => {
                let shared = Arc::clone(&self.shared);
                self.files.run(move || {
                    if let Err(error) = Os::trash_empty() {
                        shared.out.error("emptytrash", "", &error.to_string());
                    }
                });
            }
            "trashbrowse" => {
                let doc = doc.clone();
                let restores = text(&doc, "op") == Some("restore");
                self.change(move |shared| (shared.writes().trash.handle(&doc), restores));
            }
            _ => {
                let wires = |paths: Vec<PathBuf>| {
                    paths
                        .iter()
                        .map(|path| Os::to_wire(path))
                        .collect::<Vec<_>>()
                };
                let selected = wires(self.targets(doc));
                let cursor = text(doc, "cursorPath").map(String::from).or_else(|| {
                    let row = number(doc, "cursor")? as usize;
                    self.shared
                        .current()
                        .view
                        .path(row)
                        .map(|path| Os::to_wire(&path))
                });
                let (doc, menu) = (doc.clone(), Arc::clone(&self.menu));
                self.change(move |_| {
                    menu.lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .handle(&doc, selected, cursor)
                });
            }
        }
    }
}

fn made_reply(
    place: &str,
    reply: &str,
    asked: &str,
    made: Result<PathBuf, String>,
) -> (String, Vec<Step>) {
    match made {
        Ok(path) => (
            format!(
                r#"{{"t":"{reply}","ok":true,"path":"{}"}}"#,
                escape(&Os::to_wire(&path))
            ),
            vec![Step::Created { path }],
        ),
        Err(error) => (error_line(place, asked, &error), Vec::new()),
    }
}
