//! The Trash view's requests over whatever bin the OS keeps.
use super::kinds::Kind;
use super::platform::{path_key, Os, Platform, TrashItem};
use super::transfer::unique;
use super::tree;
use super::wire::{flag, number, quoted, text, texts};
use crate::json::escape;
use crate::jsondoc::Json;
use std::collections::{HashMap, HashSet};
use std::io;
use std::path::PathBuf;

struct Row {
    uri: String,
    original: String,
    item: TrashItem,
}

struct Prepared {
    token: u64,
    all: bool,
    uris: HashSet<String>,
    excluded: HashSet<String>,
}

#[derive(Default)]
pub struct Browser {
    rows: Vec<Row>,
    token: u64,
    selection: u64,
    prepared: Option<Prepared>,
}

fn scan() -> Vec<TrashItem> {
    let mut items = Os::trash_items();
    items.sort_by(|a, b| {
        b.deleted_unix
            .cmp(&a.deleted_unix)
            .then_with(|| a.original.cmp(&b.original))
    });
    items
}

/// The latest item trashed from each path.
pub fn newest_by_original() -> HashMap<String, TrashItem> {
    let mut newest = HashMap::new();
    for item in scan() {
        newest.entry(path_key(&item.original)).or_insert(item);
    }
    newest
}

/// Puts an item back, beside whatever has taken its place since. Answers where it landed.
pub fn restore(item: &TrashItem) -> io::Result<PathBuf> {
    let missing = || io::Error::other("the original location is unknown");
    let parent = item.original.parent().ok_or_else(missing)?;
    std::fs::create_dir_all(parent)?;
    let target = if item.original.symlink_metadata().is_err() {
        item.original.clone()
    } else {
        let name = PathBuf::from(item.original.file_name().ok_or_else(missing)?);
        unique(parent, &name, &HashSet::new(), |stem, n| {
            format!("{stem} (restored {n})")
        })
        .ok_or_else(missing)?
    };
    tree::relocate(&item.data, &target)?;
    if let Some(info) = &item.info {
        let _ = std::fs::remove_file(info);
    }
    Ok(target)
}

/// Sample input: 1766860800 answers "2025-12-27T18:40:00".
fn iso(secs: i64) -> String {
    let secs = secs.max(0);
    let (days, rem) = (secs / 86_400 + 719_468, secs % 86_400);
    let era = days / 146_097;
    let doe = days - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}",
        rem / 3_600,
        rem % 3_600 / 60,
        rem % 60
    )
}

impl Row {
    fn identity(&self) -> String {
        let name = self
            .item
            .data
            .file_name()
            .unwrap_or_default()
            .to_string_lossy();
        format!("{}:{}:{name}", self.item.deleted_unix, self.item.size)
    }

    fn leaf(&self) -> String {
        self.item
            .original
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    }

    fn json(&self) -> String {
        format!(
            r#"{{"uri":"{}","original":"{}","size":{},"deleted":"{}","directory":{},"icon":"{}","identity":"{}","bulkSelected":false,"storageClass":""}}"#,
            escape(&self.uri),
            escape(&self.original),
            self.item.size,
            iso(self.item.deleted_unix),
            self.item.directory,
            Kind::of(&self.leaf(), self.item.directory).icon(),
            escape(&self.identity()),
        )
    }
}

impl Browser {
    fn scan(&mut self) {
        self.rows = scan()
            .into_iter()
            .map(|item| Row {
                uri: format!(
                    "trash:///{}",
                    Os::to_wire(&item.data).trim_start_matches('/')
                ),
                original: Os::to_wire(&item.original),
                item,
            })
            .collect();
    }

    fn ready(&mut self) {
        if self.rows.is_empty() {
            self.scan();
        }
    }

    fn next(&mut self) -> u64 {
        self.token += 1;
        self.token
    }

    fn window(&self, doc: &Json) -> String {
        let total = self.rows.len();
        let start = (number(doc, "start").unwrap_or(0) as usize).min(total);
        let count = number(doc, "count").unwrap_or(100) as usize;
        let rows: Vec<String> = self.rows[start..]
            .iter()
            .take(count)
            .map(Row::json)
            .collect();
        format!(
            r#""total":{total},"start":{start},"rows":[{}],"selectionToken":{},"selectionCount":{total},"selectionStale":false"#,
            rows.join(","),
            self.selection
        )
    }

