//! A disk image being written in one pane refuses a second one in the other, and the refusal moves no key and no pane.
use super::*;
use crate::{
    backend::Backend,
    window::{pane::PaneHost, startup::View},
};

const IMAGE: &str = r#"{"t":"flashimage","path":"/files/disk.img","kind":"img","bytes":100,"unpacked":100,"known":true,"member":""}"#;
const DRIVE: &str = r#"{"t":"flashtargets","drives":[{"dev":"sdz","seq":3,"serial":"S1","label":"STICK","model":"Fixture","bytes":4096,"volumes":[],"refused":""}]}"#;
const STARTED: &str = r#"{"t":"flashstarted","id":31,"total":100,"known":true}"#;

fn sent() -> Vec<String> {
    LINES.with(|lines| {
        let mut out = Vec::new();
        for lines in lines.borrow_mut().iter_mut() {
            out.extend(std::iter::from_fn(lines));
        }
        out
    })
}

/// Both panes with a backend, and a write that was sent on `side` and answered when `running`.
fn writing(shell: &Entity<Shell>, side: usize, running: bool, cx: &mut VisualTestContext) {
    shell.update_in(cx, |shell, window, cx| {
        let (backend, lines) = Backend::test_lines();
        LINES.with(|kept| kept.borrow_mut().push(Box::new(lines)));
        let mut right = PaneHost::new("/right".into(), None, 620., &shell.locale);
        right.backend = Some(backend);
        shell.panes[1] = Some(right);
        shell.lifecycle.attach(1);
        shell.dual_focus.retire.cancel();
        shell.view = View::Dual;
        shell.focus_pane(side, cx);
        let _ = shell.show_flash(side, window, cx, |flash| {
            flash.open_with_image("/files/disk.img")
        });
        for line in [IMAGE, DRIVE] {
            shell.receive(side, Backend::test_reply_line(line), window, cx);
        }
        let flash = &mut shell.operations.archive.flash;
        let mut effects = flash.choose_drive(0);
        effects.extend(flash.press_flash());
        assert!(flash.pending(), "the write was asked for");
        shell.archive_effects(side, effects, window, cx);
        if running {
            shell.receive(side, Backend::test_reply_line(STARTED), window, cx);
        }
        let flash = &shell.operations.archive.flash;
        assert_eq!((flash.running(), flash.pending()), (running, !running));
    });
}

/// The stick's menu by a right click, which leaves the focus in the pane that has it.
fn right_click_stick(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<String> {
    let at = producer(shell, cx).read_with(cx, |producer, _| {
        let laid = producer.laid.borrow();
        let stick = laid.rows.iter().find(|row| row.label == "128GB").unwrap();
        let middle = stick.rect.y + stick.rect.height / 2.;
        gpui::point(gpui::px(stick.label_rect.x + 4.), gpui::px(middle))
    });
    cx.simulate_mouse_down(at, gpui::MouseButton::Right, gpui::Modifiers::none());
    native_frames(cx);
    menu_rows(shell, cx)
}

/// "Flash image" from the sidebar's own menu, refused because the other pane is writing.
fn refused(view: View, writer: usize, running: bool, cx: &mut TestAppContext) {
    let at = format!("{view:?}, written on side {writer}, running {running}");
    cx.update(|cx| cx.set_reduce_motion(true));
    let (shell, _service, mut cx) = root_at(cx);
    writing(&shell, writer, running, &mut cx);
    let side = 1 - writer;
    shell.update_in(&mut cx, |shell, window, cx| {
        if view != View::Dual {
            shell.view = view;
        }
        shell.focus_pane(side, cx);
        shell.rail_focus(false, cx);
        window.focus(&shell.focus, cx);
        shell.keyboard.context = flea::keys::Context::Listing;
        cx.notify();
    });
    frame(&mut cx);
    let rows = right_click_stick(&shell, &mut cx);
    let row = rows.iter().position(|id| id == "flashImage").unwrap();
    sent();
    choose(&shell, &format!("{}enter", "down ".repeat(row)), &mut cx);
    let asked = |cx: &mut VisualTestContext, when: &str| {
        shell.read_with(cx, |shell, cx| {
            assert_eq!(shell.focus_side, side, "{at}: focus stays {when}");
            let chrome = shell.chrome.view.as_ref().unwrap().read(cx);
            assert!(!chrome.inputs.covered, "{at}: a folder's buttons {when}");
            let path = &chrome.path.read(cx).inputs;
            assert_eq!(path.side, side, "{at}: the toolbar's pane {when}");
            assert_eq!(path.cover, "", "{at}: the toolbar names the folder {when}");
            let flash = &shell.operations.archive.flash;
            assert!(flash.shown(), "{at}: the write keeps its page {when}");
        });
        let lines = sent();
        let writes = lines.iter().filter(|line| line.contains(r#""c":"flash"#));
        assert_eq!(writes.count(), 0, "{at}: {when} sent {lines:?}");
    };
    asked(&mut cx, "after the refusal");
    for key in ["enter", "space"] {
        cx.simulate_keystrokes(key);
        frame(&mut cx);
        asked(&mut cx, key);
    }
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}

#[gpui::test]
fn a_refused_flash_leaves_the_keys_in_its_own_dual_pane(cx: &mut TestAppContext) {
    for writer in [0, 1] {
        for running in [false, true] {
            refused(View::Dual, writer, running, cx);
        }
    }
}

/// One pane shows, and the right pane's write goes on out of sight.
#[gpui::test]
fn a_refused_flash_never_focuses_a_hidden_pane(cx: &mut TestAppContext) {
    for running in [false, true] {
        refused(View::List, 1, running, cx);
    }
}

/// The sidebar's menu opened beside a flash that is ready to write: its keys walk the menu and never press Flash.
#[gpui::test]
fn an_open_menu_takes_the_keys_from_the_flash_beside_it(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let (shell, _service, mut cx) = root_at(cx);
    shell.update_in(&mut cx, |shell, window, cx| {
        let _ = shell.show_flash(0, window, cx, |flash| {
            flash.open_with_image("/files/disk.img")
        });
        for line in [IMAGE, DRIVE] {
            shell.receive(0, Backend::test_reply_line(line), window, cx);
        }
        let _ = shell.operations.archive.flash.choose_drive(0);
        shell.flash_take_keys(window, cx);
    });
    frame(&mut cx);
    let park = |cx: &VisualTestContext| {
        shell.read_with(cx, |shell, _| shell.operations.archive.flash.park())
    };
    let seat = park(&cx);
    assert!(
        !right_click_stick(&shell, &mut cx).is_empty(),
        "the menu opens"
    );
    sent();
    for key in ["down", "up", "escape"] {
        cx.simulate_keystrokes(key);
        frame(&mut cx);
        assert_eq!(park(&cx), seat, "{key} stays in the menu");
    }
    assert!(
        menu_rows(&shell, &mut cx).is_empty(),
        "Escape closed the menu"
    );
    shell.read_with(&cx, |shell, _| {
        assert!(shell.operations.archive.flash.shown(), "and not the flash");
    });
    let lines = sent();
    assert!(!lines.iter().any(|line| line.contains(r#""c":"flash"#)));
    shell.update(&mut cx, |shell, _| shell.stop_for_app_quit());
}
