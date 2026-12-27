// The drop shelf's own state, and the single-use token a drag out of it carries. The bar widget
// reads shelf.json and never writes it; every write is here, under the same lock discipline ui.json
// takes. DragOut rule 1: no row index crosses the process boundary, only a token bound to entries.
use crate::error::io_message;
use crate::jsondoc::{self, Json};
use crate::uistore;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const DIR: &str = "omarchy/flea-shelf";
const PILE: &str = "shelf.json";
const DRAGS: &str = "drags.json";
const DRAGS_LOCK: &str = "drags.json.lock";
const PILE_LOCK: &str = "shelf.json.lock";

pub struct Shelf {
    pile: PathBuf,
    pile_lock: PathBuf,
    // The drag half of the shelf is src/shelfdrag.rs, which is where these two are used.
    pub(crate) drags: PathBuf,
    pub(crate) lock: PathBuf,
}

impl Shelf {
    pub fn user() -> Result<Shelf, String> {
        Ok(Shelf::at(&uistore::state_home()?))
    }

    pub fn at(state_dir: &Path) -> Shelf {
        let dir = state_dir.join(DIR);
        Shelf {
            pile: dir.join(PILE),
            pile_lock: dir.join(PILE_LOCK),
            drags: dir.join(DRAGS),
            lock: dir.join(DRAGS_LOCK),
        }
    }

    // Read by this file's own tests and by Settings > Plugins, which lists the pins.
    pub fn pile_file(&self) -> &Path {
        &self.pile
    }

    // Never fails: the bar draws an empty shelf for a file that is missing or unreadable, and so does this.
    #[cfg(test)]
    pub fn pile(&self) -> Vec<String> {
        let text = match fs::read_to_string(&self.pile) {
            Ok(text) => text,
            Err(_) => return Vec::new(),
        };
        let doc = match jsondoc::parse(&text) {
            Ok(doc) => doc,
            Err(_) => return Vec::new(),
        };
        let items = match doc.get("items").and_then(Json::as_array) {
            Some(items) => items,
            None => return Vec::new(),
        };
        items.iter().filter_map(|item| item.get("path").and_then(Json::as_str)).map(String::from).collect()
    }

    // Only successful moves consume references. Pinned references follow the landed path.
    pub fn settle(&self, moved: &[String]) -> Result<(), String> {
        self.settle_move(moved, &[])
    }

    pub(crate) fn settle_move(&self, moved: &[String], followed: &[(String, String)]) -> Result<(), String> {
        if moved.is_empty() {
            return Ok(());
        }
        let gone: HashSet<&str> = moved.iter().map(String::as_str).collect();
        let mut targets = HashMap::with_capacity(followed.len());
        for (from, to) in followed {
            targets.entry(from.as_str()).or_insert(to.as_str());
        }
        self.write_pile(|items| {
            items.into_iter().filter_map(|item| {
                let path = item.get("path").and_then(Json::as_str)?;
                if !gone.contains(path) {
                    return Some(item);
                }
                if !is_pinned(&item) {
                    return None;
                }
                if let Some(to) = targets.get(path).filter(|to| **to != path) {
                    Some(with_path(&item, to))
                } else {
                    Some(item)
                }
            }).collect()
        })
    }

    // Trash takes a reference out of the pile whether or not it is pinned: a trashed pinned row has no file left to keep.
    pub fn remove(&self, gone: &[String]) -> Result<(), String> {
        if gone.is_empty() {
            return Ok(());
        }
        let gone: HashSet<&str> = gone.iter().map(String::as_str).collect();
        self.write_pile(|items| {
            items
                .into_iter()
                .filter(|item| match item.get("path").and_then(Json::as_str) {
                    Some(path) => !gone.contains(path),
                    None => true,
                })
                .collect()
        })
    }

    // Which of the paths the shelf holds are pinned, which is what a move has to re-point.
    pub fn pinned_among(&self, paths: &[String]) -> Vec<String> {
        if paths.is_empty() {
            return Vec::new();
        }
        let doc = crate::persistdoc::read_pile(&self.pile).unwrap_or_else(|_| crate::persistdoc::empty());
        let asked: HashSet<&str> = paths.iter().map(String::as_str).collect();
        doc.get("items")
            .and_then(Json::as_array)
            .unwrap_or(&[])
            .iter()
            .filter(|item| is_pinned(item))
            .filter_map(|item| item.get("path").and_then(Json::as_str))
            .filter(|path| asked.contains(path))
            .map(String::from)
            .collect()
    }

