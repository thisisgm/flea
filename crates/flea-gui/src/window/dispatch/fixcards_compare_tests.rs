//! EY-502: a Compare whose diff is still out reads as loading once the hold passes, never as an empty result.
use super::{
    compare_tests::pair,
    preview_tests::{answer, draw, opened, sent, token},
};
use crate::{pane::swap::HOLD_MS, window::u07_tests::read};
use std::time::Duration;

// v0.3.12 CompareView.qml:33: Preview's status stays "loading" until the backend answers the diff.
#[gpui::test]
fn fixcards_ey502_a_held_compare_reply_reads_loading_after_the_hold(cx: &mut gpui::TestAppContext) {
    let (shell, mut cx, mut requests) = opened(cx);
    pair(&shell, &mut cx);
    let opened =
        cx.update(|window, cx| shell.update(cx, |shell, cx| shell.open_compare(0, window, cx)));
    assert!(opened, "two selected regular files open Compare");
    draw(&mut cx);
    let asked = sent(&mut requests, "compare");
    assert_eq!(asked.len(), 1, "one diff asked per open");
    cx.advance_clock(Duration::from_millis(HOLD_MS));
    draw(&mut cx);
    assert_eq!(read(&shell, &mut cx, "previewKind", &[]), "compare");
    assert_eq!(
        read(&shell, &mut cx, "previewState", &[]),
        "loading",
        "past HOLD_MS with the diff still out, the card shows its loading state, not an empty refusal"
    );
    let line = format!(
        r#"{{"t":"compare","token":{},"state":"identical","patch":""}}"#,
        token(&asked[0])
    );
    answer(&shell, &mut cx, line);
    assert_eq!(
        read(&shell, &mut cx, "previewState", &[]),
        "The two files are identical.",
        "the answer replaces the loading state"
    );
}

#[gpui::test]
fn quick_look_compare_keeps_the_first_subjects_hidden_state(cx: &mut gpui::TestAppContext) {
    use flea::protocol::RowFacts;

    let (shell, mut cx, mut requests) = opened(cx);
    for (name, rule_hidden, hidden, state) in [
        ("plain.txt", false, false, "diff"),
        (".dotfile", false, true, "diff"),
        ("quiet.txt", true, true, "identical"),
        (".unheld", false, true, "identical"),
    ] {
        let mark = RowFacts {
            name: if name == ".unheld" {
                String::new()
            } else {
                name.into()
            },
            rule_hidden,
            ..RowFacts::default()
        };
        cx.update(|window, cx| {
            shell.update(cx, |shell, cx| {
                shell.open_compare_paths(
                    0,
                    format!("/files/{name}"),
                    "/files/other.txt".into(),
                    &mark,
                    window,
                    cx,
                );
            });
        });
        let asked = sent(&mut requests, "compare");
        assert_eq!(asked.len(), 1);
        answer(
            &shell,
            &mut cx,
            format!(
                r#"{{"t":"compare","token":{},"state":"{state}","patch":"@@ -1 +1 @@\n-old\n+new"}}"#,
                token(&asked[0])
            ),
        );
        cx.update(|window, cx| {
            let shell = shell.read(cx);
            let view = shell.quick_look.as_ref().unwrap().view.read(cx);
            let subject = view.subject().unwrap();
            assert_eq!(subject.name.as_str(), name);
            assert_eq!(subject.hidden, hidden, "{name}");
            let theme = cx
                .try_global::<crate::palette::Theme>()
                .copied()
                .unwrap_or_default();
            let look = view.look(&window.text_style(), theme);
            let expected = if hidden {
                crate::palette::hidden_name_ink(look.muted, look.surface)
            } else {
                look.foreground
            };
            assert_eq!(
                view.observations.borrow().title_ink,
                Some(expected),
                "{name} {state}"
            );
        });
    }
}
