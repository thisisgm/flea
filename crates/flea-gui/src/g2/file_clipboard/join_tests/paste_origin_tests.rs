//! A pasted path belongs to the pane, tab and clipboard offer of its own key press, however late the clipboard answers.
use super::paste_image_tests::{mixed, name_image, SHA};
use super::paste_offer_tests::{files, ENDED, FAILED, OLD_CUT};
use super::paste_path_tests::{
    folder, notice, open, place, settle, write, wrote_files, NONE, NOTHING,
};
use super::{edit, key, reply, Handle};
use crate::{
    backend::{Backend, Event},
    window::{pane::PaneHost, startup::View, user_keys_tests::cleanup},
};
use flea::protocol::Reply;
use gpui::{ClipboardItem, Image, ImageFormat, TestAppContext};

pub(super) const EMPTY: &str =
    r#"{"t":"clip","op":"get","ok":true,"clip":"none","paths":[],"token":""}"#;

pub(super) fn side(cx: &mut TestAppContext, handle: Handle, side: usize) -> String {
    edit(cx, handle, |shell, _, _| {
        shell.panes[side].as_ref().unwrap().pane.place().to_owned()
    })
}

pub(super) fn answer(cx: &mut TestAppContext, handle: Handle, side: usize, line: &str) {
    edit(cx, handle, |shell, window, cx| {
        shell.receive(side, Backend::test_reply_line(line), window, cx)
    });
}

pub(super) fn empty(path: &str, listing: usize) -> [Reply; 2] {
    let listed = Reply::Listed {
        path: path.into(),
        total: 0,
    };
    let rows = Reply::Rows {
        start: 0,
        listing,
        rows: Vec::new(),
    };
    [listed, rows]
}

// A second pane at /right with its own backend; the first keeps the focus.
pub(super) fn dual(cx: &mut TestAppContext, handle: Handle) -> impl FnMut() -> Vec<String> + use<> {
    let (backend, mut lines) = Backend::test_lines();
    edit(cx, handle, |shell, window, cx| {
        let mut right = PaneHost::new("/right".into(), None, 620., &shell.locale);
        right.backend = Some(backend);
        right.pane.use_executor(cx.background_executor().clone());
        shell.panes[1] = Some(right);
        shell.lifecycle.attach(1);
        shell.view = View::Dual;
        for landed in empty("/right", 1) {
            shell.receive(1, Event::Reply(landed), window, cx);
        }
        shell.focus_pane(0, cx);
    });
    cx.run_until_parked();
    move || std::iter::from_fn(&mut lines).collect()
}

