//! A plugin rail row hands the keyboard to the list exactly when a built-in place row does.
use super::rail_place_fixture::*;
use crate::{
    g2::device_rail::process::{Event as Proc, Handle, Job, Outcome, Runner},
    g2::rail_places::producer::Choice,
    state::{constructor_fixture::Services, tests::shell_with, Shell},
    window::{dispatch::test_shell::land, navigate::Step, startup::View},
};
use flea::{
    jsondoc,
    keys::Context,
    ui_logic_rail_places::{
        order::{Heading, RailSection},
        rail::{Kind, RailEntry},
    },
};
use gpui::{
    point, px, Entity, Modifiers, MouseButton, Pixels, Point, TestAppContext, VisualTestContext,
};
use std::{cell::RefCell, rc::Rc};

pub(super) const PHOTOS: &str = "/tmp/flea-example-syncthing/Photos";
const FILES: &str = "plugin://example.virtual-place/";
pub(super) const REMOTE: &str = "/fixture/remote-mount";

/// Holds every child open until the test answers it, so no mount helper starts.
#[derive(Default)]
pub(super) struct Mounts(RefCell<Vec<(Job, async_channel::Sender<Proc>)>>);

impl Runner for Mounts {
    fn start(&self, job: Job) -> Handle {
        let (handle, send) = Handle::detached();
        self.0.borrow_mut().push((job, send));
        handle
    }
}

impl Mounts {
    pub(super) fn answer(&self, word: &str, stdout: &str, cx: &mut VisualTestContext) {
        self.exit(word, 0, stdout, cx);
    }

    pub(super) fn exit(&self, word: &str, code: i32, stdout: &str, cx: &mut VisualTestContext) {
        let jobs = self.0.borrow();
        let wanted = |job: &Job| {
            job.argv.iter().any(|arg| arg == word) && !job.argv.iter().any(|arg| arg == "-li")
        };
        let (_, send) = jobs
            .iter()
            .rfind(|(job, _)| wanted(job))
            .unwrap_or_else(|| panic!("no {word} child started"));
        let done = Outcome {
            code,
            stdout: stdout.into(),
            stderr: String::new(),
        };
        send.try_send(Proc::Exited(done)).unwrap();
        drop(jobs);
        cx.run_until_parked();
    }

    /// Every child's whole command line but the rail's own listing, oldest first.
    pub(super) fn started(&self) -> Vec<Vec<String>> {
        let jobs = self.0.borrow();
        jobs.iter()
            .map(|(job, _)| job.command_line().map(|arg| arg.to_string_lossy().into()))
            .map(Iterator::collect::<Vec<String>>)
            .filter(|line| !line.iter().any(|arg| arg == "-li"))
            .collect()
    }

    /// Whether any mount child was started, which the rail's own listing is not.
    pub(super) fn mounting(&self) -> bool {
        let jobs = self.0.borrow();
        let has = |job: &Job, word: &str| job.argv.iter().any(|arg| arg == word);
        jobs.iter()
            .any(|(job, _)| has(job, "mount") && !has(job, "-li"))
    }
}

pub(super) fn index(shell: &Entity<Shell>, label: &str, cx: &mut VisualTestContext) -> usize {
    shell.read_with(cx, |s, cx| {
        let entries = s.rail.as_ref().unwrap().places.read(cx).entries();
        entries.iter().position(|row| row.label == label).unwrap()
    })
}

/// Puts the keyboard on the rail with its cursor on `label`.
pub(super) fn focus_row(shell: &Entity<Shell>, label: &str, cx: &mut VisualTestContext) {
    let at = index(shell, label, cx);
    cx.update(|window, cx| {
        shell.update(cx, |s, cx| {
            s.rail_focus(true, cx);
            window.focus(&s.dual_focus.rail, cx);
            s.keyboard.context = Context::Rail;
            let places = s.rail.as_ref().unwrap().places.clone();
            places.update(cx, |places, cx| places.set_cursor(at, cx));
        })
    });
    frame(cx);
    assert!(on_rail(shell, cx), "the rail holds the keyboard first");
}

