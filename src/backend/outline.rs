//! Session expansions compose ordinary directory listings into one row numbering.
use super::{
    listing::Listing,
    state::State,
};
use crate::jsondoc::Json;
use flea::bytename::ExactText as _;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};

#[path = "outline_facts.rs"]
mod facts;
pub use facts::{watched, with_open, Opened};
#[cfg(test)]
#[path = "outline_facts_tests.rs"]
mod facts_tests;

#[path = "outline_expand.rs"]
mod expand;
pub(super) use expand::{expand, OpenPaths};

#[path = "outline_undo.rs"]
mod undo;
pub use undo::UNDONE;

#[path = "outline_order.rs"]
mod order;
pub use order::ordered;

#[derive(Default)]
pub struct Session {
    pub open: BTreeSet<PathBuf>,
    // Opens no adopted listing has drawn yet; an undo closes exactly these.
    asked: BTreeMap<PathBuf, undo::Asked>,
    asks: u64,
    pub disabled: bool,
    pub last: String,
}

// Sample input: {"c":"list","path":"/home/gm","first":350,"outlinePaths":["/home/gm/A"]}
fn object(line: &str) -> Vec<(String, Json)> {
    match crate::jsondoc::parse(line) {
        Ok(Json::Obj(fields)) => fields,
        _ => Vec::new(),
    }
}

fn set(fields: &mut Vec<(String, Json)>, key: &str, value: Json) {
    fields.retain(|(name, _)| name != key);
    fields.push((key.into(), value));
}

// render puts each member on its own line and escapes every string, so trimming lines drops only layout.
fn encode(fields: Vec<(String, Json)>) -> String {
    crate::jsondoc::render(&Json::Obj(fields))
        .lines()
        .map(str::trim)
        .collect()
}

impl Session {
    pub fn list(&mut self, line: &str) -> String {
        self.last = line.to_owned();
        let mut fields = object(line);
        let paths = if self.disabled {
            Vec::new()
        } else {
            self.open
                .iter()
                .map(|path| Json::Str(path.exact_text().into_owned()))
                .collect()
        };
        set(&mut fields, "outlinePaths", Json::Arr(paths));
        encode(fields)
    }

    // Sample input: {"c":"sort","by":"size","desc":true,"foldersFirst":true,"folderSize":"items"}
    pub fn sort(&mut self, line: &str) {
        let mut fields = object(&self.last);
        fields.retain(|(name, _)| name != "folderSize");
        for (key, value) in object(line) {
            if matches!(key.as_str(), "by" | "desc" | "foldersFirst" | "groupByKind" | "hiddenLast" | "folderSize") {
                set(&mut fields, &key, value);
            }
        }
        self.last = encode(fields);
    }
}

pub fn request(
    st: &mut State,
    rows: &[usize],
    anchor: Option<usize>,
    open: bool,
    enabled: Option<bool>,
    first: usize,
) -> Result<String, String> {
    if st.held != super::state::Held::List {
        return Err("open in place needs a folder listing".into());
    }
    let anchor = if let Some(&named) = rows.first() {
        // Marked rows outside the window's held rows arrive unchecked; a file or symlink is never is_dir, and with no folder among them the anchor's folder acts.
        let folder = |&row: &usize| row < st.listing.len() && st.listing.is_dir(row);
        let mut folders: Vec<usize> = rows.iter().copied().filter(folder).collect();
        if folders.is_empty() {
            folders.extend(anchor.filter(folder));
        }
        let Some(&lead) = folders.first() else {
            return Err(format!("row {named} is not a folder in this listing"));
        };
        for &row in &folders {
            let path = st.listing.path(&st.base, row);
            if open {
                st.outline.ask(path, st.generation);
            } else {
                st.outline.open.remove(&path);
                st.outline.asked.remove(&path);
            }
        }
        let at = st
            .listing
            .name(anchor.filter(|&row| row < st.listing.len()).unwrap_or(lead));
        // The re-list keeps the window's cursor row; a close that hides it selects the outermost folder closing over it.
        let select = folders
            .iter()
            .map(|&row| st.listing.name(row))
            .filter(|name| {
                !open
                    && at
                        .strip_prefix(name)
                        .is_some_and(|rest| rest.starts_with('/'))
            })
            .min_by_key(|name| name.len())
            .unwrap_or(at);
        Some(st.base.join(select))
    } else {
        let Some(enabled) = enabled else {
            return Err("an outline request names a row or enabled".into());
        };
        st.outline.disabled = !enabled;
        None
    };
    let mut fields = object(&st.outline.last);
    set(&mut fields, "c", Json::Str("list".into()));
    set(
        &mut fields,
        "path",
        Json::Str(st.base.exact_text().into_owned()),
    );
    set(&mut fields, "first", Json::Num(first.to_string()));
    // The last listing's select is stale here, and a select starts the first window at its row; its request number names an answer already given.
    fields.retain(|(name, _)| !matches!(name.as_str(), "select" | "pickerGen"));
    if let Some(anchor) = anchor {
        set(
            &mut fields,
            "select",
            Json::Str(anchor.exact_text().into_owned()),
        );
    }
    Ok(encode(fields))
}

// The re-list answers the outline line itself, so it echoes that line's own number when it names one.
pub fn numbered(mut relist: String, line: &str) -> String {
    if let Some(number) = crate::json::field_usize(line, "pickerGen") {
        relist.insert_str(relist.len() - 1, &format!(",\"pickerGen\":{number}"));
    }
    relist
}

#[cfg(test)]
thread_local! {
    static APPENDED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}
// How many rows this thread has written into a composed listing.
#[cfg(test)]
fn appended() -> usize {
    APPENDED.with(|rows| rows.get())
}

fn append(out: &mut Listing, from: &Listing, index: usize, prefix: &str) -> Option<usize> {
    #[cfg(test)]
    APPENDED.with(|rows| rows.set(rows.get() + 1));
    let owned;
    let name = if prefix.is_empty() {
        from.name(index)
    } else {
        owned = format!("{prefix}{}", from.name(index));
        &owned
    };
    let row = out.push_entry(name, from.is_dir(index), from.spans[index].is_symlink())?;
    if from.spans[index].rule_hidden() {
        out.spans[row].mark_hidden();
    }
    let off = out.spans[row].off;
    if let Some(meta) = from.gio_for(index) {
        out.gio_meta.push(super::listing::GioMeta {
            name_off: off,
            ..*meta
        });
    }
    let target = from.gio_target(from.spans[index].off);
    if !target.is_empty() {
        out.gio_targets.push(super::listing::GioTarget {
            name_off: off,
            target: target.to_owned(),
        });
    }
    Some(row)
}

// Sample input: {"c":"list","path":"/home/gm","outlinePaths":["/home/gm/A","/home/gm/A/B","/srv/C"]}
pub(super) fn open_paths(line: &str) -> BTreeSet<PathBuf> {
    crate::json::field_str_array(line, "outlinePaths")
        .into_iter()
        .map(flea::bytename::exact)
        .collect()
}

// The same refusal the listed folder reports: inotify works, yet this open folder got no watch.
pub fn watch_refused(fd: i32, wd: i32) -> bool {
    fd >= 0 && wd < 0
}

pub fn row_fields(listing: &Listing, index: usize) -> String {
    let name = listing.name(index);
    if listing.outline_open.is_empty() {
        return String::new();
    }
    format!(
        ",\"depth\":{},\"open\":{}",
        name.bytes().filter(|&c| c == b'/').count(),
        listing.outline_open.contains_key(name)
    )
}
