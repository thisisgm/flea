// Async remote dispatch for permissions inspect, apply, and batch; local paths stay inline.
use super::{apply_reviewed, inspect_standalone, Reviewed};
use crate::backend::iomount::{
    first_remote, internal_failure, remote_mount, CALL_DEADLINE, SLOW_PERMISSIONS,
};
use crate::backend::opsdispatch::undowork::Scope;
use crate::backend::opsdispatch::{opscope, pending_on_any, Ops};
use crate::backend::opsreq::{destdir::proved, OpMsg};
use crate::backend::proto::permissions_batch_line;
use crate::backend::renamework::{spawn_claimed, spawn_remote_write, RemoteWrite};
use crate::backend::undo::{Journal, Step};
use crate::json::{escape, field_str, field_usize};
use flea::bytename::ExactText as _;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[path = "permissions_inspect.rs"]
mod inspect;
pub(crate) use inspect::{inspect_with, landed, Inspections};

const BUSY: &str = "an operation is already running";

// The reply line and the object it was read from, or the sentence that says why not.
pub(crate) type Inspected = Result<(String, Reviewed), String>;

impl super::Permissions {
    pub(crate) fn close_id(&mut self, id: usize) {
        if self.held.as_ref().map(|h| h.id) == Some(id) {
            self.held = None;
        }
        if self.active_id == id {
            self.token = self.token.wrapping_add(1);
            self.active_id = 0;
            self.inflight_path = None;
        }
    }
    pub(crate) fn finish_inspect(&mut self, token: u64, reviewed: Option<Reviewed>) {
        if self.token == token {
            self.inflight_path = None;
            self.held = reviewed;
        }
    }
    pub(crate) fn clear_inflight(&mut self, token: u64) {
        if self.token == token {
            self.inflight_path = None;
        }
    }
    pub(crate) fn install(&mut self, token: u64, reviewed: Reviewed) {
        self.finish_inspect(token, Some(reviewed));
    }
    pub(crate) fn held_path(&self, id: usize) -> Option<PathBuf> {
        self.held
            .as_ref()
            .filter(|h| h.id == id)
            .map(|h| h.path.clone())
            .or_else(|| {
                (self.active_id == id)
                    .then(|| self.inflight_path.clone())
                    .flatten()
            })
    }
    pub(crate) fn take_held(&mut self, id: usize) -> Option<Reviewed> {
        let held = (self.held.as_ref().map(|h| h.id) == Some(id))
            .then(|| self.held.take())
            .flatten()?;
        self.inflight_path = Some(held.path.clone());
        Some(held)
    }
    pub(crate) fn current_token(&self) -> u64 {
        self.token
    }
}

fn fail_line(id: usize, op: &str, err: &str) -> String {
    format!(
        r#"{{"t":"permissions","id":{},"op":"{}","ok":false,"error":"{}"}}"#,
        id,
        escape(op),
        escape(err)
    )
}

fn say_err(out: &mut impl Write, id: usize, op: &str, err: &str) {
    writeln!(out, "{}", fail_line(id, op, err)).ok();
    out.flush().ok();
}

pub(crate) fn handle(out: &mut impl Write, ops: &mut Ops, line: &str) -> Vec<PathBuf> {
    let id = field_usize(line, "id").unwrap_or(0);
    let op = field_str(line, "op").unwrap_or_default();
    match op.as_str() {
        "inspect" => {
            let path = flea::bytename::exact(field_str(line, "path").unwrap_or_default());
            inspect_with(out, ops, id, path, CALL_DEADLINE, |id, p| {
                inspect_standalone(id, p)
            });
        }
        "apply" => {
            let text = field_str(line, "mode").unwrap_or_default();
            return apply_with(out, ops, id, &text, CALL_DEADLINE, apply_reviewed);
        }
        "close" => inspect::close(out, ops, id),
        _ => say_err(out, id, &op, "Unknown permissions operation."),
    }
    Vec::new()
}

pub(crate) fn apply_with<F>(
    out: &mut impl Write,
    ops: &mut Ops,
    id: usize,
    text: &str,
    deadline: Duration,
    work: F,
) -> Vec<PathBuf>
where
    F: FnOnce(&Reviewed, usize, u32) -> Result<(String, Step), String> + Send + 'static,
{
    let requested = match super::target::mode(text) {
        Ok(mode) => mode,
        Err(err) => {
            say_err(out, id, "apply", &err);
            return Vec::new();
        }
    };
    let Some(path) = ops.permissions.held_path(id) else {
        say_err(
            out,
            id,
            "apply",
            "Selected item changed; reopen Permissions.",
        );
        return Vec::new();
    };
    if pending_on_any(ops, &[], std::slice::from_ref(&path)) {
        say_err(out, id, "apply", "An operation is already running.");
        return Vec::new();
    }
    let Some(held) = ops.permissions.take_held(id) else {
        say_err(
            out,
            id,
            "apply",
            "Selected item changed; reopen Permissions.",
        );
        return Vec::new();
    };
    let token = ops.permissions.current_token();
    if let Some(mount) = remote_mount(&path) {
        let slow_path = held.path.exact_text().into_owned();
        let panic_msg = internal_failure("permissions", &path).msg;
        spawn_remote_write(
            ops,
            RemoteWrite {
                op: "permissions",
                path: slow_path,
                touches: Some(Scope::on_server(&mount, [&path])),
                mount,
                sentence: SLOW_PERMISSIONS,
                deadline,
            },
            move || {
                let res = work(&held, id, requested);
                (Some(held), res)
            },
            move || (None, Err(panic_msg)),
            move |claim_id, (held, result)| OpMsg::PermissionsApplied {
                id: claim_id,
                request_id: id,
                token,
                held,
                result,
            },
        );
        return Vec::new();
    }
    let result = work(&held, id, requested);
    let paths = apply_write_paths(&result);
    land_apply(out, ops, 0, (id, token), Some(held), result);
    out.flush().ok();
    paths
}

