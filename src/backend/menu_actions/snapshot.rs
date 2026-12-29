//! The snapshot reply carries captured kinds and modes from one inspection.
use super::*;
use std::os::unix::ffi::OsStrExt;

// Past this many items the answer carries neither names nor paths.
const MAX_NAMED_ITEMS: usize = 512;

impl Snapshot {
    // Sample input: {"c":"menuaction","op":"snapshot","id":3}; run.rs resolves explicit paths or listing rows.
    #[cfg(test)]
    pub(super) fn handle_request(
        &mut self,
        line: &str,
        paths: Vec<String>,
        cursor: Option<&str>,
        registry: &Registry,
        cancel: &Cancellation,
    ) -> String {
        self.handle_request_listed(line, paths, cursor, Listed::default(), registry, cancel)
    }

    pub(super) fn handle_request_listed(
        &mut self,
        line: &str,
        paths: Vec<String>,
        cursor: Option<&str>,
        listed: Listed,
        registry: &Registry,
        cancel: &Cancellation,
    ) -> String {
        let id = field_usize(line, "id").unwrap_or(0);
        let op = field_str(line, "op").unwrap_or_default();
        let result = if op == "snapshot" {
            self.id = 0;
            self.items.clear();
            self.cursor = None;
            self.deletion = None;
            self.provider_destination = None;
            self.provider_transfer = false;
            self.validated_send = None;
            if id == 0 || paths.is_empty() {
                Err("There are no selected items to inspect.".into())
            } else {
                paths
                    .iter()
                    .enumerate()
                    .map(|(at, path)| {
                        cancel.check()?;
                        let item =
                            inspect_item(path, listed.items.get(at).copied().flatten(), listed.dev)?;
                        cancel.note_progress();
                        Ok(item)
                    })
                    .collect::<Result<Vec<_>, _>>()
                    .and_then(|items| {
                        cancel.check()?;
                        self.cursor = cursor
                            .map(|path| {
                                let item = inspect_item(path, listed.cursor, listed.dev)?;
                                cancel.note_progress();
                                Ok::<_, String>(item)
                            })
                            .transpose()?;
                        self.items = items;
                        self.id = id;
                        let kinds = self
                            .items
                            .iter()
                            .map(|item| item.kind.to_string())
                            .collect::<Vec<_>>()
                            .join(",");
                        let modes = self
                            .items
                            .iter()
                            .map(|item| item.mode.to_string())
                            .collect::<Vec<_>>()
                            .join(",");
                        let names = crate::json::names_field(
                            self.items.iter().map(|item| item.path.as_path()),
                            MAX_NAMED_ITEMS,
                        );
                        let paths = if self.items.len() <= MAX_NAMED_ITEMS {
                            let paths = self
                                .items
                                .iter()
                                .map(|item| {
                                    let path = flea::bytename::path_text(&item.path);
                                    format!(r#""{}""#, crate::json::escape(&path))
                                })
                                .collect::<Vec<_>>()
                                .join(",");
                            format!(r#","paths":[{paths}]"#)
                        } else {
                            String::new()
                        };
                        Ok(format!(
                            r#""count":{},"kinds":[{}],"modes":[{}]{names}{paths}"#,
                            self.items.len(),
                            kinds,
                            modes
                        ))
                    })
            }
        } else if op == "close" {
            if self.id == id {
                *self = Self::default();
            }
            Ok(String::new())
        } else {
            self.perform(id, &op, line, registry, cancel)
                .map(|mut fields| {
                    if matches!(op.as_str(), "validate" | "activate")
                        && field_str(line, "action").as_deref() == Some("compare")
                    {
                        fields.push_str(compare_rule_hidden(&self.items));
                    }
                    fields
                })
        };
        response(line, result)
    }
}

// Reuse GVFS listing metadata for regular files and folders when the listing captured its device;
// symlinks, special files, and listings without a captured device still lstat.
fn inspect_item(
    path: &str,
    gio: Option<crate::backend::listing::GioMeta>,
    dev: Option<u64>,
) -> Result<Selected, String> {
    if let (Some(meta), Some(dev)) = (gio, dev.filter(|&d| d != 0))
        && matches!(meta.mode & 0o170000, 0o100000 | 0o040000)
    {
        return Selected::from_gio(path, meta, dev);
    }
    Selected::inspect(path)
}

fn compare_rule_hidden(items: &[Selected]) -> &'static str {
    let Some(path) = items.first().map(|item| item.path.as_path()) else {
        return "";
    };
    let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
        return "";
    };
    #[cfg(test)]
    if let Some(hook) = tests::take_compare_hook(parent) {
        return compare_rule_hidden_with(
            parent,
            name.as_bytes(),
            &hook.mounts,
            hook.deadline,
            hook.read,
        );
    }
    let mounts = crate::backend::iomount::mount_body();
    compare_rule_hidden_with(
        parent,
        name.as_bytes(),
        &mounts,
        crate::backend::iomount::CALL_DEADLINE,
        crate::backend::scan::dot_hidden::read,
    )
}

fn compare_rule_hidden_with(
    parent: &Path,
    name: &[u8],
    mounts: &str,
    deadline: std::time::Duration,
    read: impl FnOnce(&Path) -> Option<crate::backend::scan::dot_hidden::Names> + Send + 'static,
) -> &'static str {
    let owned = parent.to_path_buf();
    let hidden = crate::backend::iomount::call_with(
        parent,
        mounts,
        "menuaction",
        deadline,
        crate::backend::iomount::STUCK_TTL,
        move || read(&owned),
    )
    .ok()
    .flatten()
    .is_some_and(|names| names.contains(name));
    if hidden {
        r#","ruleHidden":true"#
    } else {
        ""
    }
}

#[cfg(test)]
#[path = "snapshot_tests.rs"]
mod tests;