    fn chosen<'a>(
        &'a self,
        all: bool,
        uris: &'a HashSet<String>,
        excluded: &'a HashSet<String>,
    ) -> impl Iterator<Item = &'a Row> {
        self.rows.iter().filter(move |row| {
            if all {
                !excluded.contains(&row.uri)
            } else {
                uris.contains(&row.uri)
            }
        })
    }

    fn asked(doc: &Json) -> (bool, HashSet<String>, HashSet<String>) {
        let set = |key| texts(doc, key).map(String::from).collect();
        let all = flag(doc, "all").unwrap_or(false) || flag(doc, "emptyTrash").unwrap_or(false);
        (all, set("uris"), set("exclude"))
    }

    pub fn handle(&mut self, doc: &Json) -> String {
        let id = number(doc, "id").unwrap_or(0);
        let op = text(doc, "op").unwrap_or("list");
        let fields = match op {
            "list" => {
                self.scan();
                let known: HashSet<&str> = self.rows.iter().map(|row| row.uri.as_str()).collect();
                let present = quoted(texts(doc, "uris").filter(|uri| known.contains(uri)));
                format!(r#"{},"present":[{present}]"#, self.window(doc))
            }
            "window" => self.window(doc),
            "summary" => {
                self.ready();
                let bytes = self
                    .rows
                    .iter()
                    .fold(0u64, |sum, row| sum.saturating_add(row.item.size));
                format!(r#""bytes":{bytes},"partial":false"#)
            }
            "select" => {
                self.ready();
                let all = flag(doc, "all").unwrap_or(false);
                self.selection = if all { self.next() } else { 0 };
                let count = if all { self.rows.len() } else { 0 };
                format!(
                    r#""selectionToken":{},"selectionCount":{count}"#,
                    self.selection
                )
            }
            "prepare" => {
                self.scan();
                let (all, uris, excluded) = Self::asked(doc);
                let (count, bytes) = self
                    .chosen(all, &uris, &excluded)
                    .fold((0usize, 0u64), |(n, sum), row| {
                        (n + 1, sum.saturating_add(row.item.size))
                    });
                let token = self.next();
                self.prepared = Some(Prepared {
                    token,
                    all,
                    uris,
                    excluded,
                });
                format!(
                    r#""token":{token},"all":{all},"count":{count},"bytes":{bytes},"partial":false"#
                )
            }
            "check" => {
                let token = number(doc, "token").unwrap_or(0);
                format!(
                    r#""valid":{}"#,
                    self.prepared.as_ref().is_some_and(|p| p.token == token)
                )
            }
            "cancel" => {
                self.prepared = None;
                if flag(doc, "clearSelection").unwrap_or(false) {
                    self.selection = 0;
                }
                String::new()
            }
            "restore" => {
                self.ready();
                let (all, uris, excluded) = Self::asked(doc);
                let results = self
                    .chosen(all, &uris, &excluded)
                    .map(|row| (row, restore(&row.item).err()));
                let fields = tally(results);
                self.scan();
                fields
            }
            "delete" => {
                self.ready();
                let token = number(doc, "token").unwrap_or(0);
                let (all, uris, excluded) = match self
                    .prepared
                    .take()
                    .filter(|p| token == 0 || p.token == token)
                {
                    Some(p) => (p.all, p.uris, p.excluded),
                    None => Self::asked(doc),
                };
                let fields = if all && excluded.is_empty() {
                    let error = Os::trash_empty().err().map(|e| e.to_string());
                    tally(
                        self.rows
                            .iter()
                            .map(|row| (row, error.clone().map(io::Error::other))),
                    )
                } else {
                    let rows: Vec<&Row> = self.chosen(all, &uris, &excluded).collect();
                    let data: Vec<PathBuf> = rows.iter().map(|row| row.item.data.clone()).collect();
                    let mut errors: Vec<Option<io::Error>> = rows.iter().map(|_| None).collect();
                    for failure in tree::delete(&data) {
                        errors[failure.item].get_or_insert(io::Error::other(failure.error));
                    }
                    // The sidecar stays with an item that would not go, so it can still be restored.
                    let infos: Vec<PathBuf> = rows
                        .iter()
                        .zip(&errors)
                        .filter(|(_, error)| error.is_none())
                        .filter_map(|(row, _)| row.item.info.clone())
                        .collect();
                    tree::delete(&infos);
                    tally(rows.into_iter().zip(errors))
                };
                self.scan();
                crate::heap::give_back();
                fields
            }
            _ => String::new(),
        };
        let comma = if fields.is_empty() { "" } else { "," };
        format!(
            r#"{{"t":"trashbrowse","id":{id},"op":"{}","ok":true{comma}{fields}}}"#,
            escape(op)
        )
    }
}

fn tally<'a>(results: impl Iterator<Item = (&'a Row, Option<io::Error>)>) -> String {
    let mut done = 0usize;
    let mut failures = Vec::new();
    for (row, error) in results {
        match error {
            None => done += 1,
            Some(error) => failures.push(format!(
                r#"{{"uri":"{}","identity":"{}","name":"{}","error":"{}"}}"#,
                escape(&row.uri),
                escape(&row.identity()),
                escape(&row.leaf()),
                escape(&error.to_string())
            )),
        }
    }
    format!(
        r#""done":{done},"failed":{},"failures":[{}],"skipped":0,"cancelled":false,"leftover":0"#,
        failures.len(),
        failures.join(",")
    )
}