fn quit(cx: &mut TestAppContext, handle: Handle) {
    edit(cx, handle, |shell, _, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn a_tab_opened_before_the_files_answer_never_takes_the_paste(cx: &mut TestAppContext) {
    let (root, dir) = folder("photos");
    for back in [false, true] {
        let (handle, mut lines) = open(cx);
        write(cx, &dir);
        key(cx, handle, "ctrl-v");
        assert!(lines().iter().any(|line| line.contains("clipGet")));
        edit(cx, handle, |shell, window, cx| {
            shell.open_tab(0, "/files".into(), window, cx);
            if back {
                assert!(shell.tab_action("tabPrevious", window, cx));
            }
        });
        lines();
        reply(cx, handle, EMPTY);
        settle(cx, handle);
        assert_eq!(place(cx, handle), "/files", "came back: {back}");
        assert!(!wrote_files(&lines()), "came back: {back}");
        quit(cx, handle);
    }
    cleanup(&root);
}

#[gpui::test]
fn a_late_answer_on_the_other_side_leaves_the_newer_paste_alone(cx: &mut TestAppContext) {
    let (root, dir) = folder("photos");
    let (handle, _lines) = open(cx);
    let _right = dual(cx, handle);
    reply(cx, handle, NONE);
    edit(cx, handle, |shell, window, cx| {
        shell.focus_pane(1, cx);
        assert!(shell.clipboard_action("paste", window, cx));
        shell.focus_pane(0, cx);
    });
    write(cx, &dir);
    edit(cx, handle, |shell, window, cx| {
        assert!(shell.clipboard_action("paste", window, cx));
        let late = Backend::test_reply_line(EMPTY);
        shell.receive(1, late, window, cx);
    });
    settle(cx, handle);
    assert_eq!(side(cx, handle, 0), dir, "the focused side's paste lands");
    assert_eq!(side(cx, handle, 1), "/right");
    quit(cx, handle);
    cleanup(&root);
}

#[gpui::test]
fn a_menu_paste_lands_on_its_own_unfocused_pane(cx: &mut TestAppContext) {
    let (root, dir) = folder("photos");
    for (text, watched) in [(dir.as_str(), true), (dir.as_str(), false), ("words", true)] {
        let (handle, _lines) = open(cx);
        let mut right = dual(cx, handle);
        if watched {
            answer(cx, handle, 1, NONE);
        }
        write(cx, text);
        edit(cx, handle, |shell, window, cx| {
            shell.open_menu(1, None, (700., 300.), window, cx);
            let capture = shell.menu.captured.clone().expect("the menu opened");
            assert_eq!((capture.side, shell.focus_side), (1, 0));
            assert!(shell.clipboard_menu(&capture, "paste", "", &[], window, cx));
        });
        if !watched {
            answer(cx, handle, 1, EMPTY);
        }
        settle(cx, handle);
        let landed = if text == dir { &dir } else { "/right" };
        assert_eq!(side(cx, handle, 1), landed, "{text} watched: {watched}");
        assert_eq!(side(cx, handle, 0), "/files");
        assert_eq!(notice(cx, handle) == NOTHING, text != dir, "{text}");
        assert!(!wrote_files(&right()));
        quit(cx, handle);
    }
    cleanup(&root);
}

#[gpui::test]
fn focus_that_moves_first_drops_the_menu_paste(cx: &mut TestAppContext) {
    let (root, dir) = folder("photos");
    let (handle, _lines) = open(cx);
    let _right = dual(cx, handle);
    answer(cx, handle, 1, NONE);
    write(cx, &dir);
    edit(cx, handle, |shell, window, cx| {
        shell.open_menu(1, None, (700., 300.), window, cx);
        let capture = shell.menu.captured.clone().unwrap();
        assert!(shell.clipboard_menu(&capture, "paste", "", &[], window, cx));
        shell.focus_pane(1, cx);
    });
    settle(cx, handle);
    assert_eq!(side(cx, handle, 1), "/right");
    quit(cx, handle);
    cleanup(&root);
}

#[gpui::test]
fn the_offer_that_stood_at_the_key_press_is_the_one_pasted(cx: &mut TestAppContext) {
    let (root, dir) = folder("photos");
    let png = ClipboardItem::new_image(&Image::from_bytes(ImageFormat::PNG, vec![1]));
    for (first, opened) in [(dir.as_str(), dir.as_str()), ("no such path", "/files")] {
        let (handle, mut lines) = open(cx);
        write(cx, first);
        key(cx, handle, "ctrl-v");
        // The image is copied before the backend has answered for files.
        cx.update(|cx| cx.write_clipboard(gpui::ClipboardKind::Standard, png.clone()));
        reply(cx, handle, EMPTY);
        settle(cx, handle);
        assert_eq!(place(cx, handle), opened, "{first}");
        assert!(!wrote_files(&lines()), "{first}: the newer image stays put");
        quit(cx, handle);
    }
    cleanup(&root);
}

#[gpui::test]
fn an_unanswered_copy_vouches_only_for_itself_once_the_watch_fails(cx: &mut TestAppContext) {
    let foreign = OLD_CUT
        .replace("changed", "get")
        .replace(r#""clip":"#, r#""ok":true,"clip":"#);
    let old = files(&["/old/a"], true);
    let words = ClipboardItem::new_string("words".into());
    // Whether a foreign cut displaced the copy, what is offered at the press, the read's answer, and what may paste.
    for (displaced, offered, read, pastes) in [
        (true, &words, FAILED, None),
        (true, &words, &*foreign, None),
        (true, &old, FAILED, Some("/old/a")),
        (false, &words, FAILED, Some("/files/a.txt")),
    ] {
        let (handle, mut lines) = open(cx);
        key(cx, handle, "ctrl-c");
        reply(cx, handle, r#"{"t":"paths","paths":["/files/a.txt"]}"#);
        assert!(lines().iter().any(|line| line.contains("clipSet")));
        if displaced {
            reply(cx, handle, OLD_CUT);
        }
        reply(cx, handle, ENDED);
        cx.update(|cx| cx.write_clipboard(gpui::ClipboardKind::Standard, offered.clone()));
        key(cx, handle, "ctrl-v");
        let mut sent = lines();
        let what = format!("displaced: {displaced} {offered:?} {read}");
        let asked = sent.iter().any(|line| line.contains("clipGet"));
        assert_eq!(asked, displaced, "{what}: {sent:?}");
        if asked {
            assert!(!wrote_files(&sent), "nothing before the read: {sent:?}");
            reply(cx, handle, read);
        }
        settle(cx, handle);
        sent.extend(lines());
        assert_eq!(wrote_files(&sent), pastes.is_some(), "{what}: {sent:?}");
        let named = |line: &&String| line.contains("collisions") || line.contains("transfer");
        assert!(
            sent.iter()
                .filter(named)
                .all(|line| line.contains(pastes.unwrap())),
            "{what}: {sent:?}"
        );
        quit(cx, handle);
    }
}

#[gpui::test]
fn a_displaced_copy_still_unanswered_lets_the_read_name_the_newer_cut(cx: &mut TestAppContext) {
    let read = r#"{"t":"clip","op":"get","ok":true,"clip":"cut","paths":["/other/b"],"token":"B"}"#;
    let set = r#"{"t":"clip","op":"set","ok":true,"token":"OWN"}"#;
    // How many copies were displaced, and how many of them are answered before the read.
    for (copies, first) in [(1, 0), (1, 1), (2, 0), (2, 1)] {
        let what = format!("{first} of {copies} first");
        let (handle, mut lines) = open(cx);
        for copy in 0..copies {
            key(cx, handle, "ctrl-c");
            let resolved = format!(r#"{{"t":"paths","paths":["/files/{copy}"]}}"#);
            reply(cx, handle, &resolved);
        }
        let sent = lines();
        let sets = sent.iter().filter(|line| line.contains("clipSet")).count();
        assert_eq!(sets, copies, "{sent:?}");
        reply(cx, handle, OLD_CUT);
        reply(cx, handle, ENDED);
        cx.update(|cx| {
            cx.write_clipboard(gpui::ClipboardKind::Standard, files(&["/other/b"], true))
        });
        key(cx, handle, "ctrl-v");
        let sent = lines();
        assert!(sent.iter().any(|line| line.contains("clipGet")), "{what}");
        assert!(!wrote_files(&sent), "nothing before the read: {sent:?}");
        let answer = |own: usize| set.replace("OWN", &format!("own-{own}"));
        (0..first).for_each(|own| reply(cx, handle, &answer(own)));
        let revision = |cx: &mut TestAppContext| {
            edit(cx, handle, |shell, _, _| shell.clipboard.board.revision())
        };
        let before = revision(cx);
        reply(cx, handle, read);
        settle(cx, handle);
        assert_eq!(revision(cx), before + 1, "{what}: the read is accepted");
        let sent = lines();
        let asked = sent.iter().filter(|line| line.contains("collisions"));
        let asked: Vec<_> = asked.collect();
        assert!(
            asked.len() == 1 && asked[0].contains(r#"["/other/b"]"#),
            "{what}: {sent:?}"
        );
        (first..copies).for_each(|own| reply(cx, handle, &answer(own)));
        assert_eq!(revision(cx), before + 1, "{what}: a late set moves nothing");
        assert!(!wrote_files(&lines()), "{what}");
        quit(cx, handle);
    }
}

pub(super) const FIRST_COPY: [&str; 3] = [
    r#"{"t":"collisions","id":1,"total":0,"names":[],"mergeable":false}"#,
    r#"{"t":"transferstarted","id":7,"n":1,"moving":false}"#,
    r#"{"t":"transferdone","id":7,"ok":1,"failed":0,"skipped":0,"cancelled":false,"retryPaths":[],"durable":false,"note":""}"#,
];

#[gpui::test]
fn a_displaced_copy_named_again_never_lets_a_retry_move_the_old_cut(cx: &mut TestAppContext) {
    let named = |op: &str, token: &str| {
        format!(
            r#"{{"t":"clip","op":"{op}","ok":true,"clip":"copy","paths":["/files/0"],"token":"{token}"}}"#
        )
    };
    let token = "a".repeat(32);
    let (changed, get) = (named("changed", &token), named("get", &token));
    // The set's own answer: the token the watcher and the read name, another one, or a refusal.
    let set = |own: &str| format!(r#"{{"t":"clip","op":"set","ok":true,"token":"{own}"}}"#);
    let refused = r#"{"t":"clip","op":"set","ok":false,"error":"refused"}"#.to_owned();
    for set in [set(&token), set(&"b".repeat(32)), refused] {
        for order in [
            [&changed, &set, &get],
            [&changed, &get, &set],
            [&set, &changed, &get],
            [&set, &get, &changed],
            [&get, &changed, &set],
            [&get, &set, &changed],
        ] {
            let what = format!("{order:?}");
            let (handle, mut lines) = open(cx);
            key(cx, handle, "ctrl-c");
            reply(cx, handle, r#"{"t":"paths","paths":["/files/0"]}"#);
            assert!(lines().iter().any(|line| line.contains("clipSet")));
            reply(cx, handle, OLD_CUT);
            reply(cx, handle, ENDED);
            cx.update(|cx| {
                cx.write_clipboard(gpui::ClipboardKind::Standard, files(&["/files/0"], false))
            });
            key(cx, handle, "ctrl-v");
            let sent = lines();
            assert!(sent.iter().any(|line| line.contains("clipGet")), "{what}");
            assert!(!wrote_files(&sent), "nothing before the read: {sent:?}");
            let revision = |cx: &mut TestAppContext| {
                edit(cx, handle, |shell, _, _| shell.clipboard.board.revision())
            };
            let before = revision(cx);
            order.iter().for_each(|line| reply(cx, handle, line));
            settle(cx, handle);
            let asks = |press: &str, sent: &[String]| {
                let asked = |line: &&String| line.contains("collisions");
                let asked: Vec<_> = sent.iter().filter(asked).cloned().collect();
                assert!(
                    asked.len() == 1 && asked[0].contains(r#"["/files/0"]"#),
                    "{press} {what}: {sent:?}"
                );
                assert!(sent.iter().all(|line| !line.contains("/old/a")), "{sent:?}");
            };
            asks("first", &lines());
            assert_eq!(revision(cx), before + 1, "{what}: the copy is taken once");
            // The first copy runs to its end, so the retry is asked and not refused as busy.
            for line in FIRST_COPY {
                reply(cx, handle, line);
            }
            let sent = lines();
            assert!(
                sent.iter().any(|line| line.contains(r#""c":"transfer""#)),
                "{what}: {sent:?}"
            );
            assert!(sent.iter().all(|line| !line.contains("/old/a")), "{sent:?}");
            // The folder is listed again after the copy, and a paste waits for that listing.
            edit(cx, handle, |shell, window, cx| {
                for landed in empty("/files", 4) {
                    shell.receive(0, Event::Reply(landed), window, cx);
                }
            });
            key(cx, handle, "ctrl-v");
            let mut sent = lines();
            // Another owner took the same files beside the publish, so a read says which stands.
            let beside = set.contains(&"b".repeat(32));
            let read = sent.iter().any(|line| line.contains("clipGet"));
            assert_eq!(read, beside, "{what}: {sent:?}");
            if beside {
                assert!(!wrote_files(&sent), "nothing before the read: {sent:?}");
                reply(cx, handle, &get);
            }
            settle(cx, handle);
            sent.extend(lines());
            asks("retry", &sent);
            quit(cx, handle);
        }
    }
}

#[gpui::test]
fn an_image_offered_beside_a_path_is_what_pastes(cx: &mut TestAppContext) {
    let (root, dir) = folder("photos");
    let (handle, mut lines) = open(cx);
    // The watch still says nothing is held when GPUI reads the new offer.
    reply(cx, handle, NONE);
    lines();
    cx.update(|cx| cx.write_clipboard(gpui::ClipboardKind::Standard, mixed(&dir)));
    key(cx, handle, "ctrl-v");
    name_image(cx, handle, &lines(), SHA);
    settle(cx, handle);
    assert_eq!(place(cx, handle), "/files");
    let sent = lines();
    assert!(
        sent.len() == 1 && sent[0].contains(r#""c":"pasteimage""#) && sent[0].contains(SHA),
        "{sent:?}"
    );
    quit(cx, handle);
    cleanup(&root);
}
