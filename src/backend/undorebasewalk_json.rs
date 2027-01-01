// Local and JSON replay-step dispatchers for lock-free Capture.
use super::super::super::trie::Origin;
use super::{Walker, REGULAR_KIND, S_IFLNK};
use crate::backend::link::LinkKind;
use crate::backend::undo::{list, ItemIdentity, Step};
use crate::backend::undocodec::{checked_path, decode_identity};
use crate::jsondoc::Json;

impl Walker<'_> {
    pub(in super::super) fn step_local(&mut self, step: &Step, input: Option<&ItemIdentity>) {
        match step {
            Step::Moved {
                from, to, before, ..
            } => self.on_moved(from, to, Some(before.parts().2), input.or(Some(before))),
            Step::Copied {
                from, to, source, ..
            } if list::is_list(step) => self.on_copied_list(from, to, Some(source)),
            Step::Copied {
                from, to, source, ..
            } => self.on_copied_inline(from, to, Some(source.parts().2), input.or(Some(source))),
            Step::Linked {
                path, source, kind, ..
            } => self.on_linked(
                path,
                source,
                kind,
                input.is_some_and(ItemIdentity::is_symlink),
                input,
            ),
            Step::MadeDir { path, .. } | Step::MadeFile { path, .. } => {
                self.on_create_nonlink(path, Origin::Created)
            }
            Step::RemovedEmptyDir { path, .. } => self.on_create_nonlink(path, Origin::Absent),
            Step::Trashed(entry) => self.on_trashed(&entry.original, input),
            Step::Tags { path, .. } | Step::Mode { path, .. } => {
                let _ = self.resolve_parent(path);
            }
            _ => {}
        }
    }

    pub(in super::super) fn walk_json_redos(&mut self, redos: &[Json]) {
        for record in redos.iter().rev() {
            let Some(steps) = record.get("steps").and_then(Json::as_array) else {
                continue;
            };
            for saved in steps {
                if self.missing {
                    return;
                }
                if let Some(parent) = saved
                    .get("parent")
                    .and_then(Json::as_array)
                    .and_then(|a| a.first())
                    .and_then(checked_path)
                {
                    let _ = self.resolve_dir(&parent);
                }
                let Some(step) = saved.get("s") else { continue };
                let Some(kind) = step.get("k").and_then(Json::as_str) else {
                    continue;
                };
                let input = (!self.hardlinks.is_empty())
                    .then(|| saved.get("in").and_then(decode_identity))
                    .flatten();
                match kind {
                    "m" => {
                        if let (Some(from), Some(to)) = (
                            step.get("from").and_then(checked_path),
                            step.get("to").and_then(checked_path),
                        ) {
                            let id = input.or_else(|| {
                                (!self.hardlinks.is_empty())
                                    .then(|| step.get("before").and_then(decode_identity))
                                    .flatten()
                            });
                            self.on_moved(
                                &from,
                                &to,
                                json_id_kind(step.get("before")),
                                id.as_ref(),
                            );
                        }
                    }
                    "cp" => {
                        if let (Some(from), Some(to)) = (
                            step.get("from").and_then(checked_path),
                            step.get("to").and_then(checked_path),
                        ) {
                            let is_list = step.get("nonce").is_some()
                                && matches!(step.get("merge"), Some(Json::Num(n)) if n == "1")
                                && matches!(
                                    step.get("src").and_then(|s| s.get("k")),
                                    Some(Json::Num(k)) if k == REGULAR_KIND
                                );
                            if is_list {
                                let Some(recorded) = step.get("src").and_then(decode_identity)
                                else {
                                    self.missing = true;
                                    return;
                                };
                                self.on_copied_list(&from, &to, Some(&recorded));
                            } else {
                                let id = input.or_else(|| {
                                    (!self.hardlinks.is_empty())
                                        .then(|| step.get("src").and_then(decode_identity))
                                        .flatten()
                                });
                                self.on_copied_inline(
                                    &from,
                                    &to,
                                    json_id_kind(step.get("src")),
                                    id.as_ref(),
                                );
                            }
                        }
                    }
                    "l" => {
                        if let (Some(path), Some(src)) = (
                            step.get("path").and_then(checked_path),
                            step.get("src").and_then(checked_path),
                        ) {
                            let lk = match step.get("kind").and_then(Json::as_str) {
                                Some("relative") => LinkKind::Relative,
                                Some("hard") => LinkKind::Hard,
                                _ => LinkKind::Absolute,
                            };
                            self.on_linked(
                                &path,
                                &src,
                                &lk,
                                json_id_kind(saved.get("in")) == Some(S_IFLNK),
                                input.as_ref(),
                            );
                        }
                    }
                    "md" | "mf" => {
                        if let Some(path) = step.get("path").and_then(checked_path) {
                            self.on_create_nonlink(&path, Origin::Created);
                        }
                    }
                    "re" => {
                        if let Some(path) = step.get("path").and_then(checked_path) {
                            self.on_create_nonlink(&path, Origin::Absent);
                        }
                    }
                    "t" => {
                        if let Some(path) = step.get("path").and_then(checked_path) {
                            self.on_trashed(&path, input.as_ref());
                        }
                    }
                    "tg" | "pm" => {
                        if let Some(path) = step.get("path").and_then(checked_path) {
                            let _ = self.resolve_parent(&path);
                        }
                    }
                    _ => {}
                }
            }
        }
    }
}

fn json_id_kind(value: Option<&Json>) -> Option<u32> {
    match value?.get("k")? {
        Json::Num(s) => s.parse::<u32>().ok(),
        _ => None,
    }
}
