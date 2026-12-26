use super::host_sync::{batch_paths_with_limits, json_reply_string_len, json_string_wire_len};
use super::regression_tests::{answer_ok, id_op, rig, set_viewport};
use super::*;
use crate::backend::Event;
use flea::{
    jsondoc::parse,
    plugin_runtime::protocol::MAX_MESSAGE,
    ui_logic_plugin_settings::{
        emblems::{validate_request, Emblem, MAX_PATHS},
        wire,
    },
};
use gpui::TestAppContext;

pub(super) fn request_paths(line: &str) -> Vec<String> {
    parse(line)
        .unwrap()
        .get("request")
        .and_then(|r| r.get("paths"))
        .and_then(Json::as_array)
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap().to_owned())
        .collect()
}

fn reply_synced_all(paths: &[String]) -> String {
    wire::compact(&Json::Obj(vec![
        ("op".into(), Json::Str("emblems".into())),
        (
            "emblems".into(),
            Json::Obj(
                paths
                    .iter()
                    .map(|p| (p.clone(), Json::Arr(vec![Json::Str("synced".into())])))
                    .collect(),
            ),
        ),
    ]))
}

#[gpui::test]
fn more_than_256_visible_paths_across_windows_and_grid_drain_all_batches(cx: &mut TestAppContext) {
    let (_host, out, mut lines) = rig(cx);
    let w1 = cx.add_window(|_, _| gpui::Empty);
    let w2 = cx.add_window(|_, _| gpui::Empty);
    let h1 = gpui::AnyWindowHandle::from(w1);
    let h2 = gpui::AnyWindowHandle::from(w2);

    // Window 1 has a large Grid of 200 items, Window 2 has 180 items (380 total > 256).
    let win1_names: Vec<String> = (0..200).map(|i| format!("g{i:03}.png")).collect();
    let win2_names: Vec<String> = (0..180).map(|i| format!("f{i:03}.txt")).collect();
    w1.update(cx, |_, window, cx| {
        begin_frame(window, cx);
        let mut frame = Frame::new(Some("/grid"), cx);
        for name in &win1_names {
            let _ = frame.row(name, [None, None], cx);
        }
        frame.finish(window, cx);
    })
    .unwrap();
    w2.update(cx, |_, window, cx| {
        begin_frame(window, cx);
        let mut frame = Frame::new(Some("/list"), cx);
        for name in &win2_names {
            let _ = frame.row(name, [None, None], cx);
        }
        frame.finish(window, cx);
    })
    .unwrap();
    cx.run_until_parked();

    // Window 1 painted and asked first; window 2's frame then restarts the queue with both windows.
    let first = lines().expect("window 1 asks for its own viewport");
    let first_batch = request_paths(&first);
    assert_eq!(first_batch.len(), 200);
    answer_ok(&out, id_op(&first).0, &reply_synced_all(&first_batch), cx);

    let mut seen = HashSet::new();
    let mut batches = 0usize;
    while let Some(line) = lines() {
        assert!(line.len() <= MAX_MESSAGE);
        let doc = parse(&line).unwrap();
        assert_eq!(validate_request(doc.get("request").unwrap()), Ok(()));
        let (id, op) = id_op(&line);
        assert_eq!(op, "emblems");
        let batch = request_paths(&line);
        assert!(!batch.is_empty() && batch.len() <= MAX_PATHS);
        for path in &batch {
            assert!(
                seen.insert(path.clone()),
                "duplicate path across batches: {path}"
            );
        }
        batches += 1;
        answer_ok(&out, id, &reply_synced_all(&batch), cx);
    }
    assert!(
        batches >= 2,
        "expected >=2 batches for 380 paths, got {batches}"
    );
    assert_eq!(seen.len(), 380);

    // Every visible path in both windows now resolves its synced emblem.
    cx.update(|cx| {
        let mut f1 = Frame::new(Some("/grid"), cx);
        for name in &win1_names {
            assert_eq!(f1.row(name, [None, None], cx), [Some(Emblem::Synced), None]);
        }
        let mut f2 = Frame::new(Some("/list"), cx);
        for name in &win2_names {
            assert_eq!(f2.row(name, [None, None], cx), [Some(Emblem::Synced), None]);
        }
    });

    // Viewport change mid-drain drops stale queued batches instead of sending old paths.
    let old_paths: Vec<String> = (0..320).map(|i| format!("/old/p{i:03}")).collect();
    let old_refs: Vec<&str> = old_paths.iter().map(String::as_str).collect();
    cx.update(|cx| {
        cx.default_global::<EmblemService>().windows.remove(&h2);
        set_viewport(h1, &old_refs, cx);
    });
    let first_old = lines().expect("first batch of old viewport");
    let (old_id, _) = id_op(&first_old);
    assert_eq!(request_paths(&first_old).len(), MAX_PATHS);

    // Navigate to /new while batch 1 is still in flight; batch 2 of /old must be dropped.
    cx.update(|cx| set_viewport(h1, &["/new/only.txt"], cx));
    answer_ok(&out, old_id, r#"{"op":"emblems","emblems":{}}"#, cx);
    let next_line = lines().expect("new viewport batch after navigation");
    assert_eq!(request_paths(&next_line), vec!["/new/only.txt".to_owned()]);
    let (new_id, _) = id_op(&next_line);
    answer_ok(&out, new_id, r#"{"op":"emblems","emblems":{}}"#, cx);
    assert!(lines().is_none(), "stale queued batch must be dropped");
}

#[gpui::test]
fn escaped_filenames_split_under_64kib_wire_limit_and_oversized_path_is_skipped(
    cx: &mut TestAppContext,
) {
    let (_host, out, mut lines) = rig(cx);
    let handle = gpui::AnyWindowHandle::from(cx.add_window(|_, _| gpui::Empty));

    // 100 filenames each containing 100 backslashes and 100 control bytes:
    // raw path.len() is ~207 bytes (~24 KiB total), but JSON escaping expands to ~81 KiB > 64 KiB.
    let escaped_paths: Vec<String> = (0..100)
        .map(|i| format!("/esc/{}{}_{i:03}", "\\".repeat(100), "\x01".repeat(100)))
        .collect();
    let refs: Vec<&str> = escaped_paths.iter().map(String::as_str).collect();
    cx.update(|cx| set_viewport(handle, &refs, cx));

    let mut received = HashSet::new();
    let mut batches = 0usize;
    while let Some(line) = lines() {
        assert!(
            line.len() <= MAX_MESSAGE,
            "wire line exceeded 64 KiB limit: {} bytes",
            line.len()
        );
        let (id, op) = id_op(&line);
        assert_eq!(op, "emblems");
        let batch = request_paths(&line);
        assert!(!batch.is_empty());
        for p in &batch {
            received.insert(p.clone());
        }
        batches += 1;
        answer_ok(&out, id, &reply_synced_all(&batch), cx);
    }
    assert!(
        batches >= 2,
        "escaped filenames must split across multiple batches, got {batches}"
    );
    assert_eq!(received.len(), 100);

    // Pure 350-backslash filenames (100 paths): raw ~39 KiB (<56 KiB), escaped ~71 KiB (>64 KiB).
    let backslash_paths: Vec<String> = (0..100)
        .map(|i| format!("/bs/{}_{i:03}", "\\".repeat(350)))
        .collect();
    let bs_refs: Vec<&str> = backslash_paths.iter().map(String::as_str).collect();
    cx.update(|cx| set_viewport(handle, &bs_refs, cx));
    let mut bs_seen = HashSet::new();
    let mut bs_batches = 0usize;
    while let Some(line) = lines() {
        assert!(line.len() <= MAX_MESSAGE);
        let (id, _) = id_op(&line);
        let batch = request_paths(&line);
        for p in &batch {
            bs_seen.insert(p.clone());
        }
        bs_batches += 1;
        answer_ok(&out, id, &reply_synced_all(&batch), cx);
    }
    assert!(bs_batches >= 2);
    assert_eq!(bs_seen.len(), 100);

    // A single pathological path exceeding the request wire cap is skipped without poisoning siblings.
    let small_a = "/ok/a.txt".to_owned();
    let giant = format!("/giant/{}", "\\".repeat(400));
    let small_b = "/ok/b.txt".to_owned();
    assert!(json_string_wire_len(&giant) > 700);
    let planned = batch_paths_with_limits(
        &[small_a.clone(), giant, small_b.clone()],
        120,
        MAX_PATHS,
        512,
        512,
    );
    assert_eq!(planned.len(), 1);
    assert_eq!(planned[0], vec![small_a, small_b]);

    // An ASCII-only encoder doubles each three-byte character and writes an emoji-range pair as two escapes.
    assert_eq!(
        json_reply_string_len("/a\"\u{6587}\u{10348}"),
        2 + 2 + 2 + 6 + 12
    );
    let wide: Vec<String> = (0..4)
        .map(|i| format!("/{i}{}", "\u{6587}".repeat(20)))
        .collect();
    let planned = batch_paths_with_limits(&wide, 120, MAX_PATHS, 4096, 64 + 2 * (124 + 36));
    assert_eq!(planned.iter().map(Vec::len).collect::<Vec<_>>(), [2, 2]);
}

#[gpui::test]
fn constant_invalidations_do_not_starve_later_batches(cx: &mut TestAppContext) {
    let (_host, out, mut lines) = rig(cx);
    let handle = gpui::AnyWindowHandle::from(cx.add_window(|_, _| gpui::Empty));
    let paths: Vec<String> = (0..600).map(|i| format!("/busy/f{i:03}")).collect();
    let refs: Vec<&str> = paths.iter().map(String::as_str).collect();
    cx.update(|cx| set_viewport(handle, &refs, cx));

    let mut seen = HashSet::new();
    for _ in 0..3 {
        let line = lines().expect("each round asks for one batch");
        let (id, _) = id_op(&line);
        let batch = request_paths(&line);
        seen.extend(batch.iter().cloned());
        out.try_send(Event::Plugins(
            r#"{"t":"pluginevent","plugin":"example.emblems","message":{"op":"invalidate"}}"#
                .into(),
        ))
        .unwrap();
        answer_ok(&out, id, &reply_synced_all(&batch), cx);
        cx.executor()
            .advance_clock(host_sync::INVALIDATION_MIN_INTERVAL * 2);
        cx.run_until_parked();
    }
    assert_eq!(seen.len(), 600, "every visible path gets a turn");

    // Once the invalidations stop, everything asked before the last one is asked again and the queue drains.
    let mut again = HashSet::new();
    while let Some(line) = lines() {
        let batch = request_paths(&line);
        again.extend(batch.iter().cloned());
        answer_ok(&out, id_op(&line).0, &reply_synced_all(&batch), cx);
    }
    assert_eq!(
        again.len(),
        600,
        "an invalidation still refreshes every visible path"
    );
}
