use super::{read_document, Update};
use flea::jsondoc::Json;
use std::{
    io::Write,
    path::Path,
    process::{Command, Output, Stdio},
};

// Runs `flea --favourites -` with the JSON operation on stdin so large lists never hit Linux's 128 KiB argv cap.
pub(crate) fn run_favourites_cli(binary: &Path, wire: &str) -> std::io::Result<Output> {
    let mut cmd = Command::new(binary);
    cmd.args(["--favourites", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let mut child = cmd.spawn()?;
    let stdin = child.stdin.take();
    std::thread::scope(|scope| {
        if let Some(mut stdin) = stdin {
            scope.spawn(move || {
                let _ = stdin.write_all(wire.as_bytes());
            });
        }
        child.wait_with_output()
    })
}

pub(super) fn write(
    store: Option<&flea::uistore::Store>,
    binary: &Path,
    path: &Path,
    established: &mut bool,
    through: u64,
    patch: Json,
    operation: Option<Json>,
) -> Update {
    if let Some(store) = store {
        return write_in_process(
            store,
            path,
            established,
            through,
            &patch,
            operation.as_ref(),
        );
    }
    write_via_binary(
        binary,
        path,
        established,
        through,
        &patch,
        operation.as_ref(),
    )
}

fn write_in_process(
    store: &flea::uistore::Store,
    path: &Path,
    established: &mut bool,
    through: u64,
    patch: &Json,
    operation: Option<&Json>,
) -> Update {
    let Some(op) = operation else {
        return match store.update_preferences(patch) {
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
    };
    let rename = op.get("op").and_then(Json::as_str) == Some("rename");
    match store.transform(|state| flea::favourites::changed(state, op)) {
        Ok(document) => {
            *established = true;
            let document = if rename {
                // Another window may have saved after rename released the file lock.
                read_document(path)
                    .ok()
                    .flatten()
                    .map(|body| flea::uistate::from_file(&body))
            } else {
                Some(document)
            };
            match document {
                Some(document) => Update::Loaded {
                    document,
                    through,
                    saved: false,
                },
                None => Update::FavouriteCommitted { through },
            }
        }
        Err(error) => {
            eprintln!("flea: {error}");
            Update::FavouriteFailed {
                through,
                detail: error,
            }
        }
    }
}

fn write_via_binary(
    binary: &Path,
    path: &Path,
    established: &mut bool,
    through: u64,
    patch: &Json,
    operation: Option<&Json>,
) -> Update {
    let output = match operation {
        Some(op) => run_favourites_cli(binary, flea::jsondoc::render(op).trim_end()),
        None => {
            let mut cmd = Command::new(binary);
            cmd.args(["--ui-state", flea::jsondoc::render(patch).trim_end()]);
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                cmd.creation_flags(0x0800_0000);
            }
            cmd.output()
        }
    };
    let output = match output {
        Ok(output) => output,
        Err(error) => {
            let detail = format!("{} could not start: {error}", binary.display());
            eprintln!("flea: {detail}");
            return if operation.is_some() {
                Update::FavouriteFailed { through, detail }
            } else {
                Update::Failed {
                    through,
                    keep: true,
                }
            };
        }
    };
    let rename = operation.is_some_and(|op| op.get("op").and_then(Json::as_str) == Some("rename"));
    let succeeded = output.status.success();
    let document = succeeded
        .then(|| {
            // Another window may have saved after rename released the file lock.
            if rename {
                let body = read_document(path).ok().flatten()?;
                return Some(flea::uistate::from_file(&body));
            }
            // Sample response: {"places":{"favourites":[{"label":"Personal","path":"smb://host/share/"}]}}.
            flea::jsondoc::parse(&String::from_utf8_lossy(&output.stdout)).ok()
        })
        .flatten()
        .filter(|document| {
            operation.is_none()
                || document
                    .get("places")
                    .and_then(|places| places.get("favourites"))
                    .and_then(Json::as_array)
                    .is_some()
        });
    *established |= succeeded;
    match document {
        Some(document) => Update::Loaded {
            document,
            through,
            saved: operation.is_none(),
        },
        None if operation.is_some() && succeeded => Update::FavouriteCommitted { through },
        None if operation.is_some() => Update::FavouriteFailed {
            through,
            detail: {
                // Sample stderr: "flea: /fixture/ui.json could not be read, so no settings were written\n".
                let stderr = String::from_utf8_lossy(&output.stderr);
                let line = stderr.lines().next().unwrap_or_default().trim();
                line.strip_prefix("flea: ").unwrap_or(line).into()
            },
        },
        None => Update::Failed {
            through,
            keep: operation.is_none(),
        },
    }
}

#[cfg(test)]
#[path = "store_write_tests.rs"]
mod tests;