/// Puts the keyboard on the rail with its cursor on `label`, then presses `key` there.
pub(super) fn press_key(shell: &Entity<Shell>, label: &str, key: &str, cx: &mut VisualTestContext) {
    focus_row(shell, label, cx);
    cx.simulate_keystrokes(key);
    frame(cx);
}

pub(super) fn centre(
    shell: &Entity<Shell>,
    label: &str,
    cx: &mut VisualTestContext,
) -> Point<Pixels> {
    let at = index(shell, label, cx);
    shell.read_with(cx, |s, cx| {
        let places = s.rail.as_ref().unwrap().places.read(cx);
        let laid = places.laid.borrow();
        let rect = &laid.row(at).expect("the row is laid out").rect;
        point(px(rect.x + rect.width / 2.), px(rect.y + rect.height / 2.))
    })
}

pub(super) fn click(shell: &Entity<Shell>, label: &str, cx: &mut VisualTestContext) {
    let centre = centre(shell, label, cx);
    cx.simulate_mouse_move(centre, None, Modifiers::none());
    cx.simulate_mouse_down(centre, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(centre, MouseButton::Left, Modifiers::none());
    frame(cx);
}

/// The rail's focus handle, its model and the key context, which always move together.
pub(super) fn on_rail(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> bool {
    cx.update(|window, cx| {
        let s = shell.read(cx);
        let rail = s.dual_focus.rail.contains_focused(window, cx);
        let places = s.rail.as_ref().unwrap().places.read(cx);
        assert_eq!(places.model.borrow().focused, rail, "the rail's own mark");
        assert_eq!(s.keyboard.context == Context::Rail, rail, "the key context");
        assert_eq!(s.focus.is_focused(window), !rail, "the list's focus");
        rail
    })
}

pub(super) fn place(shell: &Entity<Shell>, side: usize, cx: &mut VisualTestContext) -> String {
    shell.read_with(cx, |s, _| {
        s.panes[side].as_ref().unwrap().pane.place().into()
    })
}

/// Points the example place plugin's one row at `opens`.
pub(super) fn opens(fixture: &mut Fixture, opens: &str, cx: &mut VisualTestContext) {
    let blocks = &mut fixture.plugin.manifest.blocks;
    let block = blocks.iter_mut().find(|(key, _)| key == "place").unwrap();
    let place = format!(r#"{{"label":"Example Files","path":"{opens}"}}"#);
    block.1 = jsondoc::parse(&place).unwrap();
    fixture.publish();
    fixture.pump(cx);
    frame(cx);
}

/// A stopped pane whose restarts all failed refuses every place, local or plugin, without starting a backend.
fn refuse_opens(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        cx.set_global(Services {
            backend: |_, _| Err(std::io::Error::other("fixture backend cannot restart")),
            monitor: None,
        });
        shell.update(cx, |s, cx| {
            s.panes[0].as_mut().unwrap().stopped = true;
            for _ in 0..3 {
                let step = Step::OpenPlace("/fixture".into());
                assert!(!matches!(s.step(0, step, window, cx), Ok(true)));
            }
            assert!(s.panes[0].as_ref().unwrap().stopped);
        })
    });
}

#[gpui::test]
fn plugin_rail_local_row_keyboard_open_moves_the_keyboard_to_the_list(cx: &mut TestAppContext) {
    for key in ["enter", "l"] {
        let (mut fixture, shell, mut cx) = Fixture::open("syncthing", cx);
        fixture.pump(&mut cx);
        frame(&mut cx);
        press_key(&shell, "Photos", key, &mut cx);
        assert_eq!(place(&shell, 0, &mut cx), PHOTOS, "{key} opens the row");
        assert!(
            !on_rail(&shell, &mut cx),
            "{key} hands the keyboard to the list"
        );
    }
}

#[gpui::test]
fn plugin_rail_place_row_keyboard_open_moves_the_keyboard_to_the_list(cx: &mut TestAppContext) {
    for key in ["enter", "l"] {
        let (mut fixture, shell, mut cx) = Fixture::open("virtual-place", cx);
        fixture.pump(&mut cx);
        frame(&mut cx);
        press_key(&shell, "Example Files", key, &mut cx);
        fixture.pump(&mut cx);
        frame(&mut cx);
        assert_eq!(place(&shell, 0, &mut cx), FILES, "{key} opens the place");
        assert!(
            !on_rail(&shell, &mut cx),
            "{key} hands the keyboard to the list"
        );
    }
}

#[gpui::test]
fn plugin_rail_keyboard_open_follows_the_focused_dual_pane(cx: &mut TestAppContext) {
    let (mut fixture, shell, mut cx) = Fixture::open("syncthing", cx);
    let (right, _requests) = crate::backend::Backend::test_lines();
    shell.update(&mut cx, |s, cx| {
        s.panes[1] = shell_with(right, cx).panes[0].take();
        s.view = View::Dual;
        s.focus_side = 1;
    });
    fixture.pump(&mut cx);
    frame(&mut cx);
    let left = place(&shell, 0, &mut cx);
    press_key(&shell, "Photos", "enter", &mut cx);
    assert_eq!(place(&shell, 1, &mut cx), PHOTOS);
    assert_eq!(place(&shell, 0, &mut cx), left, "the other pane stays");
    assert!(!on_rail(&shell, &mut cx));

    // An open that belongs to the other pane never takes the keyboard from this pane's rail.
    let notes = index(&shell, "Notes", &mut cx);
    cx.update(|window, cx| {
        shell.update(cx, |s, cx| {
            s.rail_focus(true, cx);
            window.focus(&s.dual_focus.rail, cx);
            s.keyboard.context = Context::Rail;
            let row = s.rail.as_ref().unwrap().places.read(cx).entries()[notes].clone();
            s.plugin_rail_activate(0, &row, Choice::default(), window, cx);
        })
    });
    frame(&mut cx);
    assert!(place(&shell, 0, &mut cx).ends_with("/Notes"));
    assert!(on_rail(&shell, &mut cx));
}

#[gpui::test]
fn plugin_rail_refused_keyboard_open_keeps_the_keyboard_on_the_rail(cx: &mut TestAppContext) {
    for (kind, label) in [("syncthing", "Photos"), ("virtual-place", "Example Files")] {
        let (mut fixture, shell, mut cx) = Fixture::open(kind, cx);
        fixture.pump(&mut cx);
        frame(&mut cx);
        let before = place(&shell, 0, &mut cx);
        refuse_opens(&shell, &mut cx);
        press_key(&shell, label, "enter", &mut cx);
        assert_eq!(place(&shell, 0, &mut cx), before, "{label} opened nothing");
        assert!(on_rail(&shell, &mut cx), "{label} keeps the rail");
    }
}

#[gpui::test]
fn plugin_rail_row_that_no_longer_exists_opens_nothing_and_keeps_the_rail(cx: &mut TestAppContext) {
    let (mut fixture, shell, mut cx) = Fixture::open("syncthing", cx);
    fixture.pump(&mut cx);
    frame(&mut cx);
    let before = place(&shell, 0, &mut cx);
    let row = RailEntry {
        kind: Kind::PluginRow,
        path: PHOTOS.into(),
        section: "example.syncthing".into(),
        id: "withdrawn".into(),
        ..RailEntry::default()
    };
    cx.update(|window, cx| {
        shell.update(cx, |s, cx| {
            s.rail_focus(true, cx);
            window.focus(&s.dual_focus.rail, cx);
            s.keyboard.context = Context::Rail;
            s.plugin_rail_activate(0, &row, Choice::default(), window, cx);
        })
    });
    frame(&mut cx);
    assert_eq!(place(&shell, 0, &mut cx), before);
    assert!(on_rail(&shell, &mut cx));
}

/// Adds a built-in place row that opens the same folder as the plugin's Photos row.
pub(super) fn add_built_in(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    let row = RailEntry {
        kind: Kind::Home,
        label: "Built in".into(),
        path: PHOTOS.into(),
        ..RailEntry::default()
    };
    add_row(shell, row, cx);
}

/// Adds one built-in row under the plugin's own.
pub(super) fn add_row(shell: &Entity<Shell>, row: RailEntry, cx: &mut VisualTestContext) {
    shell.update(cx, |s, cx| {
        let devices = s.rail.as_ref().unwrap().devices.clone();
        devices.update(cx, |devices, _| {
            devices.sections = vec![RailSection {
                heading: Heading::Key("settings.places.devices"),
                rows: vec![row],
            }]
        });
        s.rail_tail(cx);
    });
    frame(cx);
}

/// Each way of opening a row, on a plugin row and on a built-in place row, leaves the keyboard in the same place.
#[gpui::test]
fn plugin_rail_rows_treat_the_pointer_and_an_open_folder_as_built_in_rows_do(
    cx: &mut TestAppContext,
) {
    let mut seen = Vec::new();
    for label in ["Photos", "Built in"] {
        let (mut fixture, shell, mut cx) = Fixture::open("syncthing", cx);
        fixture.pump(&mut cx);
        add_built_in(&shell, &mut cx);
        click(&shell, label, &mut cx);
        assert_eq!(place(&shell, 0, &mut cx), PHOTOS, "a click opens {label}");
        let from_list = on_rail(&shell, &mut cx);
        // Focus the rail, then click: a pointer open leaves the keyboard where it was.
        cx.update(|window, cx| {
            shell.update(cx, |s, cx| {
                s.step(0, Step::OpenPlace("/tmp".into()), window, cx)
                    .unwrap();
                s.rail_focus(true, cx);
                window.focus(&s.dual_focus.rail, cx);
                s.keyboard.context = Context::Rail;
            })
        });
        frame(&mut cx);
        click(&shell, label, &mut cx);
        assert_eq!(place(&shell, 0, &mut cx), PHOTOS);
        let from_rail = on_rail(&shell, &mut cx);
        let listing = shell.read_with(&cx, |s, _| {
            s.panes[0].as_ref().unwrap().pane.greatest_listing + 1
        });
        land(&shell, &mut cx, PHOTOS, Vec::new(), listing);
        // Landing runs the clock, and the device source's own poll drops the row it did not list.
        add_built_in(&shell, &mut cx);
        press_key(&shell, label, "enter", &mut cx);
        seen.push([from_list, from_rail, on_rail(&shell, &mut cx)]);
    }
    assert_eq!(seen[0], seen[1], "plugin row against built-in row");
    assert_eq!(seen[0][..2], [false, true], "a click moves no keyboard");
}

#[gpui::test]
fn plugin_rail_remote_row_moves_the_keyboard_only_when_its_mount_lands(cx: &mut TestAppContext) {
    for keyboard in [true, false] {
        let (mut fixture, shell, mut cx) = Fixture::open("virtual-place", cx);
        let mounts = Rc::new(Mounts::default());
        shell.update(&mut cx, |s, _| {
            let join = s.rail.as_mut().unwrap();
            join.network = None;
            join.network_runner = mounts.clone();
        });
        opens(&mut fixture, "sftp://fixture/share", &mut cx);
        let before = place(&shell, 0, &mut cx);
        if keyboard {
            press_key(&shell, "Example Files", "enter", &mut cx);
        } else {
            cx.update(|window, cx| {
                shell.update(cx, |s, cx| {
                    s.rail_focus(true, cx);
                    window.focus(&s.dual_focus.rail, cx);
                    s.keyboard.context = Context::Rail;
                })
            });
            frame(&mut cx);
            click(&shell, "Example Files", &mut cx);
        }
        assert_eq!(
            place(&shell, 0, &mut cx),
            before,
            "the mount has not answered"
        );
        assert!(
            on_rail(&shell, &mut cx),
            "the rail keeps the keyboard meanwhile"
        );
        mounts.answer("mount", "", &mut cx);
        mounts.answer("info", &format!("local path: {REMOTE}\n"), &mut cx);
        frame(&mut cx);
        assert_eq!(place(&shell, 0, &mut cx), REMOTE);
        assert_eq!(on_rail(&shell, &mut cx), !keyboard, "keyboard: {keyboard}");
    }
}
