//! One page owns a pane at a time: its way out, its toolbar, its title and the keys all answer for the page that is drawn.
use super::rig::{Place, Rig, SIZES};
use crate::{
    backend::Backend,
    path::chrome::ACTIONS,
    window::{dispatch::test_shell::land, dispatch::test_shell::row, startup::View},
};
use gpui::{point, px, ClipboardItem, Modifiers, MouseButton, TestAppContext};

const COVERS: [Place; 3] = [Place::Trash, Place::Flash, Place::Shares];

fn press(rig: &mut Rig, action: &'static str) {
    rig.edit(|shell, window, cx| shell.chrome_action(action, window, cx));
    rig.draw();
}

/// The rig's second pane has rows but no backend, which Search and a slow Trash read ask.
fn right_backend(rig: &mut Rig) -> impl FnMut() -> Option<String> + use<> {
    let (backend, lines) = Backend::test_lines();
    rig.edit(|shell, _, _| {
        if let Some(host) = shell.panes[1].as_mut() {
            host.backend = Some(backend);
        }
    });
    lines
}

fn folder(rig: &mut Rig, side: usize) -> String {
    rig.edit(|shell, _, _| {
        let host = shell.panes[side].as_ref().unwrap();
        host.pane.place().to_owned()
    })
}

fn control(rig: &mut Rig, action: &str) -> gpui::Bounds<gpui::Pixels> {
    let at = ACTIONS.iter().position(|name| *name == action).unwrap();
    rig.edit(|shell, _, cx| {
        let chrome = shell.chrome.view.as_ref().unwrap().read(cx);
        let bounds = chrome.frame.borrow().controls[at].bounds;
        bounds.unwrap()
    })
}

/// Search on the page's side leaves that page and opens on the first press; the page on the other side stays.
#[gpui::test]
fn search_leaves_only_its_own_sides_page(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, SIZES[2]);
    rig.view(View::Dual);
    let _lines = right_backend(&mut rig);
    for flash in [0, 1] {
        rig.enter(Place::Trash, 1 - flash);
        rig.enter(Place::Flash, flash);
        rig.focus(flash);
        press(&mut rig, "search");
        assert!(
            !rig.shows(Place::Flash, flash),
            "Flash on side {flash} left"
        );
        assert!(
            rig.shows(Place::Search, flash),
            "one press opens Search on side {flash}"
        );
        assert!(
            rig.shows(Place::Trash, 1 - flash),
            "Trash beside it on side {} stays",
            1 - flash
        );
        rig.leave(Place::Search, flash);
        rig.leave(Place::Trash, 1 - flash);
    }
    rig.done();
}

/// Copy Address names the folder, so over a page neither its key, its mark nor its place in the toolbar copies one.
#[gpui::test]
fn copy_address_never_copies_the_folder_under_a_page(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, SIZES[2]);
    let mark = control(&mut rig, "copyAddress");
    let kept = "what the clipboard held";
    for place in COVERS {
        rig.enter(place, 0);
        for way in ["pointer", "keyboard", "button"] {
            rig.cx.update(|_, cx| {
                cx.write_clipboard(
                    gpui::ClipboardKind::Standard,
                    ClipboardItem::new_string(kept.into()),
                )
            });
            match way {
                "pointer" => {
                    rig.cx
                        .simulate_mouse_move(mark.center(), None, Modifiers::none());
                    rig.draw();
                    rig.cx.simulate_click(mark.center(), Modifiers::none());
                }
                "keyboard" => rig.cx.simulate_keystrokes("ctrl-shift-c"),
                _ => press(&mut rig, "copyAddress"),
            }
            rig.draw();
            let held = rig
                .cx
                .update(|_, cx| cx.read_clipboard(gpui::ClipboardKind::Standard));
            assert_eq!(
                held.and_then(|item| item.text()).as_deref(),
                Some(kept),
                "{place:?} by {way}"
            );
        }
        if rig.shows(place, 0) {
            rig.leave(place, 0);
        }
    }
    press(&mut rig, "copyAddress");
    let held = rig
        .cx
        .update(|_, cx| cx.read_clipboard(gpui::ClipboardKind::Standard));
    assert_eq!(
        held.and_then(|item| item.text()).as_deref(),
        Some("/files"),
        "the folder itself still copies"
    );
    rig.done();
}

/// The toolbar's first Back closes the page and shows the folder under it, with or without a history behind it.
#[gpui::test]
fn the_first_back_reveals_the_folder_under_every_page(cx: &mut TestAppContext) {
    for history in [false, true] {
        for place in COVERS {
            let mut rig = Rig::new(cx, SIZES[2]);
            if history {
                rig.edit(|shell, window, cx| {
                    let step = crate::window::navigate::Step::Open("/files/next".into());
                    shell.user_step(0, step, window, cx).unwrap();
                });
                let (shell, cx) = (rig.shell.clone(), &mut rig.cx);
                land(&shell, cx, "/files/next", vec![row("inside", false)], 3);
            }
            let under = if history { "/files/next" } else { "/files" };
            rig.enter(place, 0);
            let back =
                rig.edit(|shell, _, cx| shell.chrome.view.as_ref().unwrap().read(cx).inputs.back);
            assert!(back, "{place:?} history {history}: Back is live");
            let at = control(&mut rig, "back").center();
            rig.cx.simulate_click(at, Modifiers::none());
            rig.draw();
            assert!(!rig.shows(place, 0), "{place:?} history {history} closes");
            assert_eq!(folder(&mut rig, 0), under, "{place:?} history {history}");
            rig.done();
        }
    }
}

