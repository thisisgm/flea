//! Everything read about files without changing them, and the clipboard.
use crate::json::escape;
use crate::jsondoc::Json;
use crate::native::platform::Os;
use crate::native::server::Server;
use crate::native::sizes::Size;
use crate::native::wire::{flag, number, numbers, text, texts};
use crate::native::{actions, archive, clip, code_preview, meta, places, plugins, thumbs};
use std::path::PathBuf;
use std::sync::{Arc, PoisonError};
use std::time::Instant;

impl Server {
    pub(in crate::native) fn thumb_request(&mut self, command: &str, doc: &Json) {
        let started = Instant::now();
        let out = &self.shared.out;
        let cache_only = flag(doc, "cacheOnly").unwrap_or(false);
        let rows = numbers(doc, "rows");
        if command == "thumbcancel" {
            return if rows.is_empty() {
                self.thumbs.reset()
            } else {
                self.thumbs.cancel(&rows)
            };
        }
        if command == "trashthumb" {
            let id = number(doc, "id").unwrap_or(0) as usize;
            let leaf = text(doc, "original")
                .unwrap_or("")
                .rsplit('/')
                .next()
                .unwrap_or("");
            let path = text(doc, "path").unwrap_or("");
            let path = Os::to_native(path.strip_prefix("trash://").unwrap_or(path))
                .filter(|_| thumbs::drawable(leaf));
            let file = path.and_then(|path| {
                Some((
                    path.metadata().ok().filter(|meta| meta.is_file())?.len(),
                    path,
                ))
            });
            return match file {
                None => out.line(thumbs::trash_reply(id, "")),
                Some((size, path)) => self.thumbs.submit(vec![thumbs::Request {
                    row: id,
                    trash: true,
                    path,
                    mtime: number(doc, "mtime").unwrap_or(0) as i64,
                    size,
                    cache_only,
                    refresh: false,
                    tag: None,
                    started,
                }]),
            };
        }
        let tag = text(doc, "thumbToken")
            .filter(|token| !token.is_empty())
            .and_then(|token| {
                Some(thumbs::Tag {
                    token: token.into(),
                    path: text(doc, "thumbPath")?.into(),
                    listing: number(doc, "thumbListing")?,
                })
            });
        let current = self.shared.current();
        let (mut wanted, mut plain) = (Vec::new(), String::new());
        for row in rows {
            let listing = &current.view.rows;
            let Some((path, name)) = current.view.path(row).zip(listing.name(row)) else {
                continue;
            };
            if listing.is_dir(row) || !thumbs::drawable(name) {
                plain.push_str(&thumbs::reply(row, "", started, tag.as_ref()));
                plain.push('\n');
                continue;
            }
            wanted.push(thumbs::Request {
                row,
                trash: false,
                path,
                mtime: listing.mtime(row),
                size: listing.size(row),
                cache_only,
                refresh: flag(doc, "refresh").unwrap_or(false),
                tag: tag.clone(),
                started,
            });
        }
        drop(current);
        if !plain.is_empty() {
            out.raw(&plain);
        }
        self.thumbs.submit(wanted);
    }