    // Main rule 10: a pinned row is always there. The flag rides the pile's own entry, so the bar's
    // reader needs no second file, and pinning a path the shelf is not holding puts it on first.
    // An unpin never stats the file: a pinned row whose file was deleted outside Flea is exactly the
    // row that has to be unpinnable, and settle will not drop it while the flag is on.
    pub fn pin(&self, paths: &[String], pinned: bool) -> Result<(), String> {
        let mut entries = Vec::with_capacity(paths.len());
        for path in paths {
            match item_of(path) {
                Ok(entry) => entries.push(entry),
                Err(e) if pinned => return Err(e),
                Err(_) => entries.push(Json::Obj(vec![
                    ("path".to_string(), Json::Str(absolute_or(path))),
                    ("folder".to_string(), Json::Bool(false)),
                ])),
            }
        }
        self.write_pile(move |mut items| {
            // None marks a path already updated or appended in this batch; dups covers hand-edited duplicate rows.
            let mut by_path: HashMap<String, Option<usize>> = HashMap::with_capacity(items.len());
            let mut dups: HashMap<String, Vec<usize>> = HashMap::new();
            for (idx, item) in items.iter().enumerate() {
                if let Some(path) = item.get("path").and_then(Json::as_str) {
                    if by_path.contains_key(path) {
                        dups.entry(path.to_string()).or_default().push(idx);
                    } else {
                        by_path.insert(path.to_string(), Some(idx));
                    }
                }
            }
            for entry in entries {
                let Some(path) = entry.get("path").and_then(Json::as_str) else {
                    continue;
                };
                if let Some(slot) = by_path.get_mut(path) {
                    if let Some(first) = slot.take() {
                        items[first] = with_pinned(&items[first], pinned);
                        if let Some(more) = dups.remove(path) {
                            for idx in more {
                                items[idx] = with_pinned(&items[idx], pinned);
                            }
                        }
                    }
                } else if pinned {
                    by_path.insert(path.to_string(), None);
                    items.push(with_pinned(&entry, true));
                }
            }
            items
        })
    }

    // SettingsRest rule 4: the panel orders the pins, which is a move within the pile's own pinned
    // entries; the loose entries keep their places.
    pub fn order(&self, path: &str, to: usize) -> Result<(), String> {
        let wanted = path.to_string();
        self.write_pile(move |items| {
            let slots: Vec<usize> = (0..items.len()).filter(|at| is_pinned(&items[*at])).collect();
            let named = |at: &&usize| items[**at].get("path").and_then(Json::as_str) == Some(wanted.as_str());
            let from = match slots.iter().position(|at| named(&at)) {
                Some(at) if to < slots.len() => at,
                _ => return items,
            };
            let mut pinned: Vec<Json> = slots.iter().map(|at| items[*at].clone()).collect();
            let moved = pinned.remove(from);
            pinned.insert(to, moved);
            let mut out = items;
            for (slot, item) in slots.into_iter().zip(pinned) {
                out[slot] = item;
            }
            out
        })
    }

    // Rule 10 again: Move on a pinned row moves the file and the pin follows it to the new path.
    pub fn repoint(&self, moved: &[(String, String)]) -> Result<(), String> {
        if moved.is_empty() {
            return Ok(());
        }
        // Keep the first mapping for any repeated source path, matching linear find().
        let mut targets: HashMap<&str, &str> = HashMap::with_capacity(moved.len());
        for (from, to) in moved {
            targets.entry(from.as_str()).or_insert(to.as_str());
        }
        self.write_pile(|items| {
            items
                .into_iter()
                .map(|item| {
                    let path = item.get("path").and_then(Json::as_str).unwrap_or_default();
                    match targets.get(path) {
                        Some(to) => with_path(&item, to),
                        None => item,
                    }
                })
                .collect()
        })
    }

    // Actions rule 6: Add to shelf is the same call a drop makes, and a path the shelf already holds
    // is not added twice, because what the shelf holds is a reference and not a copy.
    pub fn add(&self, paths: &[String]) -> Result<(), String> {
        let mut entries = Vec::with_capacity(paths.len());
        for path in paths {
            entries.push(item_of(path)?);
        }
        self.write_pile(move |mut items| {
            let mut held: HashSet<String> = items
                .iter()
                .filter_map(|item| item.get("path").and_then(Json::as_str).map(String::from))
                .collect();
            for entry in entries {
                let keep = match entry.get("path").and_then(Json::as_str) {
                    Some(path) => held.insert(path.to_string()),
                    None => true,
                };
                if keep {
                    items.push(entry);
                }
            }
            items
        })
    }

    // Summon: clearing takes the whole pile out and hands it back, so the caller can keep it as the
    // last pile. Read and write are one locked step, or a drop landing meanwhile would be lost.
    pub fn clear(&self) -> Result<Vec<Json>, String> {
        let mut taken = Vec::new();
        self.write_pile(|items| {
            taken = items;
            Vec::new()
        })?;
        Ok(taken)
    }

