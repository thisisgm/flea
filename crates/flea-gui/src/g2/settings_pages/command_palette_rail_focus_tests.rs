//! Regression tests for Command Palette sidebar Copy To and Move To focus handoff.
use super::command_palette_tests::shell_with_files;
use crate::{backend::Backend, g2::file_ops::model::Dialog, state::Shell};
use flea::{
    json::{field_str, field_usize},
    keys::Context as KeyContext,
};
use gpui::{Entity, TestAppContext, VisualTestContext};

fn dialog_on_pane(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Option<Dialog> {
    shell.read_with(cx, |shell, cx| {
        shell
            .operation_view(0)
            .and_then(|view| view.read(cx).model.dialog.clone())
    })
}

fn snapshot_id(lines: &[String]) -> u64 {
    // The palette takes its own snapshot first; the command it runs asks last.
    lines
        .iter()
        .rfind(|line| {
            field_str(line, "c").as_deref() == Some("menuaction")
                && field_str(line, "op").as_deref() == Some("snapshot")
        })
        .map(|line| field_usize(line, "id").expect("snapshot id") as u64)
        .unwrap_or_else(|| panic!("expected menuaction snapshot in {lines:?}"))
}

fn closed_snapshot(lines: &[String], id: u64) -> bool {
    lines.iter().any(|line| {
        field_str(line, "c").as_deref() == Some("menuaction")
            && field_str(line, "op").as_deref() == Some("close")
            && field_usize(line, "id") == Some(id as usize)
    })
}

fn focus_sidebar(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    shell.update_in(cx, |shell, window, cx| {
        let rail = shell.dual_focus.rail.clone();
        shell.rail_focus(true, cx);
        shell.keyboard.context = KeyContext::Rail;
        window.focus(&rail, cx);
    });
    cx.run_until_parked();
}

#[gpui::test]
fn command_palette_from_sidebar_copy_and_move_to_other_open_dialog_on_snapshot_reply(
    cx: &mut TestAppContext,
) {
    for (action, query, want_moving) in [
        ("copyToOther", "copy to other", false),
        ("moveToOther", "move to other", true),
    ] {
        let (shell, mut cx, mut sent) = shell_with_files(&["notes.txt"], cx);
        shell.update_in(&mut cx, |shell, window, cx| {
            shell.observe_operations(window, cx);
        });
        focus_sidebar(&shell, &mut cx);
        let _ = sent();

        // Open Command Palette from the focused sidebar and run copyToOther / moveToOther.
        cx.simulate_keystrokes("ctrl-shift-p");
        cx.run_until_parked();
        shell.update_in(&mut cx, |shell, _, cx| {
            let view = shell
                .settings
                .sheet
                .as_ref()
                .expect("palette opens from sidebar")
                .clone();
            view.update(cx, |view, _| {
                assert!(view.sheet.is_palette());
                view.sheet.query_changed(query.into());
                let idx = view
                    .sheet
                    .ranked
                    .iter()
                    .position(|r| r.action == action)
                    .unwrap_or_else(|| panic!("missing {action} for query {query}"));
                view.sheet.cursor = idx;
            });
        });
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();

        let id = snapshot_id(&sent());
        shell.update_in(&mut cx, |shell, window, _| {
            assert!(shell.settings.sheet.is_none(), "palette closes on dispatch");
            assert_eq!(
                shell.keyboard.context,
                KeyContext::Listing,
                "{action} from sidebar must move keyboard context to Listing"
            );
            assert!(
                shell.focus.is_focused(window),
                "{action} from sidebar must move window focus to Listing"
            );
        });

        // Deliver the backend snapshot reply and confirm Copy To / Move To opens.
        let reply = format!(r#"{{"t":"menuaction","id":{id},"op":"snapshot","ok":true}}"#);
        shell.update_in(&mut cx, |shell, window, cx| {
            shell.receive(0, Backend::test_reply_line(&reply), window, cx);
        });
        cx.run_until_parked();
        assert!(
            matches!(
                dialog_on_pane(&shell, &mut cx),
                Some(Dialog::CopyTo { menu, moving, .. }) if menu == id && moving == want_moving
            ),
            "{action} from sidebar must open Dialog::CopyTo(moving={want_moving}) after snapshot reply, got {:?}",
            dialog_on_pane(&shell, &mut cx)
        );
    }

    // Focus guard in fileops_copy_other_reply remains intact if focus returns to sidebar before reply arrives.
    let (shell, mut cx, mut sent) = shell_with_files(&["notes.txt"], cx);
    shell.update_in(&mut cx, |shell, window, cx| {
        shell.observe_operations(window, cx);
    });
    focus_sidebar(&shell, &mut cx);
    let _ = sent();
    cx.simulate_keystrokes("ctrl-shift-p");
    cx.run_until_parked();
    shell.update_in(&mut cx, |shell, _, cx| {
        let view = shell.settings.sheet.as_ref().unwrap().clone();
        view.update(cx, |view, _| {
            view.sheet.query_changed("copy to other".into());
            let idx = view
                .sheet
                .ranked
                .iter()
                .position(|r| r.action == "copyToOther")
                .expect("copyToOther ranked");
            view.sheet.cursor = idx;
        });
    });
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    let id = snapshot_id(&sent());

    // Move focus back to the sidebar before delivering the snapshot reply.
    focus_sidebar(&shell, &mut cx);
    let _ = sent();
    let reply = format!(r#"{{"t":"menuaction","id":{id},"op":"snapshot","ok":true}}"#);
    shell.update_in(&mut cx, |shell, window, cx| {
        shell.receive(0, Backend::test_reply_line(&reply), window, cx);
    });
    cx.run_until_parked();
    assert!(
        dialog_on_pane(&shell, &mut cx).is_none(),
        "late snapshot reply after focus returned to sidebar must still be dropped"
    );
    assert!(
        closed_snapshot(&sent(), id),
        "dropped snapshot reply must still close the backend snapshot"
    );
}

#[gpui::test]
fn command_palette_integrates_with_fuzzy_jump_and_escape_ownership(cx: &mut TestAppContext) {
    let (shell, mut cx, _) = shell_with_files(&["alpha.txt", "alpine.txt", "beta.txt"], cx);

    // Without a standing jump, Jump to is enabled and next/prev jump match stay hidden.
    cx.simulate_keystrokes("ctrl-shift-p");
    cx.run_until_parked();
    shell.read_with(&cx, |shell, cx| {
        let sheet = &shell.settings.sheet.as_ref().unwrap().read(cx).sheet;
        assert!(
            sheet
                .ranked
                .iter()
                .any(|r| r.action == "jumpTo" && !r.disabled),
            "Jump to must be enabled in Command Palette"
        );
        assert!(
            !sheet
                .ranked
                .iter()
                .any(|r| matches!(r.action.as_str(), "nextJumpMatch" | "prevJumpMatch")),
            "next/prev jump match must stay hidden until a jump stands"
        );
    });

    // Activating Jump to from the Command Palette closes the palette and opens jump typing.
    shell.update(&mut cx, |shell, cx| {
        let view = shell.settings.sheet.as_ref().unwrap();
        view.update(cx, |view, cx| {
            let pos = view
                .sheet
                .ranked
                .iter()
                .position(|r| r.action == "jumpTo")
                .expect("jumpTo row");
            view.sheet.cursor = pos;
            view.sheet.moved = true;
            cx.notify();
        });
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    shell.read_with(&cx, |shell, _| {
        assert!(
            shell.settings.sheet.is_none(),
            "palette closed after jumpTo"
        );
        let host = shell.panes[0].as_ref().unwrap();
        assert!(host.jump.owner.typing(), "jump bar opened in typing mode");
    });

    // Type query, deliver fuzzyjumped reply, and commit into a standing jump.
    cx.simulate_keystrokes("a l");
    cx.run_until_parked();
    let (listing, total, query) = shell.read_with(&cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        (
            host.pane.held.listing,
            host.pane.held.total,
            host.jump.owner.query().to_owned(),
        )
    });
    assert_eq!(query, "al");
    let reply = format!(
        r#"{{"t":"fuzzyjumped","id":2,"query":"al","n":{total},"rows":[0,1],"best":0,"listing":{listing},"ms":0.1}}"#
    );
    shell.update_in(&mut cx, |shell, window, cx| {
        shell.receive(0, Backend::test_reply_line(&reply), window, cx);
    });
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    shell.read_with(&cx, |shell, _| {
        let host = shell.panes[0].as_ref().unwrap();
        assert!(host.jump.owner.standing(), "Enter commits jump to standing");
        assert_eq!(host.pane.cursor, 0);
    });

    // Opening Command Palette while jump stands exposes next/prev jump match; Escape closes palette only.
    cx.simulate_keystrokes("ctrl-shift-p");
    cx.run_until_parked();
    shell.read_with(&cx, |shell, cx| {
        let sheet = &shell.settings.sheet.as_ref().unwrap().read(cx).sheet;
        assert!(
            sheet
                .ranked
                .iter()
                .any(|r| r.action == "nextJumpMatch" && !r.disabled),
            "nextJumpMatch must be enabled while jump stands"
        );
        assert!(
            sheet
                .ranked
                .iter()
                .any(|r| r.action == "prevJumpMatch" && !r.disabled),
            "prevJumpMatch must be enabled while jump stands"
        );
    });
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    shell.read_with(&cx, |shell, _| {
        assert!(shell.settings.sheet.is_none(), "Escape closes palette");
        let host = shell.panes[0].as_ref().unwrap();
        assert!(
            host.jump.owner.standing(),
            "closing palette with Escape keeps standing jump intact"
        );
    });

    // Activating nextJumpMatch from the Command Palette advances the jump cursor.
    cx.simulate_keystrokes("ctrl-shift-p");
    cx.run_until_parked();
    shell.update(&mut cx, |shell, cx| {
        let view = shell.settings.sheet.as_ref().unwrap();
        view.update(cx, |view, cx| {
            let pos = view
                .sheet
                .ranked
                .iter()
                .position(|r| r.action == "nextJumpMatch")
                .expect("nextJumpMatch row");
            view.sheet.cursor = pos;
            view.sheet.moved = true;
            cx.notify();
        });
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    shell.read_with(&cx, |shell, _| {
        assert!(shell.settings.sheet.is_none());
        let host = shell.panes[0].as_ref().unwrap();
        assert_eq!(host.pane.cursor, 1, "nextJumpMatch stepped to second match");
    });
}