    pub(in crate::native) fn info_request(&mut self, command: &str, doc: &Json) {
        let out = self.shared.out.clone();
        let id = number(doc, "id").unwrap_or(0);
        let doc = doc.clone();
        match command {
            "dirsize" => self.measure(&doc),
            "dirsizecancel" => self.shared.sizes.cancel(),
            "fsinfo" => {
                let scope = self.shared.current().view.scope.clone();
                self.queries.run(move || {
                    let (free, name) = match &scope.dir {
                        Some(dir) => (Os::free_bytes(dir), Os::filesystem(dir)),
                        None => (0, "Drives".into()),
                    };
                    out.line(format!(
                        r#"{{"t":"fsinfo","fs":"{}","free":{free},"path":"{}","class":"","tagable":false}}"#,
                        escape(&name),
                        escape(&scope.wire)
                    ));
                });
            }
            "meta" => {
                let row = number(&doc, "row").unwrap_or(0) as usize;
                let current = self.shared.current();
                let kind = if current.view.rows.is_dir(row) {
                    meta::AskKind::Dir {
                        hidden: current.view.scope.hidden,
                    }
                } else {
                    meta::AskKind::File {
                        archive: flag(&doc, "archive").unwrap_or(false),
                        text: flag(&doc, "text").unwrap_or(true),
                    }
                };
                let ask = meta::Ask {
                    row,
                    token: number(&doc, "token").unwrap_or(0),
                    path: current.view.path(row),
                    kind,
                    size: current.view.rows.size(row),
                };
                drop(current);
                self.previews.run(move || out.line(ask.reply()));
            }
            "code" => self
                .previews
                .run(move || out.line(code_preview::handle(&doc))),
            "jump" => self.queries.run(move || out.line(places::jump(id))),
            "gitstatus" | "gitrows" | "gitchanges" => {
                let (git, command) = (Arc::clone(&self.git), command.to_string());
                self.queries.run(move || {
                    out.line(
                        git.lock()
                            .unwrap_or_else(PoisonError::into_inner)
                            .handle(&command, &doc),
                    );
                });
            }
            "linktarget" => self
                .queries
                .run(move || out.line(actions::link_target(&doc))),
            // Written in order with every other change to files.
            "permissions" => self.files.run(move || out.line(actions::permissions(&doc))),
            "permissionsBatch" => self
                .files
                .run(move || out.line(actions::permissions_batch(&doc))),
            "actions" => self.queries.run(move || out.line(actions::custom(&doc))),
            "printoptions" => self
                .queries
                .run(move || out.line(actions::print_options(&doc))),
            "print" => self.queries.run(move || {
                actions::print(&doc)
                    .into_iter()
                    .for_each(|line| out.line(line))
            }),
            "plugins" => self.files.run(move || out.line(plugins::handle(&doc))),
            "formats" => out.line(archive::formats()),
            // The clipboard answers in order with the paste that may follow it.
            "clipGet" => out.line(clip::get()),
            "clipSet" => out.line(clip::set(&doc)),
            "clipClear" => out.line(clip::clear()),
            "clipImage" => self.queries.run(move || out.line(clip::image(&doc))),
            "open" | "activate" => {
                if let Some(path) = text(&doc, "path").and_then(Os::to_native) {
                    Os::open(&path);
                }
            }
            "devs" => {
                let device =
                    |path: &str| Os::to_native(path).map_or(0, |path| Os::volume_id(&path));
                let pairs: Vec<String> = texts(&doc, "paths")
                    .map(|path| format!(r#""{}":{}"#, escape(path), device(path)))
                    .collect();
                let tail = number(&doc, "id")
                    .map(|id| format!(r#","id":{id}"#))
                    .unwrap_or_default();
                out.line(format!(
                    r#"{{"t":"devs","devs":{{{}}}{tail}}}"#,
                    pairs.join(",")
                ));
            }
            "owner" => out.line(format!(
                r#"{{"t":"owner","row":{},"token":{},"owner":"{}"}}"#,
                number(&doc, "row").unwrap_or(0),
                number(&doc, "token").unwrap_or(0),
                escape(&Os::user_name())
            )),
            "shebang" => out.line(format!(
                r#"{{"t":"shebang","id":{id},"executable":false,"shebang":""}}"#
            )),
            "tagstates" => out.line(format!(r#"{{"t":"tagstates","id":{id},"tags":[]}}"#)),
            _ => {}
        }
    }

    pub(in crate::native) fn measure(&mut self, doc: &Json) {
        let shared = Arc::clone(&self.shared);
        let mut rows = numbers(doc, "rows");
        rows.extend(
            number(doc, "row")
                .filter(|_| rows.is_empty())
                .map(|row| row as usize),
        );
        let current = shared.current();
        let listing = number(doc, "listing").unwrap_or(current.view.id as u64);
        rows.retain(|&row| current.view.rows.is_dir(row));
        let asked: Vec<(usize, PathBuf)> = rows
            .iter()
            .filter_map(|&row| Some((row, current.view.path(row)?)))
            .collect();
        drop(current);
        let reply = move |row: usize, size: Size, ms: f64| {
            format!(
                r#"{{"t":"dirsized","listing":{listing},"row":{row},"bytes":{},"partial":{},"ms":{ms:.3}}}"#,
                size.bytes, size.partial
            )
        };
        let (mut known, mut unknown) = (String::new(), Vec::new());
        for (row, path) in asked {
            match shared.sizes.cached(&path) {
                Some(size) => known.push_str(&(reply(row, size, 0.0) + "\n")),
                None => unknown.push((row, path)),
            }
        }
        if !known.is_empty() {
            shared.out.raw(&known);
        }
        let generation = shared.sizes.generation();
        self.measures.run(move || {
            for (row, path) in unknown {
                let started = Instant::now();
                let Some(size) = shared.sizes.measure(&path, generation) else {
                    return;
                };
                shared
                    .out
                    .line(reply(row, size, started.elapsed().as_secs_f64() * 1000.0));
            }
        });
    }
}
