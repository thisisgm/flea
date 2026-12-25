// Favourite edits operate on the latest state under the ui.json lock; GTK bookmarks are never opened.
use crate::jsondoc::{self, Json};
use crate::{uistate, uistore};
use std::borrow::Cow;
use std::io::Read;

pub fn command(args: &[String]) -> i32 {
    if args.len() != 3 {
        eprintln!("flea: --favourites takes one JSON operation");
        return 2;
    }
    let result = read_input(&args[2])
        .and_then(|input| {
            jsondoc::parse(&input)
                .map_err(|error| format!("favorites operation is not JSON ({})", error))
        })
        .and_then(|operation| {
            let store = uistore::Store::user()?;
            if operation.get("op").and_then(Json::as_str) == Some("inspect") {
                inspect(&store.read(), &operation)
            } else {
                store.transform(|state| changed(state, &operation))
            }
        });
    match result {
        Ok(state) => {
            print!("{}", jsondoc::render(&state));
            0
        }
        Err(error) => {
            eprintln!("flea: {}", error);
            2
        }
    }
}

// "-" reads the JSON operation from stdin so large lists stay off argv; inline JSON remains supported for scripts.
fn read_input(arg: &str) -> Result<Cow<'_, str>, String> {
    if arg != "-" {
        return Ok(Cow::Borrowed(arg));
    }
    read_bounded(std::io::stdin().lock(), uistore::MAX_BYTES).map(Cow::Owned)
}

fn read_bounded(reader: impl Read, limit: u64) -> Result<String, String> {
    let mut bytes = Vec::new();
    reader
        .take(limit.saturating_add(1))
        .read_to_end(&mut bytes)
        .map_err(|error| format!("favorites operation could not be read ({:?})", error.kind()))?;
    if bytes.len() as u64 > limit {
        return Err("favorites operation exceeds the size limit".into());
    }
    String::from_utf8(bytes).map_err(|_| "favorites operation is not UTF-8".into())
}

// The caller supplies only visible indices; one bounded metadata read per local favourite.
fn inspect(state: &Json, operation: &Json) -> Result<Json, String> {
    let records = state
        .get("places")
        .and_then(|places| places.get("favourites"))
        .and_then(Json::as_array)
        .unwrap_or(&[]);
    let indices = operation
        .get("indices")
        .and_then(Json::as_array)
        .ok_or("favorite inspection needs indices")?;
    const MAX_VISIBLE: usize = 128;
    if indices.len() > MAX_VISIBLE {
        return Err("too many favorites requested for one viewport".into());
    }
    let mut statuses = Vec::new();
    for item in indices {
        let number = item.as_f64().ok_or("favorite index must be a number")?;
        if number < 0.0 || number.fract() != 0.0 || number >= records.len() as f64 {
            continue;
        }
        let index = number as usize;
        let record = &records[index];
        let mut error = String::new();
        if let Some(path) = record.get("path").and_then(Json::as_str) {
            let local = if path == "~" || path.starts_with("~/") {
                std::env::var("HOME")
                    .ok()
                    .map(|home| format!("{}{}", home, &path[1..]))
            } else if path.starts_with('/') {
                Some(path.into())
            } else {
                None
            };
            if let Some(local) = local {
                match std::fs::metadata(&local) {
                    Ok(metadata) if metadata.is_dir() => {}
                    Ok(_) => error = "not a directory".into(),
                    Err(failure) => error = format!("unavailable ({:?})", failure.kind()),
                }
            }
        }
        statuses.push(Json::Obj(vec![
            ("index".into(), Json::Num(index.to_string())),
            ("record".into(), record.clone()),
            ("error".into(), Json::Str(error)),
        ]));
    }
    Ok(Json::Obj(vec![("statuses".into(), Json::Arr(statuses))]))
}