    // And putting one back: what the pile was comes back, so a pile that was not empty becomes the
    // last pile in its turn rather than disappearing under the one being restored.
    pub fn put(&self, pile: Vec<Json>) -> Result<Vec<Json>, String> {
        let mut was = Vec::new();
        self.write_pile(|items| {
            was = items;
            pile
        })?;
        Ok(was)
    }

    // Every write of the pile goes through one lock, so a click that adds and a move that settles
    // cannot land on top of each other.
    fn write_pile(&self, change: impl FnOnce(Vec<Json>) -> Vec<Json>) -> Result<(), String> {
        let dir = self.pile.parent().ok_or("the shelf has no folder to write in")?;
        uistore::make_dir(dir)?;
        let lock = uistore::take_lock(&self.pile_lock)?;
        let written = self.held().and_then(|held| {
            let next = change(held.clone());
            if next == held {
                return Ok(());
            }
            let next = Json::Obj(vec![("items".to_string(), Json::Arr(next))]);
            uistore::replace(&self.pile, &jsondoc::render(&next))
        });
        uistore::unlock(&lock).map_err(|e| format!("{} could not be unlocked: {}", self.pile_lock.display(), io_message(&e)))?;
        written
    }

    // Sample input, the whole of shelf.json:
    // {"items":[{"path":"/home/gm/Work/a.txt","folder":false,"pinned":true}]}
    // Absent, empty or blank is an empty pile; anything unreadable, unparsable or not a pile is never written over.
    pub(crate) fn held(&self) -> Result<Vec<Json>, String> {
        let doc = crate::persistdoc::read_pile(&self.pile)?;
        Ok(doc.get("items").and_then(Json::as_array).map(<[Json]>::to_vec).unwrap_or_default())
    }

}

pub fn is_pinned(item: &Json) -> bool {
    item.get("pinned").and_then(Json::as_bool) == Some(true)
}

// An entry with one field changed, because a pile entry is rewritten rather than edited in place.
fn with_pinned(item: &Json, pinned: bool) -> Json {
    rebuilt(item, |name| name != "pinned", vec![("pinned".to_string(), Json::Bool(pinned))])
}

fn with_path(item: &Json, path: &str) -> Json {
    rebuilt(item, |name| name != "path", vec![("path".to_string(), Json::Str(path.to_string()))])
}

fn rebuilt(item: &Json, keep: impl Fn(&str) -> bool, mut added: Vec<(String, Json)>) -> Json {
    let mut fields: Vec<(String, Json)> = match item {
        Json::Obj(fields) => fields.iter().filter(|(name, _)| keep(name)).cloned().collect(),
        _ => Vec::new(),
    };
    fields.append(&mut added);
    Json::Obj(fields)
}

// std::path::absolute, with Flea's own sentence for an empty path.
pub(crate) fn absolute(path: &str) -> std::io::Result<PathBuf> {
    if path.is_empty() {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidInput, "an empty path has no absolute form"));
    }
    std::path::absolute(flea::bytename::view(path))
}

// A pile entry: the path the shelf holds and whether the card draws it as a folder. The size is not
// recorded, because the card asks for it per drawn row and a folder's answer goes stale on its own.
fn item_of(path: &str) -> Result<Json, String> {
    let full = absolute(path).map_err(|e| format!("{} could not be read: {}", path, io_message(&e)))?;
    let meta = fs::symlink_metadata(&full).map_err(|e| format!("{} could not be read: {}", path, io_message(&e)))?;
    Ok(Json::Obj(vec![
        ("path".to_string(), Json::Str(flea::bytename::path_text(&full).into_owned())),
        ("folder".to_string(), Json::Bool(meta.is_dir())),
    ]))
}

// The path as the pile spells it, and the caller's own spelling when it cannot be resolved at all.
fn absolute_or(path: &str) -> String {
    absolute(path).map(|p| flea::bytename::path_text(&p).into_owned()).unwrap_or_else(|_| path.to_string())
}

pub fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

// Main rule 4's budget: the card asks about one path it is drawing, so this answers one path. A
// directory takes the listing's own bounded walk, which is why a floor comes back marked partial and
// the card draws it with the same > prefix a list row does.
pub fn size_of(path: &str) -> Result<(u64, bool), String> {
    let exact = flea::bytename::view(path);
    let meta = fs::symlink_metadata(&exact).map_err(|e| format!("{} could not be read: {}", path, io_message(&e)))?;
    if meta.is_dir() {
        let walked = crate::backend::dirsize::walk(&exact);
        return Ok((walked.bytes, walked.partial));
    }
    Ok((meta.len(), false))
}

#[cfg(test)]
#[path = "shelf_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "shelf_absolute_tests.rs"]
mod absolute_tests;