pub(crate) fn apply_write_paths(result: &Result<(String, Step), String>) -> Vec<PathBuf> {
    result.as_ref().map_or_else(
        |_| Vec::new(),
        |(_, step)| Journal::touched_paths(std::slice::from_ref(step)),
    )
}

pub(crate) fn land_apply(
    out: &mut impl Write,
    ops: &mut Ops,
    claim: usize,
    (request_id, token): (usize, u64),
    held: Option<Reviewed>,
    result: Result<(String, Step), String>,
) {
    if let Some(reviewed) = held {
        ops.permissions.install(token, reviewed);
    } else {
        ops.permissions.clear_inflight(token);
    }
    match result {
        Ok((reply, step)) => {
            ops.record(claim, "permissions", vec![step]);
            writeln!(out, "{reply}").ok();
        }
        Err(err) => {
            ops.record(claim, "permissions", Vec::new());
            writeln!(out, "{}", fail_line(request_id, "apply", &err)).ok();
        }
    }
}

pub(crate) fn apply_batch_with<F>(
    out: &mut impl Write,
    ops: &mut Ops,
    paths: Vec<String>,
    modes: Vec<String>,
    id: usize,
    deadline: Duration,
    work: F,
) -> Vec<PathBuf>
where
    F: FnOnce(Vec<(PathBuf, String)>) -> Result<Vec<Step>, super::BatchError> + Send + 'static,
{
    let refuse = |out: &mut dyn Write, shown: &str, why: &str| {
        writeln!(out, "{}", permissions_batch_line(id, false, shown, why)).ok();
        out.flush().ok();
        Vec::new()
    };
    if ops.live.running().is_some() {
        return refuse(out, "", BUSY);
    }
    if paths.len() != modes.len() {
        return refuse(out, "", "every selected item needs its own target mode");
    }
    let items: Vec<(PathBuf, String)> = paths
        .into_iter()
        .zip(modes)
        .map(|(p, m)| (flea::bytename::exact(p), m))
        .collect();
    let shown = items.first().map(|(_, m)| m.clone()).unwrap_or_default();
    let sources: Vec<PathBuf> = items.iter().map(|(p, _)| p.clone()).collect();
    if pending_on_any(ops, &[], &sources) {
        return refuse(out, &shown, BUSY);
    }
    let Ok(stand) = opscope::admit_items(ops, &sources) else {
        return refuse(out, &shown, BUSY);
    };
    let beside = stand.is_some();
    let proof = opscope::Stand::over(stand, &sources);
    let work = |proof, items| {
        proved::by_name(proof, Default::default(), |_| match proved::steady() {
            Ok(()) => work(items),
            Err(msg) => Err(super::BatchError { msg, applied: Vec::new() }),
        })
    };
    if let Some((first, mount)) = first_remote(&sources) {
        let slow_path = first
            .parent()
            .unwrap_or(Path::new("/"))
            .exact_text()
            .into_owned();
        let panic_msg = internal_failure("permissions", first).msg;
        let claim = ops.claim_id();
        if beside {
            // It holds the slot that Trash, delete, Duplicate and Paste as links share. A job may end first, so the
            // journal takes the two in the order they end.
            ops.live.claim(claim, &Default::default());
        } else {
            ops.journal.reserve(claim);
        }
        spawn_claimed(
            ops,
            claim,
            RemoteWrite {
                op: "permissions",
                path: slow_path,
                touches: Some(Scope::on_server(&mount, &sources)),
                mount,
                sentence: SLOW_PERMISSIONS,
                deadline,
            },
            move || work(proof, items),
            move || {
                Err(super::BatchError {
                    msg: panic_msg,
                    applied: Vec::new(),
                })
            },
            move |claim_id, result| OpMsg::PermissionsBatchDone {
                id: claim_id,
                request_id: id,
                shown,
                result,
            },
        );
        return Vec::new();
    }
    let result = work(proof, items);
    let paths = batch_write_paths(&result);
    land_batch(out, ops, 0, (id, &shown), result);
    out.flush().ok();
    paths
}

pub(crate) fn batch_write_paths(result: &Result<Vec<Step>, super::BatchError>) -> Vec<PathBuf> {
    let steps = match result {
        Ok(steps) => steps,
        Err(failure) => &failure.applied,
    };
    steps.iter().filter_map(|step| match step {
        Step::Mode { path, .. } => Some(path.clone()),
        _ => None,
    }).collect()
}

pub(crate) fn land_batch(
    out: &mut impl Write,
    ops: &mut Ops,
    claim: usize,
    (id, shown): (usize, &str),
    result: Result<Vec<Step>, super::BatchError>,
) {
    match result {
        Ok(steps) => {
            ops.record(claim, "permissions", steps);
            writeln!(out, "{}", permissions_batch_line(id, true, shown, "")).ok();
        }
        Err(failed) => {
            // A failed rollback journals what stayed applied, else nothing.
            ops.record(claim, "permissions", failed.applied);
            writeln!(
                out,
                "{}",
                permissions_batch_line(id, false, shown, &failed.msg)
            )
            .ok();
        }
    }
}
