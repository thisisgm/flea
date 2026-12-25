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
    lines
        .iter()
        .find(|line| {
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
        let (shell, cx, mut sent) = shell_with_files(&["notes.txt"], cx);
        shell.update_in(cx, |shell, window, cx| {
            shell.observe_operations(window, cx);
        });
        focus_sidebar(&shell, cx);
        let _ = sent();

        // Open Command Palette from the focused sidebar and run copyToOther / moveToOther.
        cx.simulate_keystrokes("ctrl-shift-p");
        cx.run_until_parked();
        shell.update_in(cx, |shell, _, cx| {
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
        shell.update_in(cx, |shell, window, _| {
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
        shell.update_in(cx, |shell, window, cx| {
            shell.receive(0, Backend::test_reply_line(&reply), window, cx);
        });
        cx.run_until_parked();
        assert!(
            matches!(
                dialog_on_pane(&shell, cx),
                Some(Dialog::CopyTo { menu, moving, .. }) if menu == id && moving == want_moving
            ),
            "{action} from sidebar must open Dialog::CopyTo(moving={want_moving}) after snapshot reply, got {:?}",
            dialog_on_pane(&shell, cx)
        );
    }

    // Focus guard in fileops_copy_other_reply remains intact if focus returns to sidebar before reply arrives.
    let (shell, cx, mut sent) = shell_with_files(&["notes.txt"], cx);
    shell.update_in(cx, |shell, window, cx| {
        shell.observe_operations(window, cx);
    });
    focus_sidebar(&shell, cx);
    let _ = sent();
    cx.simulate_keystrokes("ctrl-shift-p");
    cx.run_until_parked();
    shell.update_in(cx, |shell, _, cx| {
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
    focus_sidebar(&shell, cx);
    let _ = sent();
    let reply = format!(r#"{{"t":"menuaction","id":{id},"op":"snapshot","ok":true}}"#);
    shell.update_in(cx, |shell, window, cx| {
        shell.receive(0, Backend::test_reply_line(&reply), window, cx);
    });
    cx.run_until_parked();
    assert!(
        dialog_on_pane(&shell, cx).is_none(),
        "late snapshot reply after focus returned to sidebar must still be dropped"
    );
    assert!(
        closed_snapshot(&sent(), id),
        "dropped snapshot reply must still close the backend snapshot"
    );
}
