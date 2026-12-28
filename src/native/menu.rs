//! The context menu (`menuaction`): a snapshot of the selection, then what is asked of that snapshot.
use super::platform::{Os, Platform};
use super::tree;
use super::wire::{flag, number, text};
use crate::json::escape;
use crate::jsondoc::Json;
use std::fs;
use std::path::PathBuf;
use std::time::UNIX_EPOCH;

#[derive(Clone)]
struct MenuItem {
    flea_path: String,
    path: PathBuf,
    kind_bits: u32,
    mode_bits: u32,
}

#[derive(Default)]
pub struct MenuActionState {
    id: u64,
    items: Vec<MenuItem>,
    cursor: Option<MenuItem>,
    delete_token: u64,
    next_token: u64,
}

impl MenuActionState {
    fn alloc_token(&mut self) -> u64 {
        self.next_token = self.next_token.wrapping_add(1).max(1);
        self.next_token
    }

    /// Handles one `menuaction` JSON command. Returns `(reply_line, listing_mutated)`.
    pub fn handle(
        &mut self,
        doc: &Json,
        resolved_paths: Vec<String>,
        resolved_cursor: Option<String>,
    ) -> (String, bool) {
        let id = number(doc, "id").unwrap_or(0);
        let op = text(doc, "op").unwrap_or("");
        let mut mutated = false;

        let res: Result<String, String> = match op {
            "snapshot" => {
                self.id = 0;
                self.items.clear();
                self.cursor = None;
                self.delete_token = 0;
                if id == 0 || resolved_paths.is_empty() {
                    Err("There are no selected items to inspect.".into())
                } else {
                    let mut items = Vec::with_capacity(resolved_paths.len());
                    for fp in &resolved_paths {
                        match inspect_item(fp) {
                            Ok(it) => items.push(it),
                            Err(e) => return (response(id, op, Err(e)), false),
                        }
                    }
                    self.cursor = resolved_cursor
                        .as_deref()
                        .and_then(|c| inspect_item(c).ok());
                    self.items = items;
                    self.id = id;

                    let kinds: Vec<String> =
                        self.items.iter().map(|i| i.kind_bits.to_string()).collect();
                    let modes: Vec<String> =
                        self.items.iter().map(|i| i.mode_bits.to_string()).collect();
                    let names_part = if self.items.len() <= 512 {
                        let names: Vec<String> = self
                            .items
                            .iter()
                            .map(|i| {
                                let n = i.path.file_name().and_then(|s| s.to_str()).unwrap_or("");
                                format!("\"{}\"", escape(n))
                            })
                            .collect();
                        let paths: Vec<String> = self
                            .items
                            .iter()
                            .map(|i| format!("\"{}\"", escape(&i.flea_path)))
                            .collect();
                        format!(
                            r#","names":[{}],"paths":[{}]"#,
                            names.join(","),
                            paths.join(",")
                        )
                    } else {
                        String::new()
                    };
                    Ok(format!(
                        r#""count":{},"kinds":[{}],"modes":[{}]{names_part}"#,
                        self.items.len(),
                        kinds.join(","),
                        modes.join(",")
                    ))
                }
            }
            "close" => {
                if self.id == id {
                    self.id = 0;
                    self.items.clear();
                    self.cursor = None;
                    self.delete_token = 0;
                }
                Ok(String::new())
            }
            "validate" | "activate" => {
                if self.id != id || self.items.is_empty() {
                    Err("Selected items changed; reopen the menu.".into())
                } else {
                    let action = text(doc, "action").unwrap_or("");
                    let dest = text(doc, "dest").unwrap_or("");
                    let paths: Vec<String> = self
                        .items
                        .iter()
                        .map(|i| format!("\"{}\"", escape(&i.flea_path)))
                        .collect();
                    Ok(format!(
                        r#""action":"{}","paths":[{}],"dest":"{}""#,
                        escape(action),
                        paths.join(","),
                        escape(dest)
                    ))
                }
            }
            "properties" => {
                if self.id != id || self.items.is_empty() {
                    Err("Selected items changed; reopen the menu.".into())
                } else if self.items.len() == 1 {
                    properties_single(&self.items[0])
                } else {
                    properties_multi(&self.items)
                }
            }
            "applications" => {
                if self.id != id || self.items.is_empty() {
                    Err("Selected items changed; reopen the menu.".into())
                } else {
                    let item = &self.items[0];
                    let apps = Os::apps_for(&item.path);
                    let entries: Vec<String> = apps
                        .iter()
                        .map(|a| {
                            format!(
                                r#"{{"id":"{}","label":"{}","icon":"","default":{}}}"#,
                                escape(&a.id),
                                escape(&a.label),
                                a.is_default
                            )
                        })
                        .collect();
                    let ext = item.path.extension().and_then(|e| e.to_str()).unwrap_or("");
                    let kind = if item.path.is_dir() {
                        "Folder".to_string()
                    } else if ext.is_empty() {
                        "File".to_string()
                    } else {
                        format!("{} File", ext.to_ascii_uppercase())
                    };
                    Ok(format!(
                        r#""applications":[{}],"installed":[],"mime":"application/octet-stream","kind":"{}","path":"{}""#,
                        entries.join(","),
                        escape(&kind),
                        escape(&item.flea_path)
                    ))
                }
            }
            "openWith" => {
                if self.id != id || self.items.is_empty() {
                    Err("Selected items changed; reopen the menu.".into())
                } else {
                    let app_id = text(doc, "application").unwrap_or("");
                    let item = &self.items[0];
                    if app_id.is_empty() {
                        Os::open(&item.path);
                    } else {
                        Os::open_with(app_id, &item.path);
                    }
                    Ok(format!(r#""path":"{}""#, escape(&item.flea_path)))
                }
            }
            "prepareDelete" | "refreshDelete" => {
                if self.id != id || self.items.is_empty() {
                    Err("Selected items changed; reopen the menu.".into())
                } else {
                    let count = self.items.len();
                    let bytes: u64 = self
                        .items
                        .iter()
                        .filter_map(|i| fs::symlink_metadata(&i.path).ok())
                        .filter(|m| m.is_file())
                        .map(|m| m.len())
                        .fold(0u64, u64::saturating_add);
                    let tok = self.alloc_token();
                    self.delete_token = tok;
                    Ok(format!(r#""token":{tok},"count":{count},"bytes":{bytes}"#))
                }
            }
            "checkDelete" => {
                let tok = number(doc, "token").unwrap_or(0);
                let valid = self.id == id && tok != 0 && self.delete_token == tok;
                Ok(format!(r#""valid":{valid}"#))
            }
            "delete" => {
                let tok = number(doc, "token").unwrap_or(0);
                if self.id != id || tok == 0 || self.delete_token != tok {
                    Err("The delete confirmation expired; confirm again.".into())
                } else {
                    self.delete_token = 0;
                    let targets: Vec<PathBuf> = self.items.iter().map(|i| i.path.clone()).collect();
                    let failures = tree::delete(&targets);
                    let failed = tree::failed_items(&failures, targets.len());
                    let words: Vec<String> = failures
                        .iter()
                        .take(8)
                        .map(|f| {
                            let name = f.path.file_name().unwrap_or_default().to_string_lossy();
                            format!(
                                r#"{{"name":"{}","error":"{}"}}"#,
                                escape(&name),
                                escape(&f.error)
                            )
                        })
                        .collect();
                    mutated = true;
                    Ok(format!(
                        r#""done":{},"failed":{failed},"failures":[{}]"#,
                        targets.len() - failed,
                        words.join(",")
                    ))
                }
            }
            "tagstates" => {
                let tag_id = number(doc, "tagId").unwrap_or(0);
                Ok(format!(r#""tagId":{tag_id},"tags":[]"#))
            }
            "settags" => Ok(String::new()),
            _ => {
                if flag(doc, "optional").unwrap_or(false) {
                    Ok(String::new())
                } else {
                    Err("Unknown menu operation.".into())
                }
            }
        };

        (response(id, op, res), mutated)
    }
}

fn response(id: u64, op: &str, result: Result<String, String>) -> String {
    let header = format!(r#""t":"menuaction","id":{id},"op":"{}""#, escape(op));
    match result {
        Ok(fields) if fields.is_empty() => format!("{{{header},\"ok\":true}}"),
        Ok(fields) => format!("{{{header},\"ok\":true,{fields}}}"),
        Err(err) => format!(r#"{{{header},"ok":false,"error":"{}"}}"#, escape(&err)),
    }
}

fn inspect_item(flea_path: &str) -> Result<MenuItem, String> {
    let path = Os::to_native(flea_path)
        .ok_or_else(|| "Menu selection requires an item path.".to_string())?;
    let meta = fs::symlink_metadata(&path)
        .map_err(|e| format!("Could not inspect {}: {e}", path.display()))?;
    let (kind_bits, mode_bits) = if meta.file_type().is_symlink() {
        (0o120000, 0o120777)
    } else if meta.is_dir() {
        (0o040000, 0o040755)
    } else {
        (0o100000, 0o100644)
    };
    Ok(MenuItem {
        flea_path: Os::to_wire(&path),
        path,
        kind_bits,
        mode_bits,
    })
}

fn properties_single(item: &MenuItem) -> Result<String, String> {
    let meta = fs::symlink_metadata(&item.path)
        .map_err(|e| format!("Could not inspect {}: {e}", item.path.display()))?;
    let is_symlink = meta.file_type().is_symlink();
    let is_dir = meta.is_dir();
    let kind = if is_symlink {
        "Symbolic link"
    } else if is_dir {
        "Directory"
    } else {
        "File"
    };
    let target = if is_symlink {
        fs::read_link(&item.path)
            .map(|p| Os::to_wire(&p))
            .unwrap_or_default()
    } else {
        String::new()
    };
    let modified = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let birth = meta
        .created()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_secs().to_string())
        .unwrap_or_else(|| "null".into());
    let owner = Os::user_name();
    let mode = format!("{:04o}", Os::mode(&item.path).unwrap_or(0o644));

    Ok(format!(
        r#""path":"{}","kind":"{kind}","directory":{is_dir},"symlink":{is_symlink},"target":"{}","bytes":{},"modified":{modified},"birth":{birth},"mode":"{mode}","owner":"{}","uid":0,"group":"","gid":0,"tags":[],"photo":null"#,
        escape(&item.flea_path),
        escape(&target),
        meta.len(),
        escape(&owner)
    ))
}

fn properties_multi(items: &[MenuItem]) -> Result<String, String> {
    let mut files = 0usize;
    let mut dirs = 0usize;
    let mut bytes = 0u64;
    for it in items {
        if let Ok(meta) = fs::symlink_metadata(&it.path) {
            if meta.is_dir() {
                dirs += 1;
            } else {
                files += 1;
                bytes = bytes.saturating_add(meta.len());
            }
        }
    }
    let mut parts = Vec::new();
    if dirs > 0 {
        parts.push(format!(
            "{dirs} {}",
            if dirs == 1 { "folder" } else { "folders" }
        ));
    }
    if files > 0 {
        parts.push(format!(
            "{files} {}",
            if files == 1 { "file" } else { "files" }
        ));
    }
    Ok(format!(
        r#""kinds":"{}","bytes":{bytes},"newest":"","oldest":"","partial":false,"done":true"#,
        escape(&parts.join(", "))
    ))
}
