//! Session expansions compose ordinary directory listings into one row numbering.
use super::{
    dirsize::{Known, SortSizes},
    listing::Listing,
    state::State,
};
use crate::jsondoc::Json;
use flea::bytename::ExactText as _;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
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

    // Sample input: {"c":"sort","by":"size","desc":true,"foldersFirst":true,"anchor":"/home/gm/A"}
    pub fn sort(&mut self, line: &str) {
        let mut fields = object(&self.last);
        for (key, value) in object(line) {
            if matches!(
                key.as_str(),
                "by" | "desc" | "foldersFirst" | "groupByKind" | "hiddenLast"
            ) {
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

pub fn ordered(
    listing: &mut Listing,
    base: &Path,
    mime: &super::mime::Db,
    line: &str,
    known: &Known,
) -> Result<(f64, f64, SortSizes), &'static str> {
    let mut groups = std::collections::BTreeMap::<String, Listing>::new();
    for i in 0..listing.len() {
        let name = listing.name(i);
        // Sample input: "A", "A/b.txt" and "A/B/c.txt", grouped under "", "A" and "A/B".
        let (parent, leaf) = name.rsplit_once('/').unwrap_or(("", name));
        let group = match groups.get_mut(parent) {
            Some(group) => group,
            None => groups.entry(parent.to_owned()).or_insert_with(Listing::new),
        };
        let (before, meta_before, target_before) = (
            group.names.len(),
            group.gio_meta.len(),
            group.gio_targets.len(),
        );
        let Some(row) = append(group, listing, i, "") else {
            continue;
        };
        let span = &mut group.spans[row];
        span.off += (name.len() - leaf.len()) as u32;
        span.len = leaf.len() as u16;
        // Offsets remain stable for cached GIO metadata while the span names only its leaf.
        for meta in &mut group.gio_meta[meta_before..] {
            if meta.name_off == before as u32 {
                meta.name_off = span.off;
            }
        }
        for target in &mut group.gio_targets[target_before..] {
            if target.name_off == before as u32 {
                target.name_off = span.off;
            }
        }
    }
    let mut pass = 0.;
    let mut sort = 0.;
    let mut seeds = std::collections::BTreeMap::<String, SortSizes>::new();
    for (parent, group) in &mut groups {
        let (p, s, seed) = super::ordering::request_known(
            group,
            &base.join(flea::bytename::view(parent)),
            mime,
            line,
            known,
        )?;
        pass += p;
        sort += s;
        seeds.insert(parent.clone(), seed);
    }
    // Each group's walked sizes follow its rows into the one numbering, so the sizes answered after the sort need no walk of their own.
    fn flatten(
        parent: &str,
        groups: &std::collections::BTreeMap<String, Listing>,
        seeds: &std::collections::BTreeMap<String, SortSizes>,
        any_seed: bool,
        out: &mut Listing,
        sized: &mut SortSizes,
    ) {
        let Some(group) = groups.get(parent) else {
            return;
        };
        let prefix = if parent.is_empty() {
            String::new()
        } else {
            format!("{parent}/")
        };
        let seed = seeds.get(parent).filter(|seed| !seed.is_empty());
        let mut child_key = String::new();
        for i in 0..group.len() {
            if append(out, group, i, &prefix).is_none() {
                continue;
            }
            if any_seed {
                sized.push(seed.and_then(|seed| seed.get(i).copied().flatten()));
            }
            if group.is_dir(i) {
                let child = if prefix.is_empty() {
                    group.name(i)
                } else {
                    child_key.clear();
                    child_key.push_str(&prefix);
                    child_key.push_str(group.name(i));
                    &child_key
                };
                if groups.contains_key(child) {
                    flatten(child, groups, seeds, any_seed, out, sized);
                }
            }
        }
    }
    let any_seed = seeds.values().any(|seed| !seed.is_empty());
    let mut out = Listing::with_reserve(listing.names.len(), listing.len());
    let mut sized = if any_seed {
        Vec::with_capacity(listing.len())
    } else {
        Vec::new()
    };
    out.keep_base(listing);
    out.outline_open = std::mem::take(&mut listing.outline_open);
    out.outline_watches = std::mem::take(&mut listing.outline_watches);
    flatten("", &groups, &seeds, any_seed, &mut out, &mut sized);
    *listing = out;
    if sized.iter().all(Option::is_none) {
        sized.clear();
    }
    Ok((pass, sort, sized))
}
