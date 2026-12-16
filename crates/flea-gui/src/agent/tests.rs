//! Unit tests for Tier 0 redaction, diff ring, query pagination, and wait predicates.
use super::{
    capabilities,
    diff::{AgentTracker, SnapshotMeta, StoredSnapshot, MAX_RING_BYTES, MAX_RING_ENTRIES},
    query,
    redact::{
        is_secret_key, redact_json_secrets, redact_secret, sanitize_excerpt, sanitize_text,
        REDACTED,
    },
    snapshot::{self, MAX_ROW_LIMIT},
    snapshot_pane::cursor_window_bounds,
    wait::{self, Predicate, WaitQueue, WaitState},
};
use crate::visual::{number, object};
use flea::ipc::agent_wire as rpc;
use flea::jsondoc::Json;
use std::sync::mpsc;

#[test]
fn redaction_hides_secrets_and_sanitizes_bidi_and_controls() {
    assert_eq!(redact_secret("hunter2"), REDACTED);
    for key in [
        "passphrase",
        "password",
        "networkPassword",
        "recovery_key",
        "recoveryKey",
        "pin",
        "api_key",
        "apiKey",
        "unlockKey",
        "SSHPrivateKey",
        "API-KEY",
        "UNLOCK_KEY",
        "recovery-key",
        "auth_token",
    ] {
        assert!(is_secret_key(key), "expected secret key: {key}");
    }
    assert!(!is_secret_key("path"));
    assert!(!is_secret_key("keymap"));
    assert!(!is_secret_key("label"));

    let raw = object([
        ("label", Json::Str("Vault".into())),
        ("passphrase", Json::Str("top-secret-pass".into())),
        (
            "nested",
            object([
                ("privateKey", Json::Str("1111-2222-3333".into())),
                ("device", Json::Str("/dev/mapper/vault".into())),
            ]),
        ),
    ]);
    let redacted = redact_json_secrets(raw);
    assert_eq!(
        redacted.get("passphrase").and_then(Json::as_str),
        Some(REDACTED)
    );
    assert_eq!(
        redacted
            .get("nested")
            .and_then(|v| v.get("privateKey"))
            .and_then(Json::as_str),
        Some(REDACTED)
    );
    assert_eq!(
        redacted
            .get("nested")
            .and_then(|v| v.get("device"))
            .and_then(Json::as_str),
        Some("/dev/mapper/vault")
    );

    let spoofed =
        "report_\u{202e}gnp.sh\u{202c}\u{2066}\u{2069}\u{200e}\u{200f}\x00\x07\x1b\nline2\tcol";
    assert_eq!(sanitize_text(spoofed), "report_gnp.sh line2 col");

    assert_eq!(sanitize_text("a\u{2028}b\u{2029}c"), "a b c");
    let excerpt = "a\u{202e}b\nc\x00d\tefg";
    assert_eq!(sanitize_excerpt(excerpt, 6), "ab\ncd\t");
}

#[test]
fn single_line_sanitization_preserves_filename_joiners() {
    assert_eq!(
        sanitize_text("a\u{200b}\u{200c}b\u{200d}\u{2060}\u{feff}c"),
        "a\u{200c}b\u{200d}c"
    );
}

fn make_stored(revision: u64, path: &str, extra_pad: usize) -> StoredSnapshot {
    let surface = object([
        ("id", Json::Str("pane.0".into())),
        ("open", Json::Bool(true)),
        (
            "fields",
            object([
                ("path", Json::Str(path.into())),
                ("pad", Json::Str("x".repeat(extra_pad))),
            ]),
        ),
    ]);
    let meta = SnapshotMeta {
        revision,
        listing_id: 0,
        presented_frame: 0,
        idle: true,
    };
    StoredSnapshot::from_parts(
        &meta,
        vec![("pane.0".into(), surface)],
        vec!["settings".into()],
    )
}

fn tracked_snapshot(revision: u64, path: &str) -> snapshot::Collected {
    snapshot::Collected {
        meta: SnapshotMeta {
            revision,
            listing_id: 1,
            presented_frame: 3,
            idle: true,
        },
        stored: make_stored(revision, path, 0),
        modal_blocking: false,
    }
}

#[test]
fn snapshot_parameter_error_names_unknown_key() {
    let error = snapshot::Options::parse(Some(&object([("row_limt", number(1))]))).unwrap_err();
    assert_eq!(error.code, rpc::INVALID_PARAMS);
    assert!(error.message.contains("row_limt"));
}

