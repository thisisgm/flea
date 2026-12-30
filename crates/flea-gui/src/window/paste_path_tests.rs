//! The pasted path's check held open on its worker: what ends it, and what its late answer may still do.
use super::*;
use crate::{
    backend::{Backend, Event},
    window::user_keys_tests::{await_keys, cleanup, mount_with_backend, scratch},
};
use gpui::Platform as _;
use gpui::{ClipboardItem, Entity, Image, ImageFormat, TestAppContext, VisualTestContext};
use std::sync::mpsc::{self, Sender};

const NONE: &str = r#"{"t":"clip","op":"changed","clip":"none","paths":[],"token":""}"#;
const FILES: &str =
    r#"{"t":"clip","op":"changed","clip":"copy","paths":["/srv/a"],"token":"T","skipped":0}"#;

fn mount(
    cx: &mut TestAppContext,
) -> (
    Entity<Shell>,
    VisualTestContext,
    impl FnMut() -> Vec<String> + use<>,
) {
    let (backend, mut lines) = Backend::test_lines();
    let file = std::path::PathBuf::from("/nonexistent/flea-paste/keys.toml");
    let (shell, mut cx) = mount_with_backend(cx, file, backend, |_, _, _| {});
    receive(&shell, &mut cx, NONE);
    (shell, cx, move || std::iter::from_fn(&mut lines).collect())
}

fn receive(shell: &Entity<Shell>, cx: &mut VisualTestContext, line: &str) {
    let event: Event = Backend::test_reply_line(line);
    shell.update_in(cx, |shell, window, cx| shell.receive(0, event, window, cx));
    cx.run_until_parked();
}

// Pastes text whose check waits on its worker until the sender speaks.
fn held(shell: &Entity<Shell>, cx: &mut VisualTestContext, result: io::Result<bool>) -> Sender<()> {
    let (release, wait) = mpsc::channel();
    let (started, running) = mpsc::channel();
    cx.platform().write_clipboard(
        gpui::ClipboardKind::Standard,
        ClipboardItem::new_string("/slow/place".into()),
    );
    shell.update_in(cx, |shell, window, cx| {
        shell.arm_paste(0, true, None, cx);
        let armed = shell.user_keys.goto.take_armed(0).expect("the paste armed");
        let ask = PasteAsk::Image {
            dest: shell.panes[0].as_ref().unwrap().path.clone(),
            name: "image.png".into(),
            held: None,
            path_only: false,
        };
        let probe = move |_: &Path| {
            let _ = started.send(());
            let _ = wait.recv();
            result
        };
        shell.look_up_pasted(ask, armed, probe, window, cx);
    });
    cx.run_until_parked();
    running.recv_timeout(Duration::from_secs(5)).unwrap();
    release
}

fn finish(shell: &Entity<Shell>, cx: &mut VisualTestContext, release: Sender<()>) {
    let _ = release.send(());
    await_keys(|| {
        cx.run_until_parked();
        shell.read_with(cx, |shell, _| {
            shell.user_keys.goto.idle() && shell.user_keys.goto.at_rest()
        })
    });
    cx.run_until_parked();
}

