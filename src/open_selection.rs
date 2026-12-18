//! Preflight a marked selection completely, then hand each default application every file it opens.
use super::{hand_off_xdg, prepare, resolved, FAILED};
use crate::{backend::menu_registry, runfile, runid};
use flea::ui_logic_status_feedback::OpenRefusal;
use std::ffi::OsStr;
use std::os::unix::process::CommandExt;
use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

struct Group {
    app: PathBuf,
    paths: Vec<PathBuf>,
    // An Exec that takes a list gets the group in one launch; one that takes a path is launched once per file.
    list: bool,
}

struct Plan {
    groups: Vec<Group>,
    identities: Vec<(PathBuf, runid::FileId)>,
}

fn plan(paths: &[String], gio: bool) -> Result<Plan, Option<OpenRefusal>> {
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
    let mime_db = (!gio).then(crate::backend::mime::Db::load);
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
        if flea::ui_logic_preview_core::kinds::quick_look_kind("", &name, false)
            == flea::ui_logic_preview_core::kinds::State::Archive
        {
            return Err(Some(OpenRefusal::Archives));
        }
        let mime = if let Some(db) = &mime_db {
            if archive_header(&name, &opened.head) {
                return Err(Some(OpenRefusal::Archives));
            }
            db.lookup(&name).unwrap_or_default().to_owned()
        } else {
            menu_registry::content_type(&registry, &target, &cancel).map_err(|_| None)?
        };
        if flea::ui_logic_preview_core::kinds::kind_state(icons.icon_for(
            Some(&mime),
            false,
            opened.mode,
        )) == flea::ui_logic_preview_core::kinds::State::Archive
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

// Sample input: an extensionless file starting with PK\x03\x04 is a ZIP archive.
fn archive_header(name: &str, head: &[u8]) -> bool {
    use crate::backend::flashimage::magic_holds;

    if magic_holds("zip", head) || head.starts_with(b"PK\x05\x06") {
        // Office files have their own handler even though their container is ZIP.
        return !flea::ui_logic_doc_preview::office_sniff::is_container_path(name);
    }
    ["gz", "xz", "zst", "bz2"]
        .iter()
        .any(|kind| magic_holds(kind, head))
        || head.starts_with(b"7z\xbc\xaf\x27\x1c")
        || head.starts_with(b"Rar!\x1a\x07\x00")
        || head.starts_with(b"Rar!\x1a\x07\x01\x00")
        || matches!(head.get(257..263), Some(b"ustar\0" | b"ustar "))
}

pub fn open_selected(paths: &[String]) -> i32 {
    let path = std::env::var_os("PATH").unwrap_or_else(|| "/bin:/usr/bin".into());
    let gio = flea::runtime_program::find_in(OsStr::new("gio"), Some(&path));
    let plan = match plan(paths, gio.is_some()) {
        Ok(plan) => plan,
        Err(reason) => {
            if let Some(reason) = reason {
                println!(r#"{{"refusal":"{}"}}"#, reason.key());
            }
            return FAILED;
        }
    };
    let Some(gio) = gio else {
        return if plan.identities.iter().all(|(path, _)| {
            hand_off_xdg(path).is_ok_and(|status| status.is_none_or(|status| status.success()))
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
            if !launch(&gio, &group.app, batch) {
                return FAILED;
            }
        }
    }
    0
}

fn launch(gio: &Path, app: &Path, paths: Vec<PathBuf>) -> bool {
    let mut launch = Command::new(gio);
    launch.arg("launch").arg(app).args(paths);
    prepare(&mut launch);
    launch
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .status()
        .is_ok_and(|status| status.success())
}
