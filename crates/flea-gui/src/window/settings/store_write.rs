use super::{read_document, Update};
use flea::jsondoc::Json;
use std::{path::Path, process::Command};

pub(super) fn write(
    store: Option<&flea::uistore::Store>,
    binary: &Path,
    path: &Path,
    established: &mut bool,
    through: u64,
    patch: Json,
    operation: Option<Json>,
) -> Update {
    if let (None, Some(store)) = (&operation, &store) {
        return match store.update_preferences(&patch) {
            Ok(document) => {
                *established = true;
                Update::Loaded {
                    document,
                    through,
                    saved: true,
                }
            }
            Err(error) => {
                eprintln!("flea: {error}");
                Update::Failed {
                    through,
                    keep: true,
                }
            }
        };
    }
    let (mode, value) = match &operation {
        Some(op) => ("--favourites", op),
        None => ("--ui-state", &patch),
    };
    let output = Command::new(binary)
        .args([mode, flea::jsondoc::render(value).trim_end()])
        .output();
    let rename = operation
        .as_ref()
        .is_some_and(|op| op.get("op").and_then(Json::as_str) == Some("rename"));
    let document = output
        .as_ref()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| {
            // Another window may have saved after rename released the file lock.
            if rename {
                let body = read_document(path).ok().flatten()?;
                return Some(flea::uistate::from_file(&body));
            }
            // Sample response: {"places":{"favourites":[{"label":"Personal","path":"smb://host/share/"}]}}.
            flea::jsondoc::parse(&String::from_utf8_lossy(&o.stdout)).ok()
        })
        .filter(|document| {
            operation.is_none()
                || document
                    .get("places")
                    .and_then(|places| places.get("favourites"))
                    .and_then(Json::as_array)
                    .is_some()
        });
    *established |= output.as_ref().is_ok_and(|output| output.status.success());
    match document {
        Some(document) => Update::Loaded {
            document,
            through,
            saved: operation.is_none(),
        },
        None if operation.is_some()
            && output.as_ref().is_ok_and(|output| output.status.success()) =>
        {
            Update::FavouriteCommitted { through }
        }
        None if operation.is_some() => Update::FavouriteFailed {
            through,
            detail: output.as_ref().ok().map_or_else(String::new, |output| {
                // Sample stderr: "flea: /fixture/ui.json could not be read, so no settings were written\n".
                let stderr = String::from_utf8_lossy(&output.stderr);
                let line = stderr.lines().next().unwrap_or_default().trim();
                line.strip_prefix("flea: ").unwrap_or(line).into()
            }),
        },
        None => Update::Failed {
            through,
            keep: operation.is_none(),
        },
    }
}
