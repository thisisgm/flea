// Open With over several selected files: the applications every selected type names, and the launches one choice makes.
use flea::bytename::ExactText as _;
use super::menu_actions::{application_entries, Selected};
use super::menu_registry::{self, Application, Registry};
use super::trashmanifest::Cancellation;
use crate::json::{escape, field_str};
use std::ffi::OsString;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use types::NameTypes;

#[cfg(test)]
#[path = "menu_types_table.rs"]
pub(crate) mod table;
#[path = "menu_types.rs"]
mod types;

// One gio info names the type of each file it is given; a bounded batch keeps its argument list short.
const BATCH: usize = 256;

pub(super) fn perform(
    op: &str,
    items: &[Selected],
    line: &str,
    registry: &Registry,
    cancel: &Cancellation,
) -> Result<String, String> {
    if op == "applications" {
        let apps = catalogue(registry, items, cancel)?;
        return Ok(format!(
            r#""applications":[{}],"installed":[]"#,
            application_entries(&apps)
        ));
    }
    let paths: Vec<&Path> = items.iter().map(|item| item.path.as_path()).collect();
    let app = menu_registry::resolve(&field_str(line, "application").unwrap_or_default(), cancel)?;
    let current = |range: std::ops::Range<usize>| {
        items[range].iter().try_for_each(|item| {
            cancel.check()?;
            item.current()?;
            cancel.note_progress();
            Ok(())
        })
    };
    launch(registry, &app.path, &paths, current, cancel)?;
    let named = paths
        .iter()
        .map(|path| format!(r#""{}""#, escape(&path.exact_text())))
        .collect::<Vec<_>>();
    Ok(format!(r#""paths":[{}]"#, named.join(",")))
}

// The flyout's applications: those the registry names for every selected type, in the first type's order.
fn catalogue(
    registry: &Registry,
    items: &[Selected],
    cancel: &Cancellation,
) -> Result<Vec<Application>, String> {
    let names = NameTypes::load();
    // Each type once, beside the first item that has it.
    let mut types: Vec<(usize, String)> = Vec::new();
    let mut asked: Vec<usize> = Vec::new();
    for (at, item) in items.iter().enumerate() {
        menu_registry::cancelled(cancel)?;
        let settled = match item.listed_info() {
            Some((is_dir, is_file)) => names.certain_gvfs(&item.path, is_dir, is_file),
            None => names.certain(item, &item.current()?),
        };
        match settled {
            Some(mime) => note(&mut types, at, mime),
            None => asked.push(at),
        }
    }
    for batch in asked.chunks(BATCH) {
        let mut args: Vec<&std::ffi::OsStr> = vec![
            "info".as_ref(),
            "--attributes=standard::content-type".as_ref(),
        ];
        args.extend(batch.iter().map(|at| items[*at].path.as_os_str()));
        let mimes = content_types(&registry.query(&args, cancel)?, batch.len())?;
        for (at, mime) in batch.iter().zip(&mimes) {
            note(&mut types, *at, mime);
        }
    }
    types.sort_unstable_by_key(|(at, _)| *at);
    let lists = types
        .iter()
        .map(|(_, mime)| menu_registry::handlers(registry, mime, cancel))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(intersect(lists))
}

pub(super) fn single_applications(
    item: &Selected,
    whole: bool,
    registry: &Registry,
    cancel: &Cancellation,
) -> Result<String, String> {
    let found = match item.listed_info() {
        Some((is_dir, is_file)) => match NameTypes::load().certain_gvfs(&item.path, is_dir, is_file)
        {
            Some(mime) => menu_registry::catalogue_for_mime(registry, mime.into(), whole, cancel)?,
            None => menu_registry::catalogue(registry, &item.path, whole, cancel)?,
        },
        None => {
            let meta = item.current()?;
            cancel.note_progress();
            if super::extclass::gvfs_class(&item.path).is_some() {
                match NameTypes::load().certain_gvfs(&item.path, meta.is_dir(), meta.is_file()) {
                    Some(mime) => {
                        menu_registry::catalogue_for_mime(registry, mime.into(), whole, cancel)?
                    }
                    None => menu_registry::catalogue(registry, &item.path, whole, cancel)?,
                }
            } else {
                menu_registry::catalogue(registry, &item.path, whole, cancel)?
            }
        }
    };
    Ok(format!(
        r#""applications":[{}],"installed":[{}],"mime":"{}","kind":"{}","path":"{}""#,
        application_entries(&found.handlers),
        application_entries(&found.installed),
        escape(&found.mime),
        escape(&found.kind),
        escape(&item.path.exact_text())
    ))
}

fn note(types: &mut Vec<(usize, String)>, at: usize, mime: &str) {
    match types.iter_mut().find(|(_, known)| known == mime) {
        Some((first, _)) => *first = at.min(*first),
        None => types.push((at, mime.into())),
    }
}

// Sample gio info block per file: "uri: file:///a.png" ... "  standard::content-type: image/png"; a count that differs is refused.
fn content_types(info: &str, count: usize) -> Result<Vec<String>, String> {
    let types: Vec<String> = info
        .lines()
        .filter_map(|line| line.strip_prefix("  standard::content-type: "))
        .filter(|mime| !mime.is_empty())
        .map(str::to_string)
        .collect();
    if types.len() != count {
        return Err("The selected item's file type is unknown.".into());
    }
    Ok(types)
}

// An application stays when every list names it, and stays the default only where every type has it as the default.
fn intersect(lists: Vec<Vec<Application>>) -> Vec<Application> {
    let mut lists = lists.into_iter();
    let Some(mut common) = lists.next() else {
        return Vec::new();
    };
    for list in lists {
        common.retain_mut(|app| match list.iter().find(|other| other.id == app.id) {
            Some(other) => {
                app.default &= other.default;
                true
            }
            None => false,
        });
    }
    common
}

// Every launch the entry's Exec asks for, each after the selection is checked to be the one the menu snapshotted.
fn launch(
    registry: &Registry,
    desktop: &Path,
    paths: &[&Path],
    current: impl Fn(std::ops::Range<usize>) -> Result<(), String>,
    cancel: &Cancellation,
) -> Result<(), String> {
    let exec = menu_registry::desktop_key(desktop, "Exec=")?.unwrap_or_default();
    let mut first = 0;
    let mut scope = flea::app_scope::Batch::default();
    for group in groups(&exec, desktop, paths)? {
        current(first..first + group.len())?;
        registry.launch(desktop, &group, cancel, &mut scope)?;
        first += group.len();
    }
    Ok(())
}

// A list entry (%F or %U) splits only past the OS argv budget; any other launches once per file.
// Sample Exec values: "imv %F", "editor %f", "printf 100%%F %f".
fn groups<'a>(exec: &str, desktop: &Path, paths: &[&'a Path]) -> Result<Vec<Vec<&'a Path>>, String> {
    let fixed = flea::argbudget::raw_arg_bytes(desktop.as_os_str().as_bytes()) + exec.len() + 320;
    groups_in(flea::argbudget::available_bytes(fixed), exec, desktop, paths)
}

fn groups_in<'a>(limit: usize, exec: &str, desktop: &Path, paths: &[&'a Path]) -> Result<Vec<Vec<&'a Path>>, String> {
    let (mut codes, mut has_f, mut has_u) = (exec.split('%').skip(1), false, false);
    while let Some(after) = codes.next() {
        // "%%" is a literal percent sign, so the piece after it is not a field code.
        if after.is_empty() {
            codes.next();
            continue;
        }
        has_f |= after.starts_with('F');
        has_u |= after.starts_with('U');
    }
    if !has_f && !has_u {
        return Ok(paths.iter().map(|path| vec![*path]).collect());
    }
    flea::argbudget::split_in(limit, paths, |p| {
        let b = p.as_os_str().as_bytes();
        if has_u { flea::argbudget::uri_encoded_len(b) } else { b.len() }
    })
    .map(|batches| batches.into_iter().map(|b| b.to_vec()).collect())
        .ok_or_else(|| format!("Could not open {} with {}: too many arguments for the command.", named(paths), desktop.display()))
}

pub(super) fn launch_args(desktop: &Path, paths: &[&Path]) -> Vec<OsString> {
    let mut args: Vec<OsString> = vec!["launch".into(), desktop.into()];
    args.extend(paths.iter().map(|path| path.as_os_str().to_owned()));
    args
}

// The launch failure names its one file, or how many it was given.
pub(super) fn named(paths: &[&Path]) -> String {
    match paths {
        [one] => one.display().to_string(),
        _ => format!("{} items", paths.len()),
    }
}

#[cfg(test)]
#[path = "menu_many_tests.rs"]
mod tests;
