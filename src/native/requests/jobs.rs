//! Work the status card follows: transfers and archives.
use crate::jsondoc::Json;
use crate::native::archive::Work;
use crate::native::platform::{Os, Platform};
use crate::native::server::Server;
use crate::native::transfer::{Collide, Transfer};
use crate::native::wire::{number, text, texts};
use crate::native::{actions, archive, transfer};
use std::sync::Arc;

impl Server {
    pub(in crate::native) fn job_request(&mut self, command: &str, doc: &Json) {
        let shared = Arc::clone(&self.shared);
        let id = number(doc, "id").unwrap_or(0);
        match command {
            "transfer" => {
                let mut sources = self.targets(doc);
                sources.extend(texts(doc, "sources").filter_map(Os::to_native));
                let Some(dest) = text(doc, "dest").and_then(Os::to_native) else {
                    return shared
                        .out
                        .error("transfer", "", "The destination is not a folder.");
                };
                let transfer = Transfer {
                    id: self.job_id(),
                    moving: text(doc, "op") == Some("move"),
                    collide: Collide::parse(text(doc, "collide").unwrap_or("overwrite")),
                    sources,
                    dest,
                };
                transfer.announce(&shared.jobs, &shared.out);
                self.transfers.run(move || {
                    let op = if transfer.moving { "move" } else { "copy" };
                    let steps = transfer.run(&shared.jobs, &shared.out);
                    shared.record(op, steps);
                    // The window may be anywhere by now; it re-reads on its own terms if it is looking at a changed folder.
                    let here = shared.current().view.scope.wire.clone();
                    shared.changed(&here);
                    crate::heap::give_back();
                });
            }
            "transfercancel" => shared.jobs.cancel(id),
            "jobs" => {
                if text(doc, "op") == Some("dismiss") {
                    shared.jobs.dismiss(id);
                }
                shared.jobs.report(&shared.out);
            }
            "archive" => {
                let id = self.job_id();
                let dest = text(doc, "dest").and_then(Os::to_native);
                let work = match (text(doc, "op"), dest) {
                    (_, None) => Err("Invalid destination path"),
                    (Some("extract"), Some(dest)) => {
                        match text(doc, "path").and_then(Os::to_native) {
                            Some(archive) => Ok(Work::Extract { archive, dest }),
                            None => Err("Invalid archive path"),
                        }
                    }
                    (Some("compress"), Some(dest)) => match actions::paths(doc) {
                        sources if sources.is_empty() => Err("No items to compress"),
                        sources => Ok(Work::Compress {
                            sources,
                            format: text(doc, "format").unwrap_or("zip").into(),
                            dest,
                        }),
                    },
                    _ => Err("op must be compress or extract"),
                };
                match work {
                    Err(error) => archive::refuse(&shared.out, id, error),
                    Ok(work) => {
                        work.announce(&shared.out, id);
                        let here = self.here();
                        self.archives.run(move || {
                            if work.run(&shared.out, id) {
                                shared.changed(&here);
                            }
                        });
                    }
                }
            }
            _ => {
                let (sources, dest) =
                    (self.targets(doc), text(doc, "dest").and_then(Os::to_native));
                self.queries.run(move || {
                    shared
                        .out
                        .line(transfer::collisions(id, &sources, dest.as_deref()))
                });
            }
        }
    }
}
