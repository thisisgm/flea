//! Requests and events that waited for an undo or a remote read go back through the gates.
use super::*;
use crate::backend::opsdispatch::undowork::writes_by_path;

pub(in crate::backend::run) fn replay_undo_queued(
    out: &mut impl Write,
    st: &mut State,
    services: &mut Services<'_>,
    gate: &mut Gate,
    jobs: &mut Option<&mut crate::backend::searchjobs::Gate>,
) -> bool {
    if services.ops.undo.running() {
        return false;
    }
    let waiting = services.ops.undo.take_queued();
    replay_waiting(waiting, out, st, services, gate, jobs)
}

// Hands accepted lines to the gates again, in order, as if each had just arrived; true when one asked the loop to quit.
// A line that need not wait for a remote scan passes it, because quit gives a hung scan up with everything behind it.
// A sort or a window ends by its own limit and quit keeps it for a write, so every line stays in order behind those.
pub(in crate::backend::run) fn replay_waiting(
    mut waiting: VecDeque<String>,
    out: &mut impl Write,
    st: &mut State,
    services: &mut Services<'_>,
    gate: &mut Gate,
    jobs: &mut Option<&mut crate::backend::searchjobs::Gate>,
) -> bool {
    // A scan already out was sent after these lines, so it holds back no write by path, a tag write included.
    let scan_was_out = gate.holds();
    let mut behind = VecDeque::new();
    while let Some(line) = waiting.pop_front() {
        if gate.holds() {
            let passes = !gate.reading()
                && (listwork::limit::independent(&line, &behind)
                    || (scan_was_out && !listwork::limit::op_waits(&behind) && writes_by_path(&line)));
            if !passes {
                behind.push_back(line);
                continue;
            }
        } else if st.contents.away.reading() {
            waiting.push_front(line);
            st.contents.away.prepend(waiting);
            break;
        }
        if handle_with_jobs(&line, out, st, services, gate, jobs.as_deref_mut()) == Control::Quit {
            return true;
        }
    }
    // Ahead of any newer gate arrivals, so order never breaks on switch, undo, or quit.
    gate.prepend(behind);
    false
}

pub(in crate::backend::run) fn replay_undo_held_events(
    out: &mut impl Write,
    st: &mut State,
    services: &mut Services<'_>,
    gate: &mut Gate,
    jobs: &mut Option<&mut crate::backend::searchjobs::Gate>,
) {
    if services.ops.undo.running() {
        return;
    }
    for held in services.ops.undo.take_held_events() {
        if gate.holds() {
            gate.hold(held);
            continue;
        }
        if st.contents.away.reading() {
            st.contents.away.hold(held);
            continue;
        }
        replay_event(held, out, st, services, gate, jobs);
    }
}

// A held event goes back through the gates the main loop asks: an undo out first, then the search out.
pub(in crate::backend::run) fn replay_event(
    held: Event,
    out: &mut impl Write,
    st: &mut State,
    services: &mut Services<'_>,
    gate: &mut Gate,
    jobs: &mut Option<&mut crate::backend::searchjobs::Gate>,
) {
    let Some(held) = services.ops.undo.hold_event(held, st) else {
        return;
    };
    let rest = match jobs.as_deref_mut() {
        Some(jobs) => jobs.route(
            held,
            st,
            out,
            services.tb,
            services.pool,
            services.loop_tx,
            &mut VecDeque::new(),
            gate.holds() || st.contents.away.reading(),
        ),
        None => Some(held),
    };
    if let Some(event) = rest {
        dispatch_event(event, out, st, services, gate, jobs.as_deref_mut());
    }
}