fn place(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> String {
    shell.read_with(cx, |shell, _| {
        shell.panes[0].as_ref().unwrap().pane.place().to_owned()
    })
}

fn said(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> (String, Vec<String>) {
    shell.update(cx, |shell, cx| {
        shell.status_messages(cx, |messages, _| {
            let errors = messages.errors().iter().map(|entry| entry.text.clone());
            (messages.notice().to_owned(), errors.collect())
        })
    })
}

#[gpui::test]
fn a_path_that_turns_out_missing_never_saves_the_image_copied_meanwhile(cx: &mut TestAppContext) {
    let (shell, mut cx, mut lines) = mount(cx);
    lines();
    let release = held(&shell, &mut cx, Err(io::ErrorKind::NotFound.into()));
    let png = Image::from_bytes(ImageFormat::PNG, vec![1]);
    cx.platform().write_clipboard(
        gpui::ClipboardKind::Standard,
        ClipboardItem::new_image(&png),
    );
    receive(
        &shell,
        &mut cx,
        r#"{"t":"clip","op":"changed","clip":"image","paths":[],"token":""}"#,
    );
    finish(&shell, &mut cx, release);
    let sent = lines();
    assert!(
        sent.iter().all(|line| !line.contains("pasteimage")),
        "{sent:?}"
    );
    let (notice, errors) = said(&shell, &mut cx);
    assert_eq!(notice, "There is nothing to paste; y copies and x cuts.");
    assert!(errors.is_empty(), "{errors:?}");
}

#[gpui::test]
fn a_newer_paste_of_files_or_an_image_ends_the_check(cx: &mut TestAppContext) {
    let (shell, mut cx, mut lines) = mount(cx);
    let start = place(&shell, &mut cx);
    let image = r#"{"t":"clip","op":"changed","clip":"image","paths":[],"token":""}"#;
    let png = ClipboardItem::new_image(&Image::from_bytes(ImageFormat::PNG, vec![1]));
    for (offer, action, sent) in [
        (FILES, "paste", "collisions"),
        (image, "paste", "pasteimage"),
        (NONE, "movePaste", "pasteimage"),
    ] {
        receive(&shell, &mut cx, NONE);
        let release = held(&shell, &mut cx, Ok(true));
        receive(&shell, &mut cx, offer);
        cx.platform()
            .write_clipboard(gpui::ClipboardKind::Standard, png.clone());
        lines();
        shell.update_in(&mut cx, |shell, window, cx| {
            assert!(shell.clipboard_action(action, window, cx));
        });
        finish(&shell, &mut cx, release);
        assert_eq!(place(&shell, &mut cx), start, "{action}");
        let wrote = lines();
        assert!(wrote.iter().any(|line| line.contains(sent)), "{wrote:?}");
    }
}

#[gpui::test]
fn a_check_past_its_deadline_is_said_and_its_late_answer_opens_nothing(cx: &mut TestAppContext) {
    let (shell, mut cx, mut lines) = mount(cx);
    let start = place(&shell, &mut cx);
    lines();
    let release = held(&shell, &mut cx, Ok(true));
    cx.advance_clock(LOOKUP_TIMEOUT);
    cx.run_until_parked();
    shell.read_with(&cx, |shell, _| assert!(shell.user_keys.goto.idle()));
    let (_, errors) = said(&shell, &mut cx);
    assert!(
        errors.len() == 1 && errors[0].contains("/slow/place") && errors[0].contains("timed out"),
        "{errors:?}"
    );
    finish(&shell, &mut cx, release);
    assert_eq!(place(&shell, &mut cx), start);
    assert_eq!(said(&shell, &mut cx).1.len(), 1);
    let sent = lines();
    assert!(
        sent.iter().all(|line| !line.contains("pasteimage")),
        "{sent:?}"
    );
}

#[gpui::test]
fn a_full_pool_is_said_only_where_the_paste_was_made(cx: &mut TestAppContext) {
    let root = scratch();
    let (shell, mut cx, _lines) = mount(cx);
    let busy: Vec<_> = (0..4).map(|_| held(&shell, &mut cx, Ok(true))).collect();
    let paste = |shell: &Entity<Shell>, cx: &mut VisualTestContext, moves: bool| {
        cx.platform().write_clipboard(
            gpui::ClipboardKind::Standard,
            ClipboardItem::new_string(root.to_str().unwrap().into()),
        );
        shell.update_in(cx, |shell, window, cx| {
            assert!(shell.clipboard_action("paste", window, cx));
            if moves {
                let _ = shell.step(0, Step::Open("/other".into()), window, cx);
            }
        });
        cx.run_until_parked();
        said(shell, cx).1.len()
    };
    assert_eq!(paste(&shell, &mut cx, false), 1, "the busy pool is said");
    assert_eq!(
        paste(&shell, &mut cx, true),
        1,
        "but not in the next folder"
    );
    assert_eq!(place(&shell, &mut cx), "/other");
    let mut busy = busy.into_iter();
    let last = busy.next().unwrap();
    busy.for_each(|release| release.send(()).unwrap());
    finish(&shell, &mut cx, last);
    assert_eq!(place(&shell, &mut cx), "/other");
    cleanup(&root);
}

#[gpui::test]
fn an_image_gpui_could_not_read_is_refused_and_never_named(cx: &mut TestAppContext) {
    let (shell, mut cx, mut lines) = mount(cx);
    let image = r#"{"t":"clip","op":"changed","clip":"image","paths":[],"token":""}"#;
    receive(&shell, &mut cx, image);
    let reading = "Still reading the clipboard; try again.";
    for (read, notice, error) in [
        (Ok(None), reading, None),
        (Err(ClipboardReadError::TimedOut), reading, None),
        (Err(ClipboardReadError::TooLarge), "", Some("too large")),
    ] {
        lines();
        shell.update_in(&mut cx, |shell, window, cx| {
            shell.status_messages(cx, |messages, now| {
                messages.say("", false, "", Hint::None, now)
            });
            shell.arm_paste(0, true, None, cx);
            let mut armed = shell.user_keys.goto.take_armed(0).expect("the paste armed");
            armed.read = Some(gpui::Task::ready(read));
            let ask = PasteAsk::Image {
                dest: shell.panes[0].as_ref().unwrap().path.clone(),
                name: "image.png".into(),
                held: None,
                path_only: false,
            };
            shell.look_up_pasted(ask, armed, is_folder, window, cx);
        });
        cx.run_until_parked();
        let sent = lines();
        assert!(sent.is_empty(), "no image is asked for: {sent:?}");
        let (said, errors) = said(&shell, &mut cx);
        assert_eq!(said, notice);
        assert_eq!(errors.len(), usize::from(error.is_some()), "{errors:?}");
        assert!(error.is_none_or(|error| errors[0].contains(error)));
    }
}

#[gpui::test]
fn an_image_only_the_backend_named_words_a_failed_read_alone(cx: &mut TestAppContext) {
    let (shell, mut cx, mut lines) = mount(cx);
    let image = r#"{"t":"clip","op":"OP","ok":true,"clip":"image","paths":[],"token":""}"#;
    let none = r#"{"t":"clip","op":"get","ok":true,"clip":"none","paths":[],"token":""}"#;
    let refused = r#"{"t":"clip","op":"get","ok":false,"error":"no data-control"}"#;
    let ended = r#"{"t":"clip","op":"changed","clip":"none","paths":[],"token":"","error":"the watch ended"}"#;
    // An older image the board still shows, which a read that fails says nothing about.
    receive(&shell, &mut cx, &image.replace("OP", "changed"));
    receive(&shell, &mut cx, ended);
    let named = image.replace("OP", "get");
    let reading = "Still reading the clipboard; try again.";
    let nothing = "There is nothing to paste; y copies and x cuts.";
    let large = ClipboardReadError::TooLarge;
    for (answer, read, notice, error) in [
        (refused, Err(large.clone()), nothing, None),
        (refused, Ok(None), nothing, None),
        (&*named, Ok(None), reading, None),
        (&*named, Err(ClipboardReadError::TimedOut), reading, None),
        (none, Err(large.clone()), nothing, None),
        (
            &*named,
            Err(large),
            "",
            Some("The clipboard image is too large to paste."),
        ),
    ] {
        lines();
        shell.update_in(&mut cx, |shell, window, cx| {
            shell.status_messages(cx, |messages, now| {
                messages.say("", false, "", Hint::None, now)
            });
            assert!(shell.clipboard_action("paste", window, cx));
            let mut armed = shell.user_keys.goto.take_armed(0).expect("the paste armed");
            assert!(!armed.image, "the watch is down, so no image is known yet");
            armed.read = Some(gpui::Task::ready(read));
            shell.user_keys.goto.arm(armed);
        });
        assert!(lines().iter().any(|line| line.contains("clipGet")));
        receive(&shell, &mut cx, answer);
        let sent = lines();
        assert!(sent.is_empty(), "no hash and no image: {sent:?}");
        let (said, errors) = said(&shell, &mut cx);
        assert_eq!(said, notice, "{answer}");
        assert_eq!(errors.len(), usize::from(error.is_some()), "{errors:?}");
        assert!(
            error.is_none_or(|error| errors[0].contains(error)),
            "{errors:?}"
        );
    }
}

#[gpui::test]
fn a_displaced_copy_still_unanswered_lets_the_read_name_the_image(cx: &mut TestAppContext) {
    let (shell, mut cx, mut lines) = mount(cx);
    let ended = r#"{"t":"clip","op":"changed","clip":"none","paths":[],"token":"","error":"the watch ended"}"#;
    let image = r#"{"t":"clip","op":"get","ok":true,"clip":"image","paths":[],"token":""}"#;
    let set = r#"{"t":"clip","op":"set","ok":true,"token":"OWN"}"#;
    let reading = "Still reading the clipboard; try again.";
    let large = "The clipboard image is too large to paste.";
    for (read, notice, error) in [
        (Err(ClipboardReadError::TooLarge), "", Some(large)),
        (Ok(None), reading, None),
        (Err(ClipboardReadError::TimedOut), reading, None),
    ] {
        // How many copies were displaced, and how many of them are answered before the read.
        for (copies, first) in [(1, 0), (1, 1), (2, 0), (2, 1)] {
            let what = format!("{read:?}: {first} of {copies} first");
            lines();
            for copy in 0..copies {
                shell.update_in(&mut cx, |shell, window, cx| {
                    assert!(shell.clipboard_action("copy", window, cx));
                });
                let resolved = format!(r#"{{"t":"paths","paths":["/files/{copy}"]}}"#);
                receive(&shell, &mut cx, &resolved);
            }
            let sent = lines();
            let sets = sent.iter().filter(|line| line.contains("clipSet")).count();
            assert_eq!(sets, copies, "{what}: {sent:?}");
            receive(&shell, &mut cx, NONE);
            receive(&shell, &mut cx, ended);
            shell.update_in(&mut cx, |shell, window, cx| {
                shell.status_messages(cx, |messages, now| {
                    messages.say("", false, "", Hint::None, now)
                });
                assert!(shell.clipboard_action("paste", window, cx));
                let mut armed = shell.user_keys.goto.take_armed(0).expect("the paste armed");
                armed.read = Some(gpui::Task::ready(read.clone()));
                shell.user_keys.goto.arm(armed);
            });
            assert!(lines().iter().any(|line| line.contains("clipGet")));
            let answer = |own: usize| set.replace("OWN", &format!("own-{own}"));
            (0..first).for_each(|own| receive(&shell, &mut cx, &answer(own)));
            let board = |cx: &mut VisualTestContext| {
                shell.read_with(cx, |shell, _| {
                    let board = &shell.clipboard.board;
                    (board.revision(), board.image_available())
                })
            };
            let (before, _) = board(&mut cx);
            receive(&shell, &mut cx, image);
            assert_eq!(board(&mut cx), (before + 1, true), "{what}: accepted");
            let (notices, errors) = said(&shell, &mut cx);
            assert_eq!(notices, notice, "{what}");
            assert_eq!(errors.len(), usize::from(error.is_some()), "{errors:?}");
            assert!(
                error.is_none_or(|error| errors[0].contains(error)),
                "{errors:?}"
            );
            (first..copies).for_each(|own| receive(&shell, &mut cx, &answer(own)));
            assert_eq!(board(&mut cx), (before + 1, true), "{what}: a late set");
            let sent = lines();
            assert!(sent.is_empty(), "no hash and no image: {sent:?}");
        }
    }
}

#[gpui::test]
fn a_filter_begun_during_the_check_keeps_its_line_and_folder(cx: &mut TestAppContext) {
    let (shell, mut cx, _lines) = mount(cx);
    let start = place(&shell, &mut cx);
    let typing = |shell: &Entity<Shell>, cx: &mut VisualTestContext| {
        shell.read_with(cx, |shell, _| {
            shell.panes[0].as_ref().unwrap().filter.owner.typing()
        })
    };
    // The key drops the check; a line that types by any other way still refuses its answer.
    for key in [true, false] {
        let release = held(&shell, &mut cx, Ok(true));
        if key {
            cx.simulate_keystrokes("/");
        } else {
            shell.update(&mut cx, |shell, cx| {
                shell.filter_update(
                    0,
                    |filter, _| {
                        filter.start();
                        None
                    },
                    cx,
                )
            });
        }
        assert!(typing(&shell, &mut cx), "key: {key}");
        shell.read_with(&cx, |shell, _| assert_eq!(shell.user_keys.goto.idle(), key));
        finish(&shell, &mut cx, release);
        assert!(typing(&shell, &mut cx), "key: {key}");
        assert_eq!(place(&shell, &mut cx), start, "key: {key}");
        shell.update(&mut cx, |shell, cx| {
            shell.filter_update(
                0,
                |filter, pane| {
                    filter.close(pane);
                    None
                },
                cx,
            )
        });
    }
}
