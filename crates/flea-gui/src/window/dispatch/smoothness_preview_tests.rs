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
    let (shell, mut cx) = open(cx, "/files");
    let code = |name| file(name, "text-x-rust", "Rust source", 0o100644);
    land(
        &shell,
        &mut cx,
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
    local(&shell, &mut cx, "/files");

    key(&mut cx, "down");
    let immediate = lines();
    assert_eq!(field(ask(&immediate, "meta"), "row"), 1);

    cx.advance_clock(Duration::from_millis(20));
    key(&mut cx, "down");
    assert!(preview_work(&lines())
        .iter()
        .any(|line| line.contains("/files/skipped-folder")));

    for _ in 0..2 {
        cx.advance_clock(Duration::from_millis(20));
        key(&mut cx, "down");
        let requests = lines();
        assert!(preview_work(&requests).is_empty(), "{requests:?}");
    }
    cx.advance_clock(Duration::from_millis(79));
    draw(&mut cx);
    let requests = lines();
    assert!(preview_work(&requests).is_empty(), "{requests:?}");

    cx.advance_clock(Duration::from_millis(1));
    draw(&mut cx);
    let requests = lines();
    let work = preview_work(&requests);
    assert_eq!(work.len(), 1, "{requests:?}");
    assert!(work[0].contains("/files/last-folder"));
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn retained_refresh_preserves_the_pending_preview_and_queues_cursor_keys_silently(
    cx: &mut TestAppContext,
) {
    let (shell, mut cx) = open(cx, "/files");
    cx.update(|window, _| window.activate_window());
    land(
        &shell,
        &mut cx,
        "/files",
        vec![
            file("pending.rs", "text-x-rust", "Rust source", 0o100644),
            folder("next"),
        ],
        2,
    );
    let requested = local(&shell, &mut cx, "/files");
    let generation = field(ask(&requested, "meta"), "token");

    let notice_before = notice(&shell, &mut cx);
    answer(&shell, &mut cx, r#"{"t":"changed","path":"/files"}"#);
    cx.advance_clock(Duration::from_millis(400));
    draw(&mut cx);
    assert!(shell.read_with(&cx, |shell, _| {
        shell.panes[0].as_ref().unwrap().pane.swap.retains_rows()
    }));
    key(&mut cx, "down");
    assert_eq!(notice(&shell, &mut cx), notice_before);
    assert_eq!(
        shell.read_with(&cx, |shell, cx| {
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
    land(
        &shell,
        &mut cx,
        "/files",
        vec![
            file("pending.rs", "text-x-rust", "Rust source", 0o100644),
            folder("next"),
        ],
        3,
    );
    assert_eq!(
        shell.read_with(&cx, |shell, _| shell.panes[0].as_ref().unwrap().pane.cursor),
        1
    );
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn quick_look_repeat_settles_the_card_and_defers_the_listing_watch(cx: &mut TestAppContext) {
    let (shell, mut cx) = open(cx, "/files");
    let photos = (0..10)
        .map(|row| {
            file(
                &format!("photo-{row}.jpg"),
                "image-jpeg",
                "JPEG image",
                0o100644,
            )
        })
        .collect();
    land(&shell, &mut cx, "/files", photos, 5);
    local(&shell, &mut cx, "/files");
    cx.update(|window, app| {
        shell.update(app, |shell, cx| {
            assert!(shell.open_quick_look(0, window, cx));
        })
    });
    draw(&mut cx);
    let _ = lines();
    answer(&shell, &mut cx, r#"{"t":"changed","path":"/files"}"#);
    for row in 1..=9 {
        cx.advance_clock(Duration::from_millis(60));
        key(&mut cx, "down");
        draw(&mut cx);
        shell.read_with(&cx, |shell, _| {
            assert_eq!(shell.panes[0].as_ref().unwrap().pane.cursor, row);
            assert_eq!(shell.quick_look.as_ref().unwrap().row, Some(1));
        });
        let asks = lines();
        assert!(
            !asks.iter().any(|line| line.contains(r#""c":"list""#)),
            "{asks:?}"
        );
        if row > 1 {
            assert!(
                !asks
                    .iter()
                    .any(|line| line.contains(r#""consumer":"columns""#)
                        || line.contains(r#""consumer":"quickLook""#)),
                "{asks:?}"
            );
        }
    }
    cx.advance_clock(Duration::from_millis(70));
    draw(&mut cx);
    assert_eq!(
        shell.read_with(&cx, |shell, _| shell.quick_look.as_ref().unwrap().row),
        Some(9)
    );
    let requests = lines();
    assert_eq!(field(ask(&requests, "meta"), "row"), 9);
    assert!(!requests.iter().any(|line| line.contains(r#""c":"list""#)));

    cx.advance_clock(Duration::from_millis(529));
    draw(&mut cx);
    assert!(!lines().iter().any(|line| line.contains(r#""c":"list""#)));
    cx.advance_clock(Duration::from_millis(1));
    draw(&mut cx);
    assert_eq!(
        lines()
            .iter()
            .filter(|line| line.contains(r#""c":"list""#))
            .count(),
        1
    );
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}
