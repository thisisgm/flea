// Inspections on a server: one worker at a time per mount, however many files a Permissions dialog opens on.
use super::{fail_line, say_err, Inspected};
use crate::backend::iomount::{call_with, internal_failure, mount_body, remote_mount, STUCK_TTL};
use crate::backend::opsdispatch::Ops;
use crate::backend::opsreq::OpMsg;
use std::collections::VecDeque;
use std::io::Write;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::time::Duration;

const CANCELLED: &str = "Permissions request cancelled.";

type Work = Box<dyn FnOnce(usize, &Path) -> Inspected + Send>;

struct Ask {
    id: usize,
    token: u64,
    mount: PathBuf,
    path: PathBuf,
    deadline: Duration,
    work: Work,
}

struct Out {
    token: u64,
    id: usize,
    mount: PathBuf,
    // The closes its dialog sent meanwhile; each is answered after the inspection, in the order they were asked.
    closes: usize,
}

#[derive(Default)]
pub(crate) struct Inspections {
    out: Vec<Out>,
    waiting: VecDeque<Ask>,
    // Asks for a stack no machine has, so the system itself refuses the thread.
    #[cfg(test)]
    pub(crate) refuse_threads: bool,
}

pub(crate) fn inspect_with<F>(
    out: &mut impl Write,
    ops: &mut Ops,
    id: usize,
    path: PathBuf,
    deadline: Duration,
    work: F,
) where
    F: FnOnce(usize, &Path) -> Inspected + Send + 'static,
{
    let token = ops.permissions.begin_inspect(id);
    if id == 0 || !path.is_absolute() {
        say_err(
            out,
            id,
            "inspect",
            "Permissions requires an absolute path and request identity.",
        );
        return;
    }
    let Some(mount) = remote_mount(&path) else {
        let result = work(id, &path);
        land_inspect(out, ops, id, token, result);
        out.flush().ok();
        return;
    };
    ops.undo.begin_inspection(id);
    let ask = Ask {
        id,
        token,
        mount,
        path,
        deadline,
        work: Box::new(work),
    };
    let inspections = &mut ops.permissions.inspections;
    if inspections.out.iter().any(|now| now.mount == ask.mount) {
        inspections.waiting.push_back(ask);
    } else {
        start(ops, ask);
    }
}

// The answer always comes back through ops.tx, also when the system refuses the thread.
fn start(ops: &mut Ops, ask: Ask) {
    let Ask {
        id,
        token,
        mount,
        path,
        deadline,
        work,
    } = ask;
    let inspections = &mut ops.permissions.inspections;
    inspections.out.push(Out {
        token,
        id,
        mount,
        closes: 0,
    });
    let worker = std::thread::Builder::new();
    #[cfg(test)]
    let worker = match inspections.refuse_threads {
        true => worker.stack_size(1 << 60),
        false => worker,
    };
    let body = mount_body();
    let tx = ops.tx.clone();
    let started = worker.spawn(move || {
        let lost = internal_failure("permissions", &path).msg;
        let bounded = || {
            let key = path.clone();
            let read = move || work(id, &path);
            call_with(&key, &body, "permissions", deadline, STUCK_TTL, read)
        };
        let result = match catch_unwind(AssertUnwindSafe(bounded)) {
            Ok(Ok(inner)) => inner,
            Ok(Err(refused)) => Err(refused.msg),
            Err(_) => Err(lost),
        };
        let _ = tx.send(OpMsg::PermissionsInspected { id, token, result });
    });
    if let Err(refused) = started {
        let why = crate::error::io_message(&refused);
        let result = Err(format!("Could not inspect permissions: {why}."));
        let _ = ops
            .tx
            .send(OpMsg::PermissionsInspected { id, token, result });
    }
}

// An inspection on a server answered: its reply, the closes behind it, then the next file on that server.
pub(crate) fn landed(
    out: &mut impl Write,
    ops: &mut Ops,
    id: usize,
    token: u64,
    result: Inspected,
) {
    land_inspect(out, ops, id, token, result);
    ops.undo.end_inspection(id);
    let inspections = &mut ops.permissions.inspections;
    let Some(at) = inspections.out.iter().position(|now| now.token == token) else {
        return;
    };
    let done = inspections.out.swap_remove(at);
    for _ in 0..done.closes {
        say_closed(out, id);
    }
    let next = inspections
        .waiting
        .iter()
        .position(|ask| ask.mount == done.mount)
        .and_then(|at| inspections.waiting.remove(at));
    if let Some(ask) = next {
        start(ops, ask);
    }
}

// A close never waits in the undo queue: an inspection not started is dropped, and one that is out answers first.
pub(crate) fn close(out: &mut impl Write, ops: &mut Ops, id: usize) {
    ops.permissions.close_id(id);
    let inspections = &mut ops.permissions.inspections;
    if let Some(now) = inspections.out.iter_mut().find(|now| now.id == id) {
        now.closes += 1;
        return;
    }
    if let Some(at) = inspections.waiting.iter().position(|ask| ask.id == id) {
        inspections.waiting.remove(at);
        ops.undo.end_inspection(id);
        writeln!(out, "{}", fail_line(id, "inspect", CANCELLED)).ok();
    }
    say_closed(out, id);
    out.flush().ok();
}

fn say_closed(out: &mut impl Write, id: usize) {
    let line = format!(r#"{{"t":"permissions","id":{id},"op":"close","ok":true}}"#);
    writeln!(out, "{line}").ok();
}

fn land_inspect(out: &mut impl Write, ops: &mut Ops, id: usize, token: u64, result: Inspected) {
    match result {
        Ok((reply, reviewed)) => {
            ops.permissions.finish_inspect(token, Some(reviewed));
            writeln!(out, "{reply}").ok();
        }
        Err(err) => {
            ops.permissions.finish_inspect(token, None);
            writeln!(out, "{}", fail_line(id, "inspect", &err)).ok();
        }
    }
}
