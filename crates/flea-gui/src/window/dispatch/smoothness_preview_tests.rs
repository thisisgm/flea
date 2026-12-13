use super::*;
use crate::window::dispatch::{
    queued_navigation_tests::key,
    rename_tests::{draw, notice},
    test_shell::land,
};

fn lines() -> Vec<String> {
    LINES.with(|slot| {
        let mut out = Vec::new();
        for reader in slot.borrow_mut().iter_mut() {
            out.extend(std::iter::from_fn(&mut *reader));
        }
        out
    })
}

fn preview_work(lines: &[String]) -> Vec<&str> {
    lines
        .iter()
        .filter(|line| {
            line.contains(r#""c":"meta""#)
                || line.contains(r#""c":"peek""#) && line.contains(r#""child":true"#)
                || line.contains(r#""c":"code""#) && line.contains(r#""path":"/files/"#)
        })
        .map(String::as_str)
        .collect()
}

fn folder(name: &str) -> RowFacts {
    RowFacts {
        name: name.into(),
        dir: true,
        mode: 0o40755,
        ..Default::default()
    }
}

#[gpui::test]
fn rapid_steps_skip_file_previews_and_child_scans_until_the_cursor_settles(
    cx: &mut TestAppContext,
) {
    let (shell, cx) = open(cx, "/files");
    let code = |name| file(name, "text-x-rust", "Rust source", 0o100644);
    land(
        &shell,
        cx,
        "/files",
        vec![
            code("start.rs"),
            code("tap.rs"),
            folder("skipped-folder"),
            code("skipped.rs"),
            folder("last-folder"),
        ],
        5,
    );
    local(&shell, cx, "/files");

    key(cx, "down");
    let immediate = lines();
    assert_eq!(field(ask(&immediate, "meta"), "row"), 1);

    for _ in 0..3 {
        cx.executor().advance_clock(Duration::from_millis(20));
        key(cx, "down");
        let requests = lines();
        assert!(preview_work(&requests).is_empty(), "{requests:?}");
    }
    cx.executor().advance_clock(Duration::from_millis(79));
    draw(cx);
    let requests = lines();
    assert!(preview_work(&requests).is_empty(), "{requests:?}");

    cx.executor().advance_clock(Duration::from_millis(1));
    draw(cx);
    let requests = lines();
    let work = preview_work(&requests);
    assert_eq!(work.len(), 1, "{requests:?}");
    assert!(work[0].contains("/files/last-folder"));
    shell.update(cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn retained_refresh_preserves_the_pending_preview_and_queues_cursor_keys_silently(
    cx: &mut TestAppContext,
) {
    let (shell, cx) = open(cx, "/files");
    land(
        &shell,
        cx,
        "/files",
        vec![
            file("pending.rs", "text-x-rust", "Rust source", 0o100644),
            folder("next"),
        ],
        2,
    );
    let requested = local(&shell, cx, "/files");
    let generation = field(ask(&requested, "meta"), "token");

    let notice_before = notice(&shell, cx);
    answer(&shell, cx, r#"{"t":"changed","path":"/files"}"#);
    cx.executor().advance_clock(Duration::from_millis(400));
    draw(cx);
    assert!(shell.read_with(cx, |shell, _| {
        shell.panes[0].as_ref().unwrap().pane.swap.retains_rows()
    }));
    key(cx, "down");
    assert_eq!(notice(&shell, cx), notice_before);
    assert_eq!(
        shell.read_with(cx, |shell, cx| {
            let preview = shell.selection_preview(0).unwrap();
            preview
                .read(cx)
                .pending
                .as_ref()
                .map(|frame| frame.generation)
        }),
        Some(generation)
    );
    assert!(!lines()
        .iter()
        .any(|line| line.contains(r#""c":"thumbcancel""#)));
    shell.update(cx, |shell, _| shell.stop_for_app_quit());
}
