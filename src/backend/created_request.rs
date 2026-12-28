//! Optional creation correlation leaves each original operation, journal and wire reply intact.
use super::undowork::Scope;
use super::{busy, land_mkdir, menu_sources, pending_busy_for, pending_on_any, report_op, Ops};
use crate::backend::{
    iomount::{internal_failure, remote_mount, CALL_DEADLINE, SLOW_MKDIR, SLOW_NEW_FILE},
    newfolder::{create_file_in, mkdir_in, Folder},
    opsreq::{destdir, op_err, run_duplicate_requested, OpMsg},
    proto::error_line,
    renamework::{spawn_remote_write, RemoteWrite},
    undo::{ItemIdentity, Step},
};
use crate::{error::FleaError, json::escape};
use flea::bytename::ExactText as _;
use std::{io::Write, path::PathBuf, thread, time::Duration};

pub(crate) fn wrap(request: usize, inner: OpMsg) -> OpMsg {
    if request == 0 {
        inner
    } else {
        OpMsg::CreationReceipt {
            request,
            inner: Box::new(inner),
        }
    }
}

fn publish(
    out: &mut impl Write,
    request: usize,
    kind: &str,
    result: Result<String, String>,
    legacy: Vec<u8>,
) {
    if request == 0 {
        out.write_all(&legacy).ok();
    } else {
        // Tag only creation lines so old clients still receive their unchanged operation payload.
        for line in String::from_utf8_lossy(&legacy).lines() {
            if crate::json::field_str(line, "t").as_deref() == Some(kind) {
                writeln!(
                    out,
                    "{},\"request\":{request}}}",
                    line.trim_end_matches('}')
                )
                .ok();
            } else {
                writeln!(out, "{line}").ok();
            }
        }
        let (ok, field, value) = match result {
            Ok(path) => (true, "path", path),
            Err(error) => (false, "error", error),
        };
        writeln!(out, r#"{{"t":"menuaction","op":"creation","id":{request},"kind":"{kind}","ok":{ok},"{field}":"{}"}}"#, escape(&value)).ok();
    }
    out.flush().ok();
}

pub(super) fn refused(out: &mut impl Write, request: usize, kind: &str, legacy: Vec<u8>) {
    let error = String::from_utf8_lossy(&legacy)
        .lines()
        .find_map(|line| crate::json::field_str(line, "msg"))
        .unwrap_or_else(|| "The creation request was refused.".into());
    publish(out, request, kind, Err(error), legacy);
}

pub(crate) fn duplicate(
    out: &mut impl Write,
    ops: &mut Ops,
    path: &str,
    menu_id: usize,
    request: usize,
) {
    let mut legacy = Vec::new();
    if ops.live.running().is_some() {
        busy(&mut legacy, "duplicate");
        refused(out, request, "duplicated", legacy);
        return;
    }
    let selection = match menu_sources(ops, menu_id) {
        Ok(selection) => selection,
        Err(message) => {
            writeln!(
                legacy,
                "{}",
                error_line(&op_err("duplicate", path, &message))
            )
            .ok();
            refused(out, request, "duplicated", legacy);
            return;
        }
    };
    let mut sources = vec![flea::bytename::exact(path)];
    if let Some(items) = &selection {
        sources.extend(items.iter().map(|item| item.path.clone()));
    }
    if pending_busy_for(&mut legacy, ops, "duplicate", &sources, &[]) {
        refused(out, request, "duplicated", legacy);
        return;
    }
    let Ok(stand) = super::opscope::admit_duplicate(ops, &sources, &sources[0]) else {
        busy(&mut legacy, "duplicate");
        refused(out, request, "duplicated", legacy);
        return;
    };
    let (id, _) = ops.claim_transfer();
    ops.live_scope = super::opscope::duplicate_scope(&sources, path).map(|scope| (id, scope));
    let (tx, proof) = (ops.tx.clone(), super::opscope::live_proof(ops).standing(stand));
    let owned = path.to_owned();
    thread::spawn(move || run_duplicate_requested(owned, tx, selection, request, proof));
}

pub(crate) fn mkdir_into(
    out: &mut impl Write,
    ops: &mut Ops,
    parent: &str,
    name: String,
    default_base: Option<String>,
    request: usize,
    into: destdir::Asked,
) -> Vec<PathBuf> {
    let mut legacy = Vec::new();
    let Some(shown) = destdir::asked_dest(&mut legacy, "mkdir", parent, into) else {
        refused(out, request, "made", legacy);
        return Vec::new();
    };
    let Ok(admission) = super::opscope::admit_mkdir(ops, parent, &name, default_base.as_deref()) else {
        busy(&mut legacy, "mkdir");
        refused(out, request, "made", legacy);
        return Vec::new();
    };
    #[cfg(test)]
    super::opscope::round2_tests::handoff();
    let base = parent.to_owned();
    let mount = admission.as_ref().and_then(|a| a.worker_mount());
    mkdir_with(out, ops, parent, request, CALL_DEADLINE, mount, move || {
        let dir = flea::bytename::view(&base);
        let held = admission
            .map(|admitted| admitted.pin_shown(&dir, shown))
            .transpose()
            .map_err(|why| op_err("mkdir", &base, why))?;
        let folder = held.as_ref().map_or(Folder::Named(shown), |held| Folder::Held(held.path()));
        mkdir_in(&dir, &name, default_base.as_deref(), folder)
    })
}

pub(crate) fn newfile_into(
    out: &mut impl Write,
    ops: &mut Ops,
    parent: &str,
    name: String,
    id: usize,
    into: destdir::Asked,
) -> Vec<PathBuf> {
    let shown = match into {
        Ok(shown) => shown,
        Err(error) => {
            let touched = land_newfile(out, ops, 0, id, Err(error.into()));
            out.flush().ok();
            return touched;
        }
    };
    let Ok(admission) = super::opscope::admit_newfile(ops, parent, &name) else {
        return newfile_busy(out, id);
    };
    #[cfg(test)]
    super::opscope::round2_tests::handoff();
    let dir = flea::bytename::exact(parent);
    let mount = admission.as_ref().and_then(|a| a.worker_mount());
    newfile_with(out, ops, parent, id, CALL_DEADLINE, mount, move || {
        let held = admission.map(|admitted| admitted.pin_shown(&dir, shown)).transpose()?;
        let folder = held.as_ref().map_or(Folder::Named(shown), |held| Folder::Held(held.path()));
        create_file_in(&dir, &name, folder)
    })
}

pub(super) fn mkdir_with<F>(
    out: &mut impl Write,
    ops: &mut Ops,
    parent: &str,
    request: usize,
    deadline: Duration,
    mount: Option<PathBuf>,
    work: F,
) -> Vec<PathBuf>
where
    F: FnOnce() -> Result<(PathBuf, Vec<Step>), FleaError> + Send + 'static,
{
    let key = flea::bytename::exact(parent);
    let mut legacy = Vec::new();
    if pending_busy_for(&mut legacy, ops, "mkdir", &[], std::slice::from_ref(&key)) {
        refused(out, request, "made", legacy);
        return Vec::new();
    }
    if let Some(mount) = mount.or_else(|| remote_mount(&key)) {
        let failed = internal_failure("mkdir", &key);
        spawn_remote_write(
            ops,
            RemoteWrite {
                op: "mkdir",
                path: parent.to_owned(),
                touches: Some(Scope::into_folder(&mount, &key)),
                mount,
                sentence: SLOW_MKDIR,
                deadline,
            },
            work,
            move || Err(failed),
            move |id, result| wrap(request, OpMsg::MkdirDone { id, result }),
        );
        return Vec::new();
    }
    let result = work();
    let receipt = result
        .as_ref()
        .map(|(path, _)| path.exact_text().into_owned())
        .map_err(|error| error.msg.clone());
    let touched = land_mkdir(&mut legacy, ops, 0, result);
    publish(out, request, "made", receipt, legacy);
    touched
}

pub(crate) fn newfile_with<F>(
    out: &mut impl Write,
    ops: &mut Ops,
    parent: &str,
    id: usize,
    deadline: Duration,
    mount: Option<PathBuf>,
    work: F,
) -> Vec<PathBuf>
where
    F: FnOnce() -> Result<(PathBuf, ItemIdentity), String> + Send + 'static,
{
    let key = flea::bytename::exact(parent);
    // A folder on a pending mount waits; writes elsewhere run beside the held write.
    if pending_on_any(ops, &[], std::slice::from_ref(&key)) {
        return newfile_busy(out, id);
    }
    if let Some(mount) = mount.or_else(|| remote_mount(&key)) {
        let failed = internal_failure("newfile", &key).msg;
        spawn_remote_write(
            ops,
            RemoteWrite {
                op: "newfile",
                path: parent.to_owned(),
                touches: Some(Scope::into_folder(&mount, &key)),
                mount,
                sentence: SLOW_NEW_FILE,
                deadline,
            },
            work,
            move || Err(failed),
            move |claim_id, result| OpMsg::NewFileDone {
                id: claim_id,
                request_id: id,
                result,
            },
        );
        return Vec::new();
    }
    let touched = land_newfile(out, ops, 0, id, work());
    out.flush().ok();
    touched
}

pub(super) fn newfile_busy(out: &mut impl Write, id: usize) -> Vec<PathBuf> {
    let request = format!(r#"{{"op":"newFile","id":{}}}"#, id);
    let refusal = Err("An operation is already running.".into());
    writeln!(out, "{}", crate::backend::menu_actions::response(&request, refusal)).ok();
    out.flush().ok();
    Vec::new()
}

pub(crate) fn land_newfile(
    out: &mut impl Write,
    ops: &mut Ops,
    claim: usize,
    id: usize,
    created: Result<(PathBuf, ItemIdentity), String>,
) -> Vec<PathBuf> {
    let touched = created
        .as_ref()
        .map(|(path, _)| vec![path.clone()])
        .unwrap_or_default();
    let mut steps = Vec::new();
    let result = created.map(|(path, identity)| {
        let shown = format!(r#""path":"{}""#, escape(&path.exact_text()));
        steps.push(Step::MadeFile { path, identity });
        shown
    });
    ops.record(claim, "newfile", steps);
    let request = format!(r#"{{"op":"newFile","id":{}}}"#, id);
    writeln!(
        out,
        "{}",
        crate::backend::menu_actions::response(&request, result)
    )
    .ok();
    touched
}

pub(super) fn report(out: &mut impl Write, ops: &mut Ops, request: usize, inner: OpMsg) {
    let (kind, result) = match &inner {
        OpMsg::Duplicated { ok, path, err, .. } => (
            "duplicated",
            if *ok {
                Ok(path.clone())
            } else {
                Err(err.clone())
            },
        ),
        OpMsg::MkdirDone { result, .. } => (
            "made",
            result
                .as_ref()
                .map(|(path, _)| path.exact_text().into_owned())
                .map_err(|error| error.msg.clone()),
        ),
        _ => unreachable!("only creation results carry creation receipts"),
    };
    let mut legacy = Vec::new();
    report_op(&mut legacy, ops, inner);
    // One event publishes both replies before quit can observe the completed operation slot.
    publish(out, request, kind, result, legacy);
}

#[cfg(test)]
#[path = "created_request_tests.rs"]
mod tests;
