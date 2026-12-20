//! Preflight a marked selection completely, then hand each default application every file it opens.
use super::{hand_off_xdg_in, prepare, resolved, FAILED};
use crate::{
    backend::{menu_registry, mime::Db},
    runfile, runid,
};
use flea::app_scope::Batch;
use flea::ui_logic_doc_preview::office_sniff;
use flea::ui_logic_preview_core::kinds::{kind_state, quick_look_kind, State};
use flea::ui_logic_status_feedback::OpenRefusal;
use std::ffi::OsStr;
use std::os::unix::process::CommandExt;
use std::{
    path::{Path, PathBuf},
    process::Stdio,
};

struct Group {
    app: PathBuf,
    paths: Vec<PathBuf>,
    // A list-taking Exec gets one launch per group. A path-taking Exec gets one per file.
    list: bool,
}

struct Plan {
    groups: Vec<Group>,
    identities: Vec<(PathBuf, runid::FileId)>,
}

fn plan(
    paths: &[String],
    gio: bool,
    load_mime: impl FnOnce() -> Db,
) -> Result<Plan, Option<OpenRefusal>> {
    if paths.is_empty() {
        return Err(Some(OpenRefusal::NotLoaded));
    }
    let registry = menu_registry::Registry::default();
    let icons = crate::backend::icons::Names::load();
    let cancel = Default::default();
    let mounts = std::fs::read_to_string("/proc/self/mountinfo").unwrap_or_default();
    let mut result = Plan {
        groups: Vec::new(),
        identities: Vec::new(),
    };
    let mut budget = crate::imageopen::Budget::new();
    let mut applications = std::collections::HashMap::new();
    let mime_db = (!gio).then(load_mime);
    for path in paths {
        let target = resolved(path).ok_or(Some(OpenRefusal::NotLoaded))?;
        let meta = target
            .metadata()
            .map_err(|_| Some(OpenRefusal::NotLoaded))?;
        if meta.is_dir() {
            return Err(Some(OpenRefusal::FolderWithFiles));
        }
        if !meta.is_file() || !budget.take(&target) {
            return Err(Some(OpenRefusal::NotLoaded));
        }
        let opened = runid::snapshot(&target).ok_or(Some(OpenRefusal::NotLoaded))?;
        match runfile::decide_opened(&opened, &target, &mounts) {
            runfile::Decision::OpenNormally
            | runfile::Decision::MakeExecutable(runfile::Kind::Script) => {}
            _ => return Err(Some(OpenRefusal::Programs)),
        }
        let name = target.to_string_lossy();
        if quick_look_kind("", &name, false) == State::Archive {
            return Err(Some(OpenRefusal::Archives));
        }
        let mime = if let Some(db) = &mime_db {
            db.lookup(&name).unwrap_or_default().to_owned()
        } else {
            menu_registry::content_type(&registry, &target, &cancel).map_err(|_| None)?
        };
        if kind_state(icons.icon_for(Some(&mime), false, opened.mode)) == State::Archive
            || (!gio
                && (target.extension().is_none_or(OsStr::is_empty) || mime.is_empty())
                && !is_document_container(&target, &name)
                && archive_header(&opened.head))
        {
            return Err(Some(OpenRefusal::Archives));
        }
        result.identities.push((target.clone(), opened.id));
        if !gio {
            continue;
        }
        let app = match applications.get(&mime) {
            Some(path) => PathBuf::clone(path),
            None => {
                let app = menu_registry::handlers(&registry, &mime, &cancel)
                    .map_err(|_| None)?
                    .into_iter()
                    .find(|app| app.default)
                    .ok_or(None)?
                    .path;
                applications.insert(mime, app.clone());
                app
            }
        };
        let index = result.groups.iter().position(|group| group.app == app);
        let index = index.unwrap_or_else(|| {
            result.groups.push(Group {
                app,
                paths: Vec::new(),
                list: true,
            });
            result.groups.len() - 1
        });
        result.groups[index].paths.push(target);
    }
    for group in &mut result.groups {
        if group.paths.len() > 1 {
            let exec = menu_registry::desktop_exec_raw(&group.app)
                .map_err(|_| None)?
                .ok_or(None)?;
            group.list = crate::imageopen::takes_many(&exec);
        }
    }
    if result
        .identities
        .iter()
        .any(|(path, id)| runid::capture(path).as_ref() != Some(id))
    {
        return Err(Some(OpenRefusal::NotLoaded));
    }
    Ok(result)
}

fn is_document_container(path: &Path, name: &str) -> bool {
    office_sniff::is_container_path(name)
        || path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("epub") || ext.eq_ignore_ascii_case("svgz"))
}

// Sample input: an extensionless file starting with PK\x03\x04 is a ZIP archive.
fn archive_header(head: &[u8]) -> bool {
    use crate::backend::flashimage::magic_holds;

    head.starts_with(b"PK\x05\x06")
        || ["zip", "gz", "xz", "zst", "bz2"]
            .iter()
            .any(|kind| magic_holds(kind, head))
        || head.starts_with(b"7z\xbc\xaf\x27\x1c")
        || head.starts_with(b"Rar!\x1a\x07\x00")
        || head.starts_with(b"Rar!\x1a\x07\x01\x00")
        || matches!(head.get(257..263), Some(b"ustar\0" | b"ustar "))
}

pub fn open_selected(paths: &[String]) -> i32 {
    open_selected_with_mime(paths, Db::load)
}

pub(super) fn open_selected_with_mime(paths: &[String], load_mime: impl FnOnce() -> Db) -> i32 {
    let path = std::env::var_os("PATH").unwrap_or_else(|| "/bin:/usr/bin".into());
    let gio = flea::runtime_program::find_in(OsStr::new("gio"), Some(&path));
    let plan = match plan(paths, gio.is_some(), load_mime) {
        Ok(plan) => plan,
        Err(reason) => {
            if let Some(reason) = reason {
                println!(r#"{{"refusal":"{}"}}"#, reason.key());
            }
            return FAILED;
        }
    };
    let mut scope = Batch::default();
    let Some(gio) = gio else {
        return if plan.identities.iter().all(|(path, _)| {
            hand_off_xdg_in(path, &mut scope).is_ok_and(|status| status.is_none_or(|status| status.success()))
        }) {
            0
        } else {
            FAILED
        };
    };
    for group in plan.groups {
        let batches: Vec<Vec<PathBuf>> = if group.list {
            vec![group.paths]
        } else {
            group.paths.into_iter().map(|path| vec![path]).collect()
        };
        for batch in batches {
            if !launch(&gio, &group.app, batch, &mut scope) {
                return FAILED;
            }
        }
    }
    0
}

fn launch(gio: &Path, app: &Path, paths: Vec<PathBuf>, scope: &mut Batch) -> bool {
    let mut launch = scope.command_with_args(
        gio,
        &flea::app_scope::label_from_path(app),
        [Path::new("launch"), app].into_iter().chain(paths.iter().map(PathBuf::as_path)),
    );
    prepare(&mut launch);
    launch
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .status()
        .is_ok_and(|status| status.success())
}