/// A new tab leaves a server's share browser behind, as it leaves Trash.
#[gpui::test]
fn a_tab_change_closes_the_share_browser(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, SIZES[2]);
    rig.enter(Place::Shares, 0);
    rig.act("tabNew");
    assert!(!rig.shows(Place::Shares, 0), "a new tab shows its folder");
    rig.enter(Place::Shares, 0);
    rig.act("tabNext");
    assert!(
        !rig.shows(Place::Shares, 0),
        "the next tab shows its folder"
    );
    rig.done();
}

/// The share browser keeps the header band, but the folder's columns under it never sort.
#[gpui::test]
fn the_share_browsers_header_is_passive(cx: &mut TestAppContext) {
    use crate::window::dispatch::test_shell::sent;
    let mut rig = Rig::new(cx, SIZES[2]);
    let presses = |rig: &mut Rig| {
        let [x, y, width, height] = rig.painted("header-0").expect("the header band");
        sent();
        for at in [60., width - 260., width - 160., width - 40.] {
            for button in [MouseButton::Left, MouseButton::Right] {
                let at = point(px(x + at), px(y + height / 2.));
                rig.cx.simulate_mouse_move(at, None, Modifiers::none());
                rig.cx.simulate_mouse_down(at, button, Modifiers::none());
                rig.cx.simulate_mouse_up(at, button, Modifiers::none());
                rig.draw();
            }
        }
        let shell = rig.shell.clone();
        let menu = crate::window::u07_tests::read(&shell, &mut rig.cx, "contextMenuVisible", &[]);
        let asks = sent()
            .into_iter()
            .filter(|line| !line.contains(r#""c":"fsinfo""#))
            .collect::<Vec<_>>();
        (menu, asks)
    };
    rig.enter(Place::Shares, 0);
    let (menu, asks) = presses(&mut rig);
    assert_eq!(menu, "false", "no column menu opens over the shares");
    assert_eq!(asks, [""; 0], "no press reaches the folder");
    assert!(rig.shows(Place::Shares, 0));
    rig.leave(Place::Shares, 0);
    let (menu, asks) = presses(&mut rig);
    assert!(
        menu == "true" || !asks.is_empty(),
        "the same presses reach the folder's own header"
    );
    rig.done();
}

/// Trash waiting on a slow first read already stands on the folder's columns, so nothing moves when its rows land.
#[gpui::test]
fn a_slow_trash_keeps_its_header_where_the_rows_land(cx: &mut TestAppContext) {
    for (view, side) in [(View::List, 0), (View::Dual, 0), (View::Dual, 1)] {
        let mut rig = Rig::new(cx, SIZES[2]);
        rig.view(view);
        let _lines = right_backend(&mut rig);
        rig.edit(|shell, window, cx| {
            shell.focus_pane(side, cx);
            shell.mount_trash(window, cx);
            let trash = shell.trash.as_ref().unwrap().pane.clone();
            trash.update(cx, |pane, _| pane.monitor_start = None);
            assert!(shell.trash_action("openTrash", window, cx));
        });
        let name = |rig: &mut Rig| {
            let header = rig.cx.debug_bounds("trash-header-name");
            header.map(|name| f32::from(name.left()))
        };
        rig.draw();
        let wait = std::time::Duration::from_millis(crate::feedback::delay::SHOW_AFTER_MS);
        rig.cx.advance_clock(wait);
        rig.cx.run_until_parked();
        rig.draw();
        let reading = rig.edit(|shell, _, cx| {
            let pane = shell.trash.as_ref().unwrap().pane.read(cx);
            pane.presentation_loading
        });
        assert!(reading, "{view:?} {side}: still reading");
        let slow = name(&mut rig).expect("the header stands while Trash reads");
        rig.trash_answer("list", r#", "total":1,"start":0,"present":["trash:///a"],"rows":[{"uri":"trash:///a","original":"/files/a.txt","identity":"a","size":6}]"#);
        rig.trash_answer("summary", r#", "bytes":6,"partial":false"#);
        rig.cx.advance_clock(std::time::Duration::from_secs(1));
        rig.cx.run_until_parked();
        rig.draw();
        assert_eq!(Some(slow), name(&mut rig), "{view:?} side {side}");
        if view == View::Dual {
            let left = rig.geometry().panes[side].x;
            assert_eq!(slow - left, 42., "over the names of the Dual pane's rows");
        }
        rig.done();
    }
}

/// One pane's toolbar names Flash, so the pane adds no second title; Dual's toolbar names nothing and keeps it.
#[gpui::test]
fn flash_is_titled_once(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, SIZES[2]);
    for view in [View::List, View::Columns, View::Grid, View::Dual] {
        rig.view(view);
        rig.enter(Place::Flash, 0);
        let strip = rig.cx.debug_bounds("op2-flash-strip").is_some();
        assert_eq!(strip, view == View::Dual, "{view:?}: the pane's own title");
        let crumbs = rig.edit(|shell, _, cx| {
            let chrome = shell.chrome.view.as_ref().unwrap().read(cx);
            let path = chrome.path.read(cx);
            let texts = path.strips[0].crumbs().iter();
            texts.map(|crumb| crumb.text.clone()).collect::<Vec<_>>()
        });
        if view != View::Dual {
            assert_eq!(crumbs, ["Flash image"], "{view:?}: the toolbar's title");
        }
        rig.leave(Place::Flash, 0);
    }
    rig.done();
}
