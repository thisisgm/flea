//! A menu opened beside Flash or Trash has the keys: nothing pressed in it flashes, cancels, moves or leaves the page.
use super::rig::{Place, Rig, SIZES};
use crate::{
    backend::Backend,
    g2::archive_flash::flash::Seat,
    window::{
        dispatch::test_shell::{land, row, sent},
        startup::View,
    },
};
use flea::ui_logic_device_rail::{Group, Kind, RailEntry};
use gpui::{point, px, Modifiers, MouseButton, Pixels, Point, TestAppContext};

const IMAGE: &str = r#"{"t":"flashimage","path":"/files/disk.img","kind":"img","bytes":100,"unpacked":100,"known":true,"member":""}"#;
const DRIVE: &str = r#"{"t":"flashtargets","drives":[{"dev":"sdz","seq":3,"serial":"S1","label":"STICK","model":"Fixture","bytes":4096,"volumes":[],"refused":""}]}"#;
const STARTED: &str = r#"{"t":"flashstarted","id":31,"total":100,"known":true}"#;

fn answer(rig: &mut Rig, side: usize, line: &str) {
    rig.edit(|shell, window, cx| shell.receive(side, Backend::test_reply_line(line), window, cx));
    rig.paint();
}

fn press(rig: &mut Rig, key: &str) {
    rig.cx.simulate_keystrokes(key);
    rig.paint();
    rig.cx.run_until_parked();
}

fn seat(rig: &mut Rig) -> Seat {
    rig.edit(|shell, _, _| shell.operations.archive.flash.park())
}

/// Flash over this side with its image and drive chosen, its keys on the Flash button, and the write begun when `running`.
fn flash(rig: &mut Rig, side: usize, running: bool) {
    rig.edit(|shell, window, cx| {
        shell.focus_pane(side, cx);
        assert!(shell.show_flash(side, window, cx, |flash| {
            flash.open_with_image("/files/disk.img")
        }));
        shell.flash_take_keys(window, cx);
    });
    answer(rig, side, IMAGE);
    answer(rig, side, DRIVE);
    rig.edit(|shell, _, _| {
        let _ = shell.operations.archive.flash.choose_drive(0);
    });
    for _ in 0..4 {
        if seat(rig) != Seat::Flash {
            press(rig, "down");
        }
    }
    assert_eq!(seat(rig), Seat::Flash, "Enter would press Flash");
    if running {
        press(rig, "enter");
        answer(rig, side, STARTED);
    }
    let (shown, write) = rig.edit(|shell, window, cx| {
        let keys = shell.flash_has_keys(window, cx);
        (keys, shell.operations.archive.flash.running())
    });
    assert_eq!((shown, write), (true, running), "Flash holds the keys");
}

