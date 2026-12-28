//! What the listing answers: windows of it, its order, unfolded folders, filters and lookups.
use crate::json::escape;
use crate::jsondoc::Json;
use crate::native::listing::Listing;
use crate::native::platform::{path_key, Os, Platform};
use crate::native::server::{order, Reply, Server};
use crate::native::tree;
use crate::native::view::{Scope, Source};
use crate::native::wire::{flag, joined, number, numbers, quoted, text, texts};
use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::Instant;

impl Server {
    pub(in crate::native) fn rows_request(&mut self, command: &str, doc: &Json) {
        let out = self.shared.out.clone();
        let mut current = self.shared.current();
        match command {
            "window" => {
                let (start, count) = (
                    number(doc, "start").unwrap_or(0),
                    number(doc, "count").unwrap_or(100),
                );
                let mut line = String::new();
                current.view.rows.write_rows(
                    &mut line,
                    start as usize,
                    count as usize,
                    current.view.id,
                );
                drop(current);
                out.raw(&line);
            }
            "sort" => {
                let mut scope = current.view.scope.clone();
                order(&mut scope, doc);
                let hidden = flag(doc, "hidden").unwrap_or(scope.hidden);
                // An unfolded listing nests, and other hidden files are not in hand: both are read again.
                if current.view.source == Source::Folder
                    && (hidden != scope.hidden || !current.view.open.is_empty())
                {
                    scope.hidden = hidden;
                    drop(current);
                    return self.show(scope, Reply::of(doc), false);
                }
                current.view.scope.order = scope.order;
                current.view.rows.sort(scope.order);
                let reply = Reply::of(doc);
                current
                    .view
                    .announce(&out, reply.first, reply.generation, None);
            }
            "outline" => {
                if flag(doc, "undo").unwrap_or(false) {
                    return out.line(r#"{"t":"outlineundone"}"#);
                }
                if doc.get("settle").is_some() {
                    let id = current.view.id;
                    return out.line(format!(
                        r#"{{"t":"outlinedrew","listing":{id},"drawn":[],"left":[]}}"#
                    ));
                }
                let mut scope = current.view.scope.clone();
                let enabled = flag(doc, "enabled");
                scope.flat = enabled.map_or(scope.flat, |on| !on);
                let mut rows = numbers(doc, "rows");
                rows.extend(
                    number(doc, "row")
                        .filter(|_| rows.is_empty())
                        .map(|row| row as usize),
                );
                rows.retain(|&row| current.view.rows.is_dir(row));
                for path in current.view.paths(&rows) {
                    if flag(doc, "open").unwrap_or(true) {
                        scope.unfolded.insert(path_key(&path), path);
                    } else {
                        scope.unfolded.retain(|_, open| !tree::within(open, &path));
                    }
                }
                drop(current);
                if enabled.is_some() || !rows.is_empty() {
                    let first = number(doc, "first").map_or(320, |n| n as usize);
                    self.show(
                        scope,
                        Reply {
                            first,
                            generation: None,
                            ..Reply::of(doc)
                        },
                        false,
                    );
                }
            }
            "listpaths" => {
                current.search = None;
                let mut rows = Listing::default();
                for path in texts(doc, "paths").filter_map(Os::to_native) {
                    let Ok(meta) = path.symlink_metadata() else {
                        continue;
                    };
                    let modified = meta
                        .modified()
                        .ok()
                        .and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok());
                    let size = if meta.is_dir() { 0 } else { meta.len() };
                    rows.push(
                        &Os::to_wire(&path),
                        meta.is_dir(),
                        size,
                        modified.map_or(0, |at| at.as_secs() as i64),
                    );
                }
                self.gather(
                    &mut current,
                    rows,
                    Reply {
                        generation: None,
                        picker: None,
                        ..Reply::of(doc)
                    },
                );
            }
            "filter" => {
                let started = Instant::now();
                let query = text(doc, "query")
                    .or_else(|| text(doc, "text"))
                    .unwrap_or("");
                let narrowed = crate::ui_logic_listing_filter::narrow(
                    query,
                    current.view.rows.names().enumerate(),
                );
                let mut line = format!(
                    r#"{{"t":"filtered","id":{},"query":"{}","n":{},"rows":"#,
                    number(doc, "id").unwrap_or(0),
                    escape(query),
                    current.view.rows.len()
                );
                match narrowed {
                    None => line.push_str("null"),
                    Some(kept) => {
                        let _ = write!(line, "[{}]", joined(&kept.exact));
                        if kept.exact.is_empty() && !kept.close.is_empty() {
                            let _ = write!(line, r#","close":[{}]"#, joined(&kept.close));
                        }
                    }
                }
                let ms = started.elapsed().as_secs_f64() * 1000.0;
                let _ = write!(line, r#","ms":{ms:.3},"listing":{}}}"#, current.view.id);
                drop(current);
                out.line(line);
            }
            "locate" => {
                let one = text(doc, "path");
                let asked: Vec<&str> = one
                    .into_iter()
                    .chain(texts(doc, "paths").filter(|_| one.is_none()))
                    .collect();
                let place = |path: &str| {
                    let path = Os::to_native(path)?;
                    Some((
                        path_key(path.parent()?),
                        path_key(Path::new(path.file_name()?)),
                    ))
                };
                // Only rows of the folder an asked path lies in can match it, so one pass over the names answers all.
                let view = &current.view;
                let mut wanted: HashMap<String, Vec<(usize, PathBuf)>> = HashMap::new();
                for (at, path) in asked.iter().enumerate() {
                    if let Some((native, (_, leaf))) = Os::to_native(path).zip(place(path)) {
                        wanted.entry(leaf).or_default().push((at, native));
                    }
                }
                let mut found: Vec<Option<usize>> = vec![None; asked.len()];
                for (row, name) in view.rows.names().enumerate() {
                    let leaf = path_key(Path::new(name.rsplit('/').next().unwrap_or(name)));
                    for (at, native) in wanted.get(&leaf).into_iter().flatten() {
                        if found[*at].is_none()
                            && view
                                .path(row)
                                .is_some_and(|path| path_key(&path) == path_key(native))
                        {
                            found[*at] = Some(row);
                        }
                    }
                }
                let here = escape(&view.scope.wire);
                drop(current);
                out.line(match one {
                    Some(path) => format!(
                        r#"{{"t":"located","directory":"{here}","path":"{}","index":{}}}"#,
                        escape(path),
                        found[0].map_or_else(|| "-1".into(), |row| row.to_string())
                    ),
                    None => {
                        let matches: Vec<String> = asked
                            .iter()
                            .zip(&found)
                            .filter_map(|(path, row)| Some(format!(r#"{{"path":"{}","index":{}}}"#, escape(path), (*row)?)))
                            .collect();
                        format!(
                            r#"{{"t":"located","directory":"{here}","id":{},"transferId":{},"matches":[{}],"ok":true,"error":""}}"#,
                            number(doc, "id").unwrap_or(0),
                            number(doc, "transferId").unwrap_or(0),
                            matches.join(",")
                        )
                    }
                });
            }
            "paths" => {
                let paths = current.view.paths(&numbers(doc, "rows"));
                drop(current);
                out.line(format!(
                    r#"{{"t":"paths","paths":[{}]}}"#,
                    quoted(paths.iter().map(|path| Os::to_wire(path)))
                ));
            }
            _ => {
                drop(current);
                let asked = text(doc, "path").unwrap_or("/").to_string();
                let hidden = flag(doc, "hidden").unwrap_or(false);
                self.peeks.run(move || {
                    let mut scope = Scope::at(&asked);
                    scope.hidden = hidden;
                    let loaded = scope.load().map(|loaded| loaded.rows).unwrap_or_default();
                    let dirs = (0..loaded.len()).filter(|&at| loaded.is_dir(at)).take(128).filter_map(|at| loaded.name(at));
                    out.line(format!(
                        r#"{{"t":"peeked","path":"{}","hidden":{hidden},"failed":false,"mode":0,"dirs":[{}]}}"#,
                        escape(&asked),
                        quoted(dirs)
                    ));
                });
            }
        }
    }
}
