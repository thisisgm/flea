//! Two panes watch one clipboard, and the slower one's late cut never takes the paste of a newer copy.
use super::paste_offer_tests::{files, ENDED};
use super::paste_origin_tests::{answer, dual, empty, FIRST_COPY};
use super::paste_path_tests::{open, settle, wrote_files};
use super::{edit, key, reply, Handle};
use crate::backend::Event;
use gpui::TestAppContext;

const OTHER: &str =
    r#"{"t":"clip","op":"changed","clip":"copy","paths":["/other/x"],"token":"X","skipped":0}"#;
const REFUSED: &str = r#"{"t":"clip","op":"set","ok":false,"error":"refused"}"#;

fn token(letter: &str) -> String {
    letter.repeat(32)
}

fn set(own: &str) -> String {
    format!(r#"{{"t":"clip","op":"set","ok":true,"token":"{own}"}}"#)
}

fn cut() -> String {
    let own = token("a");
    format!(
        r#"{{"t":"clip","op":"changed","clip":"cut","paths":["/files/0"],"token":"{own}","skipped":0}}"#
    )
}

fn copy(op: &str) -> String {
    let own = token("b");
    format!(
        r#"{{"t":"clip","op":"{op}","ok":true,"clip":"copy","paths":["/files/1"],"token":"{own}","skipped":0}}"#
    )
}

// Publishes the cut and the copy on the left; the clipboard holds the copy from then on.
fn published(cx: &mut TestAppContext, handle: Handle, lines: &mut impl FnMut() -> Vec<String>) {
    for (press, path) in [("ctrl-x", "/files/0"), ("ctrl-c", "/files/1")] {
        key(cx, handle, press);
        reply(
            cx,
            handle,
            &format!(r#"{{"t":"paths","paths":["{path}"]}}"#),
        );
        let sent = lines();
        assert!(
            sent.iter()
                .any(|line| line.contains("clipSet") && line.contains(path)),
            "{sent:?}"
        );
    }
    cx.update(|cx| cx.write_clipboard(gpui::ClipboardKind::Standard, files(&["/files/1"], false)));
}

// The left watcher names both before the copy is answered.
fn held(cx: &mut TestAppContext, handle: Handle, lines: &mut impl FnMut() -> Vec<String>) {
    published(cx, handle, lines);
    for line in [OTHER, &set(&token("a")), &cut(), &copy("changed")] {
        reply(cx, handle, line);
    }
    assert!(!wrote_files(&lines()));
}

fn asks_copy(what: &str, sent: &[String]) {
    let asked: Vec<_> = sent
        .iter()
        .filter(|line| line.contains("collisions"))
        .collect();
    assert!(
        asked.len() == 1 && asked[0].contains(r#"["/files/1"]"#),
        "{what}: {sent:?}"
    );
    assert!(
        sent.iter().all(|line| !line.contains("/files/0")),
        "{what}: {sent:?}"
    );
}

// Runs the asked copy to its end and lists the folder again, which a retry waits for.
fn finish(
    cx: &mut TestAppContext,
    handle: Handle,
    lines: &mut impl FnMut() -> Vec<String>,
    what: &str,
) {
    for line in FIRST_COPY {
        reply(cx, handle, line);
    }
    let sent = lines();
    let transfer = sent
        .iter()
        .find(|line| line.contains(r#""c":"transfer""#))
        .unwrap_or_else(|| panic!("{what}: {sent:?}"));
    assert!(
        transfer.contains("/files/1") && !transfer.contains("move"),
        "{what}: {transfer}"
    );
    assert!(
        sent.iter().all(|line| !line.contains("/files/0")),
        "{what}: {sent:?}"
    );
    edit(cx, handle, |shell, window, cx| {
        for landed in empty("/files", 4) {
            shell.receive(0, Event::Reply(landed), window, cx);
        }
    });
}

// Presses paste on the left and answers the read, if one is asked, with the copy the clipboard holds.
fn press(
    cx: &mut TestAppContext,
    handle: Handle,
    lines: &mut impl FnMut() -> Vec<String>,
) -> (bool, Vec<String>) {
    key(cx, handle, "ctrl-v");
    let mut sent = lines();
    let read = sent.iter().any(|line| line.contains("clipGet"));
    if read {
        assert!(!wrote_files(&sent), "nothing before the read: {sent:?}");
        reply(cx, handle, &copy("get"));
    }
    settle(cx, handle);
    sent.extend(lines());
    (read, sent)
}

#[gpui::test]
fn a_late_cut_from_the_other_pane_never_takes_the_held_copys_paste(cx: &mut TestAppContext) {
    // The copy's own answer: its token, another one, or a refusal.
    for own in [set(&token("b")), set(&token("c")), REFUSED.to_owned()] {
        for last in [copy("changed"), ENDED.to_owned()] {
            let what = format!("{own} {last}");
            let (handle, mut lines) = open(cx);
            let _right = dual(cx, handle);
            held(cx, handle, &mut lines);
            answer(cx, handle, 1, &cut());
            reply(cx, handle, &own);
            let (read, sent) = press(cx, handle, &mut lines);
            assert!(read, "{what}: the watchers disagree");
            asks_copy(&format!("first {what}"), &sent);
            finish(cx, handle, &mut lines, &what);
            answer(cx, handle, 1, &last);
            let (read, sent) = press(cx, handle, &mut lines);
            assert!(!read, "{what}: settled");
            asks_copy(&format!("retry {what}"), &sent);
            edit(cx, handle, |shell, _, _| shell.stop_for_app_quit());
        }
    }
}

#[gpui::test]
fn foreign_files_on_either_watcher_never_make_a_late_cut_look_new(cx: &mut TestAppContext) {
    let (x, a, b) = (OTHER.to_owned(), cut(), copy("changed"));
    let (own_a, own_b, ended) = (set(&token("a")), set(&token("b")), ENDED.to_owned());
    // Each reply with the side it reaches; the right watcher lags behind, and may stop there.
    let orders: [&[(usize, &String)]; 6] = [
        &[(0, &own_a), (0, &x), (0, &a), (0, &b), (1, &a), (0, &own_b)],
        &[
            (0, &own_a),
            (0, &x),
            (0, &a),
            (0, &b),
            (1, &a),
            (0, &own_b),
            (1, &ended),
        ],
        &[
            (0, &x),
            (0, &own_a),
            (0, &a),
            (0, &b),
            (0, &own_b),
            (1, &x),
            (1, &a),
        ],
        &[
            (0, &x),
            (0, &own_a),
            (0, &a),
            (0, &b),
            (0, &own_b),
            (1, &x),
            (1, &a),
            (1, &ended),
        ],
        &[(1, &x), (0, &own_a), (1, &a), (0, &own_b), (0, &b)],
        &[(1, &x), (1, &a), (0, &own_a), (0, &own_b)],
    ];
    for order in orders {
        let what = format!("{order:?}");
        let (handle, mut lines) = open(cx);
        let _right = dual(cx, handle);
        published(cx, handle, &mut lines);
        for (side, line) in order {
            answer(cx, handle, *side, line);
        }
        assert!(!wrote_files(&lines()));
        let (_, sent) = press(cx, handle, &mut lines);
        asks_copy(&format!("first {what}"), &sent);
        finish(cx, handle, &mut lines, &what);
        let (_, sent) = press(cx, handle, &mut lines);
        asks_copy(&format!("retry {what}"), &sent);
        edit(cx, handle, |shell, _, _| shell.stop_for_app_quit());
    }
}

#[gpui::test]
fn a_cut_offered_again_after_the_copy_is_moved_once_the_read_names_it(cx: &mut TestAppContext) {
    let (handle, mut lines) = open(cx);
    let _right = dual(cx, handle);
    held(cx, handle, &mut lines);
    reply(cx, handle, &set(&token("b")));
    answer(cx, handle, 1, &cut());
    cx.update(|cx| cx.write_clipboard(gpui::ClipboardKind::Standard, files(&["/files/0"], true)));
    key(cx, handle, "ctrl-v");
    assert!(lines().iter().any(|line| line.contains("clipGet")));
    let get = cut().replace(r#""op":"changed""#, r#""op":"get","ok":true"#);
    reply(cx, handle, &get);
    settle(cx, handle);
    for line in FIRST_COPY {
        reply(cx, handle, line);
    }
    let sent = lines();
    assert!(
        sent.iter()
            .any(|line| line.contains(r#""op":"move""#) && line.contains("/files/0")),
        "{sent:?}"
    );
    edit(cx, handle, |shell, _, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn a_late_cut_from_the_other_pane_never_takes_a_retry_after_the_read(cx: &mut TestAppContext) {
    let (get, own, other) = (copy("get"), set(&token("b")), set(&token("c")));
    let (late, refused) = (cut(), REFUSED.to_owned());
    // The replies the press still waits for, each with the side it reaches.
    for order in [
        [(0, &get), (0, &own), (1, &late)],
        [(0, &get), (1, &late), (0, &own)],
        [(0, &own), (0, &get), (1, &late)],
        [(0, &own), (1, &late), (0, &get)],
        [(1, &late), (0, &get), (0, &own)],
        [(1, &late), (0, &own), (0, &get)],
        [(0, &get), (1, &late), (0, &other)],
        [(0, &get), (1, &late), (0, &refused)],
        [(0, &get), (0, &refused), (1, &late)],
        [(0, &get), (0, &other), (1, &late)],
        [(0, &refused), (0, &get), (1, &late)],
        [(0, &other), (0, &get), (1, &late)],
    ] {
        let what = format!("{order:?}");
        let (handle, mut lines) = open(cx);
        let _right = dual(cx, handle);
        held(cx, handle, &mut lines);
        key(cx, handle, "ctrl-v");
        let sent = lines();
        assert!(sent.iter().any(|line| line.contains("clipGet")), "{what}");
        assert!(!wrote_files(&sent), "nothing before the read: {sent:?}");
        for (side, line) in order {
            answer(cx, handle, side, line);
        }
        settle(cx, handle);
        asks_copy(&format!("first {what}"), &lines());
        finish(cx, handle, &mut lines, &what);
        let (_, sent) = press(cx, handle, &mut lines);
        asks_copy(&format!("retry {what}"), &sent);
        edit(cx, handle, |shell, _, _| shell.stop_for_app_quit());
    }
}