/// The lines that start or stop a write.
fn writes(lines: Vec<String>) -> Vec<String> {
    let write = |line: &String| {
        [r#""c":"flash""#, r#""c":"flashcancel""#]
            .iter()
            .any(|name| line.contains(name))
    };
    lines.into_iter().filter(write).collect()
}

fn right_click(rig: &mut Rig, at: Point<Pixels>) {
    rig.cx
        .simulate_mouse_down(at, MouseButton::Right, Modifiers::none());
    rig.cx.run_until_parked();
    rig.paint();
}

/// Publishes one saved share and opens its menu by a right click, which leaves the keys where they were.
fn share_menu(rig: &mut Rig) {
    let share = RailEntry {
        uri: "sftp://user@host/folder".into(),
        label: "NAS".into(),
        group: Group::Network,
        kind: Kind::Share,
        glyph: "server".into(),
        ..RailEntry::default()
    };
    rig.edit(|shell, _, cx| shell.network_publish(Some(vec![share]), cx));
    rig.paint();
    let at = rig.edit(|shell, _, cx| {
        let producer = shell.rail.as_ref().unwrap().places.read(cx);
        let laid = producer.laid.borrow();
        let row = laid.rows.iter().find(|row| row.label == "NAS");
        let row = row.expect("the NETWORK row is drawn");
        let middle = row.rect.y + row.rect.height / 2.;
        point(px(row.label_rect.x + 4.), px(middle))
    });
    right_click(rig, at);
    assert_eq!(menu(rig), Some(0), "the NETWORK row's menu opens");
}

/// The row the open NETWORK menu rests on.
fn menu(rig: &mut Rig) -> Option<usize> {
    rig.edit(|shell, _, _| {
        let network = shell.rail.as_ref().unwrap().network.as_ref().unwrap();
        let menu = network.menu.borrow();
        let card = menu.card.as_ref().filter(|_| menu.opened())?;
        card.cursor
    })
}

/// The menu did what this key does in every menu: Down moves, Enter and Space choose Rename, Escape closes.
fn acted(rig: &mut Rig, key: &str, at: &str) {
    let open = menu(rig);
    let renaming = rig.edit(|shell, _, cx| {
        let producer = shell.rail.as_ref().unwrap().places.read(cx);
        producer.rename_index().is_some()
    });
    let done = match key {
        "down" => (Some(1), false),
        "escape" => (None, false),
        _ => (None, true),
    };
    assert_eq!((open, renaming), done, "{at}: the menu acts on {key}");
}

fn a_network_menu_beside_flash(running: bool, cx: &mut TestAppContext) {
    for key in ["enter", "space", "down", "escape"] {
        let at = format!("running {running}, {key}");
        let mut rig = Rig::new(cx, SIZES[2]);
        flash(&mut rig, 0, running);
        let before = seat(&mut rig);
        share_menu(&mut rig);
        sent();
        press(&mut rig, key);
        assert_eq!(writes(sent()), [""; 0], "{at}: reached Flash");
        assert!(rig.shows(Place::Flash, 0), "{at}: Flash stays");
        assert_eq!(seat(&mut rig), before, "{at}: moved inside Flash");
        let write = rig.edit(|shell, _, _| shell.operations.archive.flash.running());
        assert_eq!(write, running, "{at}: the write is left alone");
        acted(&mut rig, key, &at);
        rig.done();
    }
}

#[gpui::test]
fn a_network_menu_takes_the_keys_from_a_flash_ready_to_write(cx: &mut TestAppContext) {
    a_network_menu_beside_flash(false, cx);
}

#[gpui::test]
fn a_network_menu_takes_the_keys_from_a_flash_that_is_writing(cx: &mut TestAppContext) {
    a_network_menu_beside_flash(true, cx);
}

#[gpui::test]
fn a_network_menu_takes_the_keys_from_trash(cx: &mut TestAppContext) {
    for key in ["down", "escape", "enter", "space"] {
        let mut rig = Rig::new(cx, SIZES[2]);
        rig.enter(Place::Trash, 0);
        let view = |rig: &mut Rig| {
            rig.edit(|shell, _, cx| {
                let view = shell.trash.as_ref().unwrap().pane.read(cx).view();
                (view.opened, view.cursor)
            })
        };
        let before = view(&mut rig);
        share_menu(&mut rig);
        press(&mut rig, key);
        assert_eq!(view(&mut rig), before, "{key}: reached Trash");
        acted(&mut rig, key, key);
        rig.done();
    }
}

/// A right click on a zip waits a moment before its menu draws, and the keys already belong to the menu.
#[gpui::test]
fn a_menu_still_being_prepared_takes_the_keys_from_flash(cx: &mut TestAppContext) {
    for key in ["enter", "space"] {
        let mut rig = Rig::new(cx, SIZES[2]);
        let (shell, app) = (rig.shell.clone(), &mut *rig.cx);
        land(&shell, app, "/files", vec![row("pack.zip", false)], 3);
        rig.view(View::Dual);
        let (backend, mut lines) = Backend::test_lines();
        rig.edit(|shell, _, _| shell.panes[1].as_mut().unwrap().backend = Some(backend));
        flash(&mut rig, 1, false);
        let rows = rig.geometry().rows(0, true, 0.);
        right_click(&mut rig, point(px(rows.x + 60.), px(rows.y + 10.)));
        let pending = |rig: &mut Rig| {
            rig.edit(|shell, window, cx| {
                let held = shell.menu.presentation.at.is_some() && !shell.menu_opened();
                (held, shell.flash_has_keys(window, cx))
            })
        };
        assert_eq!(
            pending(&mut rig),
            (true, true),
            "{key}: beside a keyed Flash"
        );
        std::iter::from_fn(&mut lines).for_each(drop);
        press(&mut rig, key);
        let sent = std::iter::from_fn(&mut lines).collect();
        assert_eq!(writes(sent), [""; 0], "{key}: reached Flash");
        assert_eq!(
            pending(&mut rig),
            (true, true),
            "{key}: the menu still waits"
        );
        rig.done();
    }
}