#[test]
fn diff_ring_emits_incremental_delta_evicts_on_entry_and_byte_caps_and_trims_idle() {
    let mut tracker = AgentTracker::default();
    tracker.record(&mut make_stored(1, "/srv/files/a", 0));

    let options = snapshot::Options::default();
    let mut current = tracked_snapshot(2, "/srv/files/b");
    let delta = tracker.diff_since(1, &mut current, &options);
    assert_eq!(delta.get("full").and_then(Json::as_bool), Some(false));
    assert_eq!(delta.get("resync").and_then(Json::as_bool), Some(false));
    let updated = delta.get("updated").and_then(Json::as_array).unwrap();
    assert_eq!(updated.len(), 1);
    assert_eq!(
        updated[0]
            .get("changes")
            .and_then(|c| c.get("path"))
            .and_then(Json::as_str),
        Some("/srv/files/b")
    );

    // Push past MAX_RING_ENTRIES (16) so revision 1 is evicted.
    for rev in 3..=(MAX_RING_ENTRIES as u64 + 5) {
        tracker.record(&mut make_stored(rev, &format!("/srv/files/{rev}"), 0));
    }
    assert!(tracker.len() <= MAX_RING_ENTRIES);
    let current_rev = MAX_RING_ENTRIES as u64 + 6;
    let mut current = tracked_snapshot(current_rev, "/srv/files/latest");
    let resync = tracker.diff_since(1, &mut current, &options);
    assert_eq!(resync.get("full").and_then(Json::as_bool), Some(true));
    assert_eq!(resync.get("resync").and_then(Json::as_bool), Some(true));
    assert_eq!(
        resync.get("reason").and_then(Json::as_str),
        Some("base_evicted_or_unknown")
    );

    // Byte cap (512 KiB): each snapshot ~140 KiB, so at most 3 stay retained.
    for rev in 100..108 {
        tracker.record(&mut make_stored(rev, "/srv/files/big", 140 * 1024));
        assert!(tracker.retained_bytes() <= MAX_RING_BYTES);
    }
    assert_eq!(tracker.len(), 3);

    tracker.trim_idle();
    assert!(tracker.is_empty());
    assert_eq!(tracker.retained_bytes(), 0);
    assert_eq!(tracker.capacity(), 0);
}

#[test]
fn oversized_snapshots_advance_revision_only_when_content_changes() {
    let mut tracker = AgentTracker::default();
    let mut first = make_stored(7, "/srv/files/a", MAX_RING_BYTES);
    assert!(first.bytes > MAX_RING_BYTES);
    tracker.record(&mut first);
    let mut same = make_stored(first.revision, "/srv/files/a", MAX_RING_BYTES);
    tracker.record(&mut same);
    assert_eq!(same.revision, first.revision);

    let mut changed = make_stored(same.revision, "/srv/files/b", MAX_RING_BYTES);
    tracker.record(&mut changed);
    assert_eq!(changed.revision, same.revision + 1);
    tracker.record(&mut changed);
    assert_eq!(changed.revision, same.revision + 1);
    assert!(tracker.is_empty());
    assert_eq!(tracker.retained_bytes(), 0);
}

#[test]
fn query_matches_sanitized_text_from_request() {
    let params = query::Params::parse(Some(&object([(
        "text",
        Json::Str("re\u{202e}port\tA\u{200d}B".into()),
    )])))
    .unwrap();
    let needle = params.text.as_deref();
    assert!(query::matches_query("Report a\u{200d}b", needle));
    assert!(!query::matches_query("Report ab", needle));
}

#[test]
fn query_matching_pagination_and_cursor_slice_bounds() {
    assert!(query::matches_query(
        "Quarterly Report 2026.pdf",
        Some("report 2026")
    ));
    assert!(!query::matches_query(
        "Quarterly Report 2026.pdf",
        Some("report 2025")
    ));
    assert!(query::matches_query("anything", None));
    assert!(query::matches_query(
        "\u{00e9}tude M\u{00dc}NCHEN.pdf",
        Some("m\u{00fc}nchen \u{00c9}TUDE")
    ));

    let items: Vec<Json> = (0..120)
        .map(|i| object([("idx", number(i)), ("name", Json::Str(format!("f{i}.txt")))]))
        .collect();
    let page1 = query::paginate(7, items.clone(), 0, 50);
    assert_eq!(page1.get("total").and_then(Json::as_f64), Some(120.0));
    assert_eq!(page1.get("more").and_then(Json::as_f64), Some(70.0));
    assert_eq!(
        page1.get("items").and_then(Json::as_array).unwrap().len(),
        50
    );

    let page3 = query::paginate(7, items, 100, 999);
    assert_eq!(page3.get("limit").and_then(Json::as_f64), Some(50.0));
    assert_eq!(page3.get("more").and_then(Json::as_f64), Some(0.0));
    assert_eq!(
        page3.get("items").and_then(Json::as_array).unwrap().len(),
        20
    );

    assert_eq!(
        cursor_window_bounds(200, 1000, 1100, MAX_ROW_LIMIT),
        (50, 150)
    );
    assert_eq!(cursor_window_bounds(40, 0, 10, MAX_ROW_LIMIT), (0, 40));
    assert_eq!(
        snapshot::Options::parse(Some(&object([("row_limit", number(999))])))
            .unwrap()
            .row_limit,
        MAX_ROW_LIMIT
    );
}