pub fn changed(state: &Json, operation: &Json) -> Result<Json, String> {
    let current = state
        .get("places")
        .and_then(|places| places.get("favourites"))
        .and_then(Json::as_array)
        .unwrap_or(&[]);
    let mut next = current.to_vec();
    match operation.get("op").and_then(Json::as_str) {
        Some("add") => {
            let record = operation
                .get("record")
                .ok_or("favorites add needs a record")?;
            let label = record
                .get("label")
                .and_then(Json::as_str)
                .ok_or("A favorite name must be text.")?;
            let path = record
                .get("path")
                .and_then(Json::as_str)
                .ok_or("A favorite path must be text.")?;
            if !label
                .chars()
                .any(|character| !character.is_whitespace() && !character.is_control())
            {
                return Err("A favorite name needs visible text.".into());
            }
            if !valid_path(path) {
                return Err(
                    "A favorite needs a full path, a path that starts with ~/, or a network address.".into(),
                );
            }
            // Issue 138, AksharP5: one place is one row, so a place the list holds is kept once.
            let home = crate::userfile::home().ok();
            let home = home.as_ref().map(|h| h.to_string_lossy());
            let target = resolved_under(home.as_deref(), path);
            if !next.iter().any(|held| same_place(held, home.as_deref(), &target)) {
                next.push(record.clone());
            }
        }
        Some(action @ ("remove" | "move" | "rename")) => {
            if operation.get("expected").and_then(Json::as_array) != Some(current) {
                return Err("Favorites changed in another window; try again.".into());
            }
            let index = index(operation, "index", next.len())?;
            match action {
                "remove" => {
                    next.remove(index);
                }
                "move" => {
                    let to = index_value(operation, "to")?;
                    if to >= next.len() {
                        return Err("favorite move destination is outside the list".into());
                    }
                    let record = next.remove(index);
                    next.insert(to, record);
                }
                _ => {
                    let label = operation
                        .get("label")
                        .and_then(Json::as_str)
                        .ok_or("A favorite name must be text.")?;
                    if label.trim().is_empty() {
                        return Err("A favorite name needs visible text.".into());
                    }
                    let record = next[index]
                        .as_object()
                        .ok_or("This favorite is damaged and cannot be renamed. Remove it instead.")?;
                    let mut record = record.to_vec();
                    if let Some(pair) = record.iter_mut().find(|(key, _)| key == "label") {
                        pair.1 = Json::Str(label.into());
                    } else {
                        record.push(("label".into(), Json::Str(label.into())));
                    }
                    next[index] = Json::Obj(record);
                }
            }
        }
        _ => return Err("unknown favorites operation".into()),
    }
    uistate::patched(
        state,
        &Json::Obj(vec![(
            "places".into(),
            Json::Obj(vec![("favourites".into(), Json::Arr(next))]),
        )]),
    )
}

fn index_value(operation: &Json, key: &str) -> Result<usize, String> {
    let value = operation
        .get(key)
        .and_then(Json::as_f64)
        .ok_or_else(|| format!("favorite {} must be an index", key))?;
    if value < 0.0 || value.fract() != 0.0 || value > usize::MAX as f64 {
        return Err(format!("favorite {} must be a non-negative integer", key));
    }
    Ok(value as usize)
}

fn index(operation: &Json, key: &str, len: usize) -> Result<usize, String> {
    let index = index_value(operation, key)?;
    if index >= len {
        return Err("favorite index is outside the list".into());
    }
    Ok(index)
}

// One directory however it is spelled, because the rail draws one row for it either way.
fn same_place(held: &Json, home: Option<&str>, target: &str) -> bool {
    match held.get("path").and_then(Json::as_str) {
        Some(saved) => resolved_under(home, saved) == target,
        None => false,
    }
}

// The rail's own spelling: with no home a tilde path stays as written rather than becoming another place.
fn resolved_under(home: Option<&str>, path: &str) -> String {
    let full = match (home, path.strip_prefix("~/")) {
        (Some(home), Some(rest)) => format!("{}/{}", home, rest),
        (Some(home), None) if path == "~" => home.to_string(),
        _ => path.to_string(),
    };
    let trimmed = full.trim_end_matches('/');
    if trimmed.is_empty() { full } else { trimmed.to_string() }
}

fn valid_path(path: &str) -> bool {
    if path.chars().any(char::is_control) {
        return false;
    }
    if path.starts_with('/') || path == "~" || path.starts_with("~/") {
        return true;
    }
    [
        // Every scheme ui/js/Protocols.js can build, ftps included: the dialog offers an FTPS chip,
        // and a location mounted through it could not be saved because this list had only ftp.
        "smb://", "sftp://", "ftp://", "ftps://", "dav://", "davs://", "afp://", "nfs://", "file://",
    ]
    .iter()
    .any(|scheme| {
        path.strip_prefix(scheme)
            .is_some_and(|rest| !rest.is_empty())
    })
}

#[cfg(test)]
#[path = "favourites_tests.rs"]
mod tests;
