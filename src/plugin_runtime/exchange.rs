//! Only a validated progress frame can extend a transfer's stall deadline.
use super::{empty_reply, protocol, Config, Event, EventSink, Json, Process, Reply, Stop};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

const MAX_INVALIDATIONS_PER_SECOND: usize = 64;
const INVALIDATION_WINDOW: Duration = Duration::from_secs(1);
const INLINE_FLOOD_PACE_BYTES: usize = 8 * 1024;
const INLINE_FLOOD_PACE_WAIT: Duration = Duration::from_millis(5);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Overflow {
    Clear,
    Pending,
}

/// Shared 1-second rate limiter for both idle and inline `emblems` invalidations.
/// Bursts past the cap coalesce into one trailing full `{"op":"invalidate"}` at window end.
pub(super) struct InvalidationLimiter {
    window_start: Instant,
    count: usize,
    overflow: Overflow,
}

impl InvalidationLimiter {
    pub(super) fn new(now: Instant) -> Self {
        Self {
            window_start: now,
            count: 0,
            overflow: Overflow::Clear,
        }
    }

    fn full_invalidation() -> Json {
        Json::Obj(vec![("op".into(), Json::Str("invalidate".into()))])
    }

    pub(super) fn flush_due(&mut self, now: Instant, sink: Option<&EventSink>) {
        if now.duration_since(self.window_start) < INVALIDATION_WINDOW {
            return;
        }
        self.window_start = now;
        self.count = 0;
        if self.overflow == Overflow::Pending {
            self.overflow = Overflow::Clear;
            self.count = 1;
            if let Some(sink) = sink {
                sink(Self::full_invalidation());
            }
        }
    }

    pub(super) fn record(&mut self, msg: Json, now: Instant, sink: Option<&EventSink>) -> bool {
        if now.duration_since(self.window_start) >= INVALIDATION_WINDOW {
            self.window_start = now;
            self.count = 0;
            if self.overflow == Overflow::Pending {
                self.overflow = Overflow::Clear;
                self.count = 1;
                if let Some(sink) = sink {
                    sink(Self::full_invalidation());
                }
                return true;
            }
        }
        if self.count < MAX_INVALIDATIONS_PER_SECOND {
            self.count += 1;
            if let Some(sink) = sink {
                sink(msg);
            }
            true
        } else {
            self.overflow = Overflow::Pending;
            false
        }
    }

    pub(super) fn is_throttled(&self, now: Instant) -> bool {
        self.count >= MAX_INVALIDATIONS_PER_SECOND
            && now.duration_since(self.window_start) < INVALIDATION_WINDOW
    }

    pub(super) fn next_window(&self, now: Instant) -> Option<Duration> {
        if self.is_throttled(now) || self.overflow == Overflow::Pending {
            Some(INVALIDATION_WINDOW.saturating_sub(now.duration_since(self.window_start)))
        } else {
            None
        }
    }
}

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
        } else if op == "emblems" {
            stall.min(Duration::from_secs(protocol::EMBLEM_TIMEOUT_SECONDS))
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

fn inline_flood_pace(
    delivered: bool,
    size: usize,
    discarded_bytes: &mut usize,
) -> Option<Duration> {
    if delivered {
        *discarded_bytes = 0;
        return None;
    }
    *discarded_bytes = discarded_bytes.saturating_add(size.max(1));
    let chunks = *discarded_bytes / INLINE_FLOOD_PACE_BYTES;
    if chunks == 0 {
        return None;
    }
    *discarded_bytes %= INLINE_FLOOD_PACE_BYTES;
    let steps = u32::try_from(chunks).unwrap_or(u32::MAX);
    Some(INLINE_FLOOD_PACE_WAIT.saturating_mul(steps))
}

pub(super) fn exchange(
    process: &mut Process,
    request: Option<&Json>,
    expected: Option<&str>,
    config: &Config,
    stop: &Stop,
    events: Option<&mpsc::SyncSender<Event>>,
    limiter: &mut InvalidationLimiter,
) -> Result<Reply, String> {
    let Some(request) = request else {
        return Ok(empty_reply());
    };
    let expected = expected.unwrap_or("done");
    let mut budget = Budget::new(request, Instant::now(), config.request_timeout);
    process.write(request, budget.deadline, stop)?;
    let mut latest = None;
    let allows_invalidate = config.manifest.block("emblems").is_some();
    let mut discarded_bytes = 0usize;
    loop {
        let (message, size) = process.read(expected, budget.deadline, stop)?;
        if allows_invalidate && message.get("op").and_then(Json::as_str) == Some("invalidate") {
            protocol::invalidation(&message)?;
            let now = Instant::now();
            if let Some(wait) = inline_flood_pace(
                limiter.record(message, now, config.on_event.as_ref()),
                size,
                &mut discarded_bytes,
            ) {
                stop.wait(-1, 0, (now + wait).min(budget.deadline));
            }
            continue;
        }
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
            } else if op == "emblems" {
                let emblem_limit = Duration::from_secs(protocol::EMBLEM_TIMEOUT_SECONDS);
                budget
                    .progress(42, start + emblem_limit / 2, stall)
                    .unwrap();
                assert_eq!(budget.deadline, start + emblem_limit);
                assert!(budget.progress(42, start + emblem_limit, stall).is_err());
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

    #[test]
    fn inline_flood_pace_waits_5ms_per_8kib_of_discarded_lines() {
        let mut discarded = 0;
        assert_eq!(inline_flood_pace(false, 8191, &mut discarded), None);
        assert_eq!(
            inline_flood_pace(false, 1, &mut discarded),
            Some(Duration::from_millis(5))
        );
        assert_eq!(discarded, 0);
        assert_eq!(
            inline_flood_pace(false, 20 * 1024, &mut discarded),
            Some(Duration::from_millis(10))
        );
        assert_eq!(discarded, 4 * 1024);
        assert_eq!(inline_flood_pace(true, 32, &mut discarded), None);
        assert_eq!(discarded, 0);
    }
}