#[test]
fn wait_predicate_parsing_matching_timeout_and_cancel() {
    assert!(wait::Params::parse(Some(&object([]))).is_err());
    let clamped = wait::Params::parse(Some(&object([
        ("revision_gt", number(5)),
        ("timeout_ms", number(999_999)),
    ])))
    .unwrap();
    assert_eq!(clamped.timeout_ms, wait::MAX_TIMEOUT_MS);

    let low = wait::Params::parse(Some(&object([
        ("settled", Json::Bool(true)),
        ("timeout_ms", number(1)),
    ])))
    .unwrap();
    assert_eq!(low.timeout_ms, wait::MIN_TIMEOUT_MS);

    let state = WaitState {
        revision: 10,
        listing_id: 2,
        presented_frame: 4,
        pending_requests: 0,
        listing_busy: false,
        path: "/srv/files/docs".into(),
        open_surfaces: vec!["window", "pane.0"],
    };
    let pred = Predicate {
        revision_gt: Some(9),
        presented_frame_gt: Some(3),
        settled: Some(true),
        surface_open: Some("pane.0".into()),
        surface_closed: Some("settings".into()),
        path_eq: Some("/srv/files/docs".into()),
        ..Default::default()
    };
    assert!(pred.matches(&state));

    let mut queue = WaitQueue::default();
    let (tx1, rx1) = mpsc::sync_channel(1);
    let (tx2, rx2) = mpsc::sync_channel(1);
    let id1 = queue.enqueue(1, pred, tx1).unwrap();
    let id2 = queue
        .enqueue(
            2,
            Predicate {
                path_eq: Some("/srv/files/other".into()),
                ..Default::default()
            },
            tx2,
        )
        .unwrap();
    assert_ne!(id1, id2);
    queue.wake_matching(&state);
    assert!(rx1.try_recv().unwrap().is_ok());
    assert!(rx2.try_recv().is_err());

    queue.expire(id2, &state);
    assert_eq!(rx2.try_recv().unwrap().unwrap_err().code, rpc::TIMEOUT);
    assert!(queue.is_empty());

    let (tx3, _rx3) = mpsc::sync_channel(1);
    queue
        .enqueue(
            9,
            Predicate {
                revision_gt: Some(99),
                ..Default::default()
            },
            tx3,
        )
        .unwrap();
    queue.cancel_client(9);
    assert!(queue.is_empty());
}

#[test]
fn wait_path_eq_matches_sanitized_path_on_both_sides() {
    let state = WaitState {
        revision: 1,
        listing_id: 1,
        presented_frame: 1,
        pending_requests: 0,
        listing_busy: false,
        path: "/srv/files/a\u{202e}b\u{200c}c\td".into(),
        open_surfaces: Vec::new(),
    };
    let path = state.json();
    let path = path.get("path").and_then(Json::as_str).unwrap();
    assert_eq!(path, "/srv/files/ab\u{200c}c d");
    for input in [path, "/srv/files/a\u{200b}b\u{200c}c\nd"] {
        let predicate = Predicate {
            path_eq: Some(input.into()),
            ..Default::default()
        };
        assert!(predicate.matches(&state));
    }
    let other = Predicate {
        path_eq: Some("/srv/files/abc d".into()),
        ..Default::default()
    };
    assert!(!other.matches(&state));
}

#[test]
fn capabilities_catalog_advertises_tier0_only_policy() {
    for role in ["browser", "picker"] {
        let cap = capabilities::catalog(role);
        assert_eq!(cap.get("role").and_then(Json::as_str), Some(role));
        let policy = cap.get("policy").unwrap();
        assert_eq!(policy.get("tier0").and_then(Json::as_bool), Some(true));
        assert_eq!(policy.get("tier1").and_then(Json::as_bool), Some(false));
        assert_eq!(policy.get("tier2").and_then(Json::as_bool), Some(false));
    }
}

pub(crate) fn request_presentation() -> gpui::RequestFrameOptions {
    gpui::RequestFrameOptions {
        require_presentation: true,
        ..Default::default()
    }
}

pub(crate) fn presentation(window: &gpui::Window) -> gpui::FrameTerminal {
    gpui::FrameTerminal {
        frame_id: window
            .presented_frames()
            .expect("test feedback enabled")
            .committed,
        outcome: gpui::FrameOutcome::Presented(gpui::PresentationTime {
            timestamp: None,
            clock_id: None,
        }),
    }
}
