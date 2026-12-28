//! `flea --ui-state` and `flea --favourites`: the window's stores, read and changed from the command line.
use super::platform::{same_text, Os, Platform};
use super::wire::{number, text};
use crate::jsondoc::Json;
use std::fs;

pub fn ui_state(patch: Option<&str>) -> i32 {
    let store = match crate::uistore::Store::user() {
        Ok(s) => s,
        Err(e) => {
            eprintln!("flea: {e}");
            return 2;
        }
    };
    let state = match patch {
        None => store.read(),
        Some(raw) => match crate::jsondoc::parse(raw)
            .map_err(|e| format!("the ui.json patch is not JSON ({e})"))
            .and_then(|p| store.update_preferences(&p))
        {
            Ok(next) => next,
            Err(e) => {
                eprintln!("flea: {e}");
                return 2;
            }
        },
    };
    print!("{}", crate::jsondoc::render(&state));
    0
}

pub fn favourites(raw_op: &str) -> i32 {
    let Ok(op_doc) = crate::jsondoc::parse(raw_op) else {
        eprintln!("flea: favourites operation is not valid JSON");
        return 2;
    };
    let store = match crate::uistore::Store::user() {
        Ok(s) => s,
        Err(e) => {
            eprintln!("flea: {e}");
            return 2;
        }
    };
    let op = text(&op_doc, "op").unwrap_or("");
    if op == "inspect" {
        let state = store.read();
        let records = state
            .get("places")
            .and_then(|p| p.get("favourites"))
            .and_then(Json::as_array)
            .unwrap_or(&[]);
        let mut statuses = Vec::new();
        if let Some(Json::Arr(indices)) = op_doc.get("indices") {
            for item in indices.iter().take(128) {
                let Some(idx) = item.as_f64().map(|n| n as usize) else {
                    continue;
                };
                let Some(rec) = records.get(idx) else {
                    continue;
                };
                let mut err = String::new();
                if let Some(p) = rec.get("path").and_then(Json::as_str)
                    && let Some(wp) = Os::to_native(p)
                {
                    match fs::metadata(&wp) {
                        Ok(m) if m.is_dir() => {}
                        Ok(_) => err = "not a directory".into(),
                        Err(e) => err = format!("unavailable ({:?})", e.kind()),
                    }
                }
                statuses.push(Json::Obj(vec![
                    ("index".into(), Json::Num(idx.to_string())),
                    ("record".into(), rec.clone()),
                    ("error".into(), Json::Str(err)),
                ]));
            }
        }
        print!(
            "{}",
            crate::jsondoc::render(&Json::Obj(vec![("statuses".into(), Json::Arr(statuses))]))
        );
        return 0;
    }

    let result = store.transform(|state| {
        let current = state
            .get("places")
            .and_then(|p| p.get("favourites"))
            .and_then(Json::as_array)
            .unwrap_or(&[]);
        let mut next = current.to_vec();
        match op {
            "add" => {
                let path = text(&op_doc, "path").unwrap_or("").to_string();
                let label = text(&op_doc, "label").map(String::from).unwrap_or_else(|| {
                    path.trim_end_matches('/')
                        .rsplit('/')
                        .next()
                        .unwrap_or(&path)
                        .to_string()
                });
                if !path.is_empty()
                    && !next.iter().any(|r| {
                        r.get("path")
                            .and_then(Json::as_str)
                            .is_some_and(|p| same_text(p, &path))
                    })
                {
                    next.push(Json::Obj(vec![
                        ("label".into(), Json::Str(label)),
                        ("path".into(), Json::Str(path)),
                    ]));
                }
            }
            "remove" => {
                if let Some(idx) = number(&op_doc, "index").map(|i| i as usize) {
                    if idx < next.len() {
                        next.remove(idx);
                    }
                } else if let Some(path) = text(&op_doc, "path") {
                    next.retain(|r| {
                        r.get("path")
                            .and_then(Json::as_str)
                            .is_none_or(|p| !same_text(p, path))
                    });
                }
            }
            "rename" => {
                if let (Some(idx), Some(label)) = (
                    number(&op_doc, "index").map(|i| i as usize),
                    text(&op_doc, "label"),
                ) && let Some(Json::Obj(fields)) = next.get_mut(idx)
                {
                    fields.retain(|(k, _)| k != "label");
                    fields.insert(0, ("label".into(), Json::Str(label.to_string())));
                }
            }
            "reorder" => {
                if let (Some(from), Some(to)) = (
                    number(&op_doc, "from").map(|i| i as usize),
                    number(&op_doc, "to").map(|i| i as usize),
                ) && from < next.len()
                    && to < next.len()
                {
                    let item = next.remove(from);
                    next.insert(to, item);
                }
            }
            _ => return Err(format!("unknown favourites op '{op}'")),
        }
        let mut root = match state.clone() {
            Json::Obj(fields) => fields,
            _ => Vec::new(),
        };
        let mut places = root
            .iter()
            .find(|(k, _)| k == "places")
            .and_then(|(_, v)| match v {
                Json::Obj(f) => Some(f.clone()),
                _ => None,
            })
            .unwrap_or_default();
        places.retain(|(k, _)| k != "favourites");
        places.push(("favourites".into(), Json::Arr(next)));
        root.retain(|(k, _)| k != "places");
        root.push(("places".into(), Json::Obj(places)));
        Ok(Json::Obj(root))
    });
    match result {
        Ok(doc) => {
            print!("{}", crate::jsondoc::render(&doc));
            0
        }
        Err(e) => {
            eprintln!("flea: {e}");
            2
        }
    }
}
