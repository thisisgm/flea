//! The folder writer coalesces adjacent navigation and column width writes under one store lock.
use super::Message;
use flea::{jsondoc::Json, uistore::Store};
use std::{
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

const WRITE_WINDOW: Duration = Duration::from_millis(125);

/// Only values the next patch replaces may wait; a sort or a density choice is written at once.
fn coalescible(patch: &Option<Json>) -> bool {
    patch
        .as_ref()
        .and_then(Json::as_object)
        .is_some_and(|fields| {
            fields
                .iter()
                .all(|(key, _)| matches!(key.as_str(), "lastPath" | "lastTabs" | "columnWidths"))
        })
}

pub(super) fn run(
    queue: mpsc::Receiver<Message>,
    done: &AtomicUsize,
    store: impl Fn() -> Result<Store, String>,
) {
    let mut next = None;
    while let Some(message) = next.take().or_else(|| queue.recv().ok()) {
        let (patch, failure) = match message {
            // Everything sent before the flush is written, so the closing window can go on.
            Message::Flush(written) => {
                let _ = written.send(());
                continue;
            }
            Message::Patch(patch, failure) => (patch, failure),
        };
        let waits = coalescible(&patch);
        let mut batch = vec![(patch, failure)];
        let cutoff = Instant::now() + WRITE_WINDOW;
        while waits && next.is_none() {
            let left = cutoff.saturating_duration_since(Instant::now());
            match queue.recv_timeout(left) {
                Ok(Message::Patch(patch, failure)) if coalescible(&patch) => {
                    batch.push((patch, failure));
                }
                Ok(message) => next = Some(message),
                Err(_) => break,
            }
        }
        write_batch(&store, &batch);
        done.fetch_add(batch.len(), Ordering::Release);
    }
}

/// One locked read and one rename for the whole batch; a refused patch never takes its neighbours with it.
fn write_batch(store: &impl Fn() -> Result<Store, String>, batch: &[(Option<Json>, String)]) {
    let mut refused = vec![false; batch.len()];
    let written = store().and_then(|store| {
        store.transform(|state| {
            let mut state = state.clone();
            for ((patch, _), refused) in batch.iter().zip(&mut refused) {
                match patch
                    .as_ref()
                    .map(|patch| flea::uistate::patched(&state, patch))
                {
                    Some(Ok(next)) => state = next,
                    _ => *refused = true,
                }
            }
            if refused.iter().all(|refused| *refused) {
                return Err("no patch in this batch is valid".into());
            }
            Ok(state)
        })
    });
    for ((_, failure), refused) in batch.iter().zip(refused) {
        if refused || written.is_err() {
            eprintln!("flea-gui: {failure}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flea::jsondoc::parse;
    use std::cell::Cell;

    #[test]
    fn a_burst_costs_one_write_and_a_refused_patch_drops_alone() {
        let root = crate::dirwake::tests::scratch("folder-writer");
        let opened = Cell::new(0);
        let store = || {
            opened.set(opened.get() + 1);
            Ok(Store::at(
                &root.path().join("state"),
                &root.path().join("config"),
            ))
        };
        let (queue, patches) = mpsc::channel();
        let send = |text: &str| {
            queue
                .send(Message::Patch(parse(text).ok(), "not saved".into()))
                .unwrap();
        };
        for path in ["/a", "/b", "/c"] {
            send(&format!(r#"{{"lastPath":"{path}"}}"#));
        }
        send("not json");
        send(r#"{"sort":{"key":"size","reverse":true}}"#);
        send(r#"{"lastPath":"/d"}"#);
        let (written, flushed) = mpsc::channel();
        queue.send(Message::Flush(written)).unwrap();
        drop(queue);
        let done = AtomicUsize::new(0);
        run(patches, &done, store);
        assert_eq!(flushed.try_recv(), Ok(()));
        assert_eq!(
            done.load(Ordering::Acquire),
            6,
            "each patch is acknowledged"
        );
        assert_eq!(opened.get(), 4, "the three folder steps share one write");
        let state = store().unwrap().read();
        assert_eq!(state.get("lastPath").and_then(Json::as_str), Some("/d"));
        let sort = state.get("sort").and_then(|sort| sort.get("key"));
        assert_eq!(sort.and_then(Json::as_str), Some("size"));
    }
}
