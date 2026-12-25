//! Catalogue discovery has its own bounded slot, so a metadata query cannot hold a chosen menu operation.
use super::*;
use remote::{CancelWake, MountSnap, Outcome};

fn publishes(op: &str) -> bool {
    matches!(
        op,
        "snapshot"
            | "close"
            | "prepareDelete"
            | "refreshDelete"
            | "delete"
            | "providerDestination"
            | "activate"
    )
}

pub(super) fn cancelled_reply(line: &str) -> String {
    let mut reply = response(line, Err("Menu request cancelled.".into()));
    reply.insert_str(reply.len() - 1, r#", "cancelled":true"#);
    reply
}

struct WorkerCtx<'a> {
    registry: &'a Registry,
    wake: &'a CancelWake,
    published: Option<&'a Arc<Mutex<Snapshot>>>,
}

fn run_request(
    op: &str,
    (line, paths, cursor, listed, cancel, mounts): crate::backend::menu_slot::MenuJob,
    mut state: Snapshot,
    ctx: &WorkerCtx<'_>,
) -> (String, Option<Snapshot>, Cancellation) {
    let remote_mounts =
        remote::mounts_for(op, &line, &paths, cursor.as_deref(), &state, mounts.as_ref());
    if remote_mounts.is_empty() {
        let mut reply = if cancel.check().is_ok() {
            state.handle_request_listed(
                &line,
                paths,
                cursor.as_deref(),
                listed,
                ctx.registry,
                &cancel,
            )
        } else {
            response(&line, Err("Menu request cancelled.".into()))
        };
        if cancel.check().is_err() {
            reply.insert_str(reply.len() - 1, r#", "cancelled":true"#);
        }
        return (reply, publishes(op).then_some(state), cancel);
    }
    let deadline = remote::silence_limit(&remote_mounts);
    let remote_reg = ctx.registry.fork();
    let abort_reg = remote_reg.clone();
    let req_line = line.clone();
    let state_id = state.id;
    let outcome = remote::run(
        &remote_mounts,
        deadline,
        &cancel,
        ctx.wake,
        move || remote::cancel_registry(abort_reg),
        move |stop| {
            let reply = state.handle_request_listed(
                &req_line,
                paths,
                cursor.as_deref(),
                listed,
                &remote_reg,
                &stop,
            );
            (state, reply)
        },
    );
    let (reply, next) = match outcome {
        Outcome::Done((new_state, mut reply)) => {
            if cancel.check().is_err() {
                reply.insert_str(reply.len() - 1, r#", "cancelled":true"#);
            }
            (reply, publishes(op).then_some(new_state))
        }
        Outcome::Cancelled => (cancelled_reply(&line), None),
        Outcome::TimedOut(mount) | Outcome::Stuck(mount) => {
            if matches!(op, "prepareDelete" | "refreshDelete")
                && let Some(published) = ctx.published
                && let Ok(mut guard) = published.lock()
                && guard.id == state_id
                && cancel.check().is_ok()
            {
                guard.deletion = None;
            }
            (response(&line, Err(remote::not_responding(&mount))), None)
        }
        Outcome::Stopped => (response(&line, Err(remote::stopped_error())), None),
    };
    (reply, next, cancel)
}

impl MenuActions {
    pub fn new(replies: Sender<OpMsg>) -> Self {
        // One pending request bounds repeated activation while an operation runs.
        let slot = Arc::new(MenuSlot::default());
        let output = replies.clone();
        let queued = Arc::clone(&slot);
        let snapshot = Arc::new(Mutex::new(Snapshot::default()));
        let published = Arc::clone(&snapshot);
        let registry = Registry::default();
        let queries = registry.clone();
        let restoration = Arc::new(Mutex::new((0, Vec::new())));
        let completed = Arc::clone(&restoration);
        let cancel_wake = CancelWake::default();
        let slot_wake = cancel_wake.clone();
        let cat_wake = cancel_wake.clone();
        std::thread::spawn(move || {
            let _close = CloseOnExit(Arc::clone(&queued));
            // A poisoned lock ends the worker; CloseOnExit then refuses every later request.
            while let Some((line, paths, cursor, listed, cancel, mounts)) = queued.take() {
                let Ok(state) = published.lock().map(|state| state.clone()) else {
                    break;
                };
                let op = field_str(&line, "op").unwrap_or_default();
                // These answer on their own, streaming; false means the reply channel closed.
                let handled = match op.as_str() {
                    "properties" if state.items.len() != 1 => {
                        Some(super::super::menuproperties::serve(
                            &line,
                            state.id,
                            &state.items,
                            &output,
                            &cancel,
                        ))
                    }
                    "contents" => Some(super::super::menucontents::serve(
                        &line,
                        state.id,
                        &state.items,
                        &output,
                        &cancel,
                    )),
                    "facts" => Some(super::super::menufacts::serve_with_mounts(
                        &line,
                        state.id,
                        &state.items,
                        &output,
                        &cancel,
                        mounts.as_ref(),
                        &slot_wake,
                    )),
                    "delete" => Some(handle_delete(
                        &line,
                        state.clone(),
                        &published,
                        &completed,
                        &output,
                        &cancel,
                        mounts.as_ref(),
                    )),
                    _ => None,
                };
                if let Some(open) = handled {
                    if open {
                        continue;
                    }
                    break;
                }
                let ctx = WorkerCtx {
                    registry: &queries,
                    wake: &slot_wake,
                    published: Some(&published),
                };
                let (reply, publish_state, cancel) = run_request(
                    &op,
                    (line, paths, cursor, listed, cancel, mounts),
                    state,
                    &ctx,
                );
                if let Some(new_state) = publish_state {
                    let Ok(guard) = published.lock() else {
                        break;
                    };
                    publish_snapshot(guard, new_state, &cancel);
                }
                if output.send(OpMsg::Meta { line: reply }).is_err() {
                    break;
                }
            }
        });
        let catalogue_registry = Registry::default();
        let catalogue = catalogue(
            Arc::clone(&snapshot),
            replies.clone(),
            catalogue_registry.clone(),
            cat_wake,
        );
        Self {
            slot,
            catalogue,
            replies,
            snapshot,
            cancellation: Mutex::new(Cancellation::default()),
            cancel_wake,
            registry,
            catalogue_registry,
            requested_id: AtomicUsize::new(0),
            restoration,
        }
    }
}

// Remote deletes run off the menu slot so local menus stay free while ops.live stays held until completion.
fn handle_delete(
    line: &str,
    mut state: Snapshot,
    published: &Arc<Mutex<Snapshot>>,
    completed: &Arc<Mutex<(usize, Vec<Selected>)>>,
    output: &Sender<OpMsg>,
    cancel: &Cancellation,
    mounts: Option<&MountSnap>,
) -> bool {
    let remote_mounts = remote::mounts_for("delete", line, &[], None, &state, mounts);
    if remote_mounts.is_empty() || cancel.check().is_err() {
        let reply = if cancel.check().is_ok() {
            state.handle_request_listed(
                line,
                Vec::new(),
                None,
                Listed::default(),
                &Registry::default(),
                cancel,
            )
        } else {
            response(line, Err("Menu request cancelled.".into()))
        };
        let Ok(mut done) = completed.lock() else {
            return false;
        };
        *done = (state.id, state.items.clone());
        let Ok(guard) = published.lock() else {
            return false;
        };
        publish_snapshot(guard, state, cancel);
        return output.send(OpMsg::MenuDeleteDone { line: reply }).is_ok();
    }
    let token = field_usize(line, "token").unwrap_or(0);
    let review = match state
        .take_deletion(token)
        .and_then(|review| Ok((review, super::super::trashdelete::recovery_root()?)))
    {
        Ok(pair) => pair,
        Err(error) => {
            let Ok(mut done) = completed.lock() else {
                return false;
            };
            *done = (state.id, state.items.clone());
            let Ok(guard) = published.lock() else {
                return false;
            };
            publish_snapshot(guard, state, cancel);
            return output
                .send(OpMsg::MenuDeleteDone {
                    line: response(line, Err(error)),
                })
                .is_ok();
        }
    };
    let (id, items) = (state.id, state.items.clone());
    let Ok(guard) = published.lock() else {
        return false;
    };
    publish_snapshot(guard, state, cancel);
    let (req_line, cancel, completed, output) = (
        line.to_owned(),
        cancel.clone(),
        Arc::clone(completed),
        output.clone(),
    );
    std::thread::spawn(move || {
        let (review, recovery) = review;
        let reply = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            review.delete(&recovery, &cancel)
        })) {
            Ok(Ok(result)) => response(&req_line, Ok(result)),
            Ok(Err(error)) => response(
                &req_line,
                Ok(format!(r#""stale":true,"error":"{}""#, escape(&error))),
            ),
            Err(_) => response(&req_line, Err(remote::stopped_error())),
        };
        if let Ok(mut done) = completed.lock() {
            *done = (id, items);
        }
        let _ = output.send(OpMsg::MenuDeleteDone { line: reply });
    });
    true
}

// Sample catalogue request: {"c":"menuaction","op":"applications","id":7}.
fn catalogue(
    snapshot: Arc<Mutex<Snapshot>>,
    replies: Sender<OpMsg>,
    registry: Registry,
    wake: CancelWake,
) -> Arc<MenuSlot> {
    let slot = Arc::new(MenuSlot::default());
    let queued = Arc::clone(&slot);
    std::thread::spawn(move || {
        let _close = CloseOnExit(Arc::clone(&queued));
        while let Some((line, paths, cursor, listed, cancel, mounts)) = queued.take() {
            let Ok(state) = snapshot.lock().map(|state| state.clone()) else {
                break;
            };
            let ctx = WorkerCtx {
                registry: &registry,
                wake: &wake,
                published: None,
            };
            let (reply, _, _) = run_request(
                "applications",
                (line, paths, cursor, listed, cancel, mounts),
                state,
                &ctx,
            );
            if replies.send(OpMsg::Meta { line: reply }).is_err() {
                break;
            }
        }
    });
    slot
}

#[cfg(test)]
#[path = "menu_validation_tests.rs"]
mod tests;
