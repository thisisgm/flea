//! Only a validated progress frame can extend a transfer's stall deadline.
use super::{empty_reply, protocol, Config, Event, Json, Process, Reply, Stop};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

struct Budget {
    deadline: Instant,
    cutoff: Instant,
    frames: usize,
    bytes: usize,
}

impl Budget {
    fn new(request: &Json, now: Instant, stall: Duration) -> Self {
        let op = request.get("op").and_then(Json::as_str).unwrap_or_default();
        let limit = if protocol::TRANSFER_OPERATIONS.contains(&op) {
            Duration::from_secs(protocol::TRANSFER_TIMEOUT_SECONDS)
        } else {
            stall
        };
        Self {
            deadline: now + stall.min(limit),
            cutoff: now + limit,
            frames: 0,
            bytes: 0,
        }
    }

    fn response(
        &mut self,
        message: &Json,
        expected: &str,
        size: usize,
        stall: Duration,
    ) -> Result<bool, String> {
        if protocol::response(message, expected)? {
            return Ok(true);
        }
        self.progress(size, Instant::now(), stall)?;
        Ok(false)
    }

    fn progress(&mut self, size: usize, now: Instant, stall: Duration) -> Result<(), String> {
        self.frames += 1;
        self.bytes += size;
        if self.frames > protocol::MAX_PROGRESS || self.bytes > protocol::MAX_PROGRESS_BYTES {
            return Err("too many plugin progress messages".into());
        }
        if now >= self.deadline {
            return Err("plugin timed out".into());
        }
        self.deadline = self.cutoff.min(now + stall);
        Ok(())
    }
}

pub(super) fn exchange(
    process: &mut Process,
    request: Option<&Json>,
    expected: Option<&str>,
    config: &Config,
    stop: &Stop,
    events: Option<&mpsc::SyncSender<Event>>,
) -> Result<Reply, String> {
    let Some(request) = request else {
        return Ok(empty_reply());
    };
    let expected = expected.unwrap_or("done");
    let mut budget = Budget::new(request, Instant::now(), config.request_timeout);
    process.write(request, budget.deadline, stop)?;
    let mut latest = None;
    loop {
        let (message, size) = process.read(expected, budget.deadline, stop)?;
        if budget.response(&message, expected, size, config.request_timeout)? {
            return Ok(Reply {
                message,
                progress: latest.into_iter().collect(),
            });
        }
        if let Some(events) = events {
            let event = Event::Progress(message.clone(), budget.deadline);
            if !send(events, event, budget.deadline, stop) {
                return Err("plugin progress consumer stopped".into());
            }
        }
        latest = Some(message);
    }
}

pub(super) fn send(
    events: &mpsc::SyncSender<Event>,
    mut event: Event,
    deadline: Instant,
    stop: &Stop,
) -> bool {
    loop {
        match events.try_send(event) {
            Ok(()) => return true,
            Err(mpsc::TrySendError::Disconnected(_)) => return false,
            Err(mpsc::TrySendError::Full(held)) => event = held,
        }
        if stop.is_set() || Instant::now() >= deadline {
            return false;
        }
        thread::sleep(Duration::from_millis(5));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jsondoc::parse;

    #[test]
    fn fractional_progress_cannot_renew_the_stall_deadline() {
        let request = parse(r#"{"op":"copy"}"#).unwrap();
        let stall = Duration::from_secs(30);
        let mut budget = Budget::new(&request, Instant::now() - stall / 2, stall);
        let deadline = budget.deadline;
        let line = br#"{"op":"progress","done":1.0000000000000001,"total":1}"#;
        let message = protocol::parse(line).unwrap();
        assert_eq!(
            budget.response(&message, "done", line.len(), stall),
            Err("invalid plugin progress".into())
        );
        assert_eq!(budget.deadline, deadline);
        assert_eq!((budget.frames, budget.bytes), (0, 0));
    }

    #[test]
    fn progress_renews_only_transfers_and_never_past_one_hour() {
        let start = Instant::now();
        let stall = Duration::from_secs(30);
        for (op, _, _) in protocol::OPERATIONS {
            let request = parse(&format!(r#"{{"op":"{op}"}}"#)).unwrap();
            let mut budget = Budget::new(&request, start, stall);
            if matches!(op, "copy" | "move" | "delete" | "send" | "run") {
                for second in 1..3600 {
                    let now = start + Duration::from_secs(second);
                    budget.progress(4200, now, stall).unwrap();
                }
                let cutoff = start + Duration::from_secs(3600);
                assert_eq!(budget.deadline, cutoff);
                assert!(budget.progress(42, cutoff, stall).is_err());
            } else {
                budget.progress(42, start + stall / 2, stall).unwrap();
                assert_eq!(budget.deadline, start + stall);
            }
        }
    }

    #[test]
    fn progress_floods_are_bounded_by_count_and_wire_bytes() {
        let request = parse(r#"{"op":"send"}"#).unwrap();
        let now = Instant::now();
        let stall = Duration::from_secs(30);
        for (size, count) in [
            (50, protocol::MAX_PROGRESS),
            (
                protocol::MAX_MESSAGE,
                protocol::MAX_PROGRESS_BYTES / protocol::MAX_MESSAGE,
            ),
        ] {
            let mut budget = Budget::new(&request, now, stall);
            for _ in 0..count {
                budget.progress(size, now, stall).unwrap();
            }
            assert!(budget.progress(size, now, stall).is_err());
        }
    }
}
