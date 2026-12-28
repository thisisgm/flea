//! #205: a pressed drive opens only on its own mount, as v0.3.12 PickerPlaces.qml deviceOpened matches device and path, and Back returns to Recent.
use super::tests::fixture::{fixture, Fixture};
use crate::g2::device_rail::process::{
    Event as ChildEvent, Handle, Job, KillProbe, Outcome, Runner,
};
use crate::g2::device_rail::source::fixture::Services;
use gpui::TestAppContext;
use std::{cell::RefCell, rc::Rc};

// Sample input: lsblk --json with two removable volumes, Alpha on /dev/sdb1 and Beta on /dev/sdc1, each mounted when named.
fn blocks(mounted: &[&str]) -> String {
    let volume = |name: &str, label: &str| {
        let point = if mounted.contains(&label) {
            format!(r#""/run/media/test/{label}""#)
        } else {
            "null".into()
        };
        format!(
            r#"{{"name":"{name}","path":"/dev/{name}","type":"part","label":"{label}","mountpoints":[{point}],"fstype":"ext4","rm":true,"size":1000000}}"#
        )
    };
    format!(
        r#"{{"blockdevices":[{},{}]}}"#,
        volume("sdb1", "Alpha"),
        volume("sdc1", "Beta")
    )
}

type RecordedJob = (Vec<String>, async_channel::Sender<ChildEvent>, KillProbe);

#[derive(Default)]
struct FakeDevices {
    jobs: RefCell<Vec<RecordedJob>>,
}

impl Runner for FakeDevices {
    fn start(&self, job: Job) -> Handle {
        let (handle, sender, probe) = Handle::probed();
        self.jobs.borrow_mut().push((job.argv, sender, probe));
        handle
    }
}

impl FakeDevices {
    // Answers the oldest unanswered job whose argv starts with `head`.
    fn answer(&self, head: &[&str], stdout: &str) {
        self.finish(head, 0, stdout);
    }

    fn finish(&self, head: &[&str], code: i32, stdout: &str) {
        let mut jobs = self.jobs.borrow_mut();
        let index = jobs
            .iter()
            .position(|(argv, _, _)| {
                argv.iter()
                    .map(String::as_str)
                    .take(head.len())
                    .eq(head.iter().copied())
            })
            .unwrap_or_else(|| panic!("no {head:?} job was started"));
        let (_, sender, _) = jobs.remove(index);
        sender
            .try_send(ChildEvent::Exited(Outcome {
                code,
                stdout: stdout.into(),
                stderr: String::new(),
            }))
            .unwrap();
    }
}

fn open(cx: &mut TestAppContext) -> (Fixture<'_>, Rc<FakeDevices>) {
    open_request(cx, r#"{"folder":"/d"}"#)
}

fn open_request<'a>(cx: &'a mut TestAppContext, request: &str) -> (Fixture<'a>, Rc<FakeDevices>) {
    let service = Rc::new(FakeDevices::default());
    let runner = service.clone();
    cx.update(|cx| {
        cx.set_global(Services {
            runner,
            hostname: "testhost".into(),
            watch_wakes: None,
        })
    });
    let mut f = fixture(cx, request, None);
    f.update(|picker, cx| picker.start_places(&flea::jsondoc::Json::Null, cx));
    f.cx.run_until_parked();
    service.answer(&["lsblk"], &blocks(&[]));
    service.answer(&["gio", "mount", "-li"], "");
    f.cx.run_until_parked();
    (f, service)
}

fn press(f: &mut Fixture, label: &str) {
    f.update(|picker, cx| {
        let index = picker
            .rail
            .labels
            .iter()
            .position(|shown| shown.as_ref() == label)
            .unwrap_or_else(|| panic!("{label} is on the rail: {:?}", picker.rail.labels));
        picker.rail_choose(index, cx);
    });
    f.cx.run_until_parked();
}

// Alpha's mount ends and the next listing shows it mounted, which raises its Opened.
fn alpha_mounts(f: &mut Fixture, service: &FakeDevices) {
    service.answer(&["gio", "mount", "-d", "/dev/sdb1"], "");
    f.cx.run_until_parked();
    service.answer(&["lsblk"], &blocks(&["Alpha"]));
    f.cx.run_until_parked();
}

#[gpui::test]
fn a_pressed_drive_mounts_and_opens_its_own_folder(cx: &mut TestAppContext) {
    let (mut f, service) = open(cx);
    press(&mut f, "Alpha");
    alpha_mounts(&mut f, &service);
    assert_eq!(
        f.read(|picker| picker.listing.location.clone()),
        "/run/media/test/Alpha"
    );
}

#[gpui::test]
fn another_drives_mount_is_not_the_pressed_drives_answer(cx: &mut TestAppContext) {
    let (mut f, service) = open(cx);
    press(&mut f, "Alpha");
    // Beta is refused while Alpha mounts, and it is now the press the dialog waits on.
    press(&mut f, "Beta");
    assert_eq!(
        f.read(|picker| picker.rail.awaiting.clone()),
        "/dev/sdc1",
        "the dialog waits on Beta, so only the device match can turn Alpha's mount away"
    );
    alpha_mounts(&mut f, &service);
    assert_eq!(f.read(|picker| picker.listing.location.clone()), "/d");
}

#[gpui::test]
fn a_folder_opened_meanwhile_ends_the_drive_wait(cx: &mut TestAppContext) {
    let (mut f, service) = open(cx);
    press(&mut f, "Alpha");
    f.update(|picker, cx| picker.open_folder("/srv", cx));
    alpha_mounts(&mut f, &service);
    assert_eq!(f.read(|picker| picker.listing.location.clone()), "/srv");
}

#[gpui::test]
fn back_from_a_folder_opened_out_of_recent_lists_recent_again(cx: &mut TestAppContext) {
    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    super::side_button_tests::landed(&mut f, "/d");
    let history = f.root.0.join("recently-used.xbel");
    f.update(|picker, cx| {
        picker.rail.history = history.to_string_lossy().into_owned();
        picker.rail_choose(0, cx);
    });
    f.cx.run_until_parked();
    super::side_button_tests::landed(&mut f, "/");
    f.update(|picker, cx| picker.open_folder("/srv/docs", cx));
    super::side_button_tests::landed(&mut f, "/srv/docs");
    let sent = f.listing.sent().len();
    f.update(|picker, cx| picker.go_back(cx));
    f.cx.run_until_parked();
    assert!(f.listing.sent().len() > sent, "Back asks for Recent again");
    assert_eq!(
        f.read(|picker| picker.listing.location.clone()),
        flea::ui_logic_picker_portal::RECENT
    );
    assert!(f.listing.sent().last().unwrap().contains("listpaths"));
}

#[gpui::test]
fn a_late_mount_retires_the_old_parents_card(cx: &mut TestAppContext) {
    for card_open in [false, true] {
        let (mut f, service) = open_request(cx, r#"{"folder":"/d","directory":true}"#);
        super::side_button_tests::landed(&mut f, "/d");
        let focus = f.read(|p| p.focus.clone());
        f.cx.update(|window, cx| window.focus(&focus, cx));
        assert!(f.read(|p| p.can_new_folder()));
        if card_open {
            f.cx.simulate_keystrokes("ctrl-shift-n");
            f.cx.simulate_input("Trip");
            assert!(f.read(|p| p.chrome.folder.is_some()));
        }
        press(&mut f, "Alpha");
        if !card_open {
            f.cx.simulate_keystrokes("ctrl-shift-n");
            assert!(f.read(|p| p.chrome.folder.is_none()));
        }
        alpha_mounts(&mut f, &service);
        super::side_button_tests::landed(&mut f, "/run/media/test/Alpha");
        assert!(f.read(|p| p.chrome.folder.is_none() && p.can_new_folder()));
        assert_eq!(
            f.read(|p| p.listing.location.clone()),
            "/run/media/test/Alpha"
        );
        assert!(f.checks.sent().is_empty());
    }
}

#[gpui::test]
fn mount_refusal_releases_new_folder_in_the_original_directory(cx: &mut TestAppContext) {
    let (mut f, service) = open_request(cx, r#"{"folder":"/d","directory":true}"#);
    super::side_button_tests::landed(&mut f, "/d");
    press(&mut f, "Alpha");
    assert!(!f.read(|p| p.can_new_folder()));
    service.finish(&["gio", "mount", "-d", "/dev/sdb1"], 1, "");
    f.cx.run_until_parked();
    assert!(f.read(|p| p.listing.location == "/d" && p.can_new_folder()));
}

#[gpui::test]
fn an_idle_fstab_automount_is_drawn_on_the_rail_and_a_click_opens_its_folder(
    cx: &mut TestAppContext,
) {
    let (mut f, service) = open(cx);
    let fstab = f.root.0.join("fstab");
    let line =
        "//nas/media /fixture/nas cifs noauto,x-systemd.automount,x-gvfs-name=My%20NAS 0 0\n";
    std::fs::write(&fstab, line).unwrap();
    f.update(|picker, cx| {
        picker.rail.network.as_mut().unwrap().fstab = fstab;
        picker.read_network(cx);
    });
    f.cx.run_until_parked();
    super::ey313_tests::draw(&mut f);
    let row = f.read(|picker| {
        let labels: Vec<_> = picker.rail.labels.iter().map(|row| row.as_ref()).collect();
        assert_eq!(labels[2..], ["My NAS", "Alpha", "Beta"]);
        picker.rail.entries[2].clone()
    });
    assert_eq!((&*row.path, row.mounted), ("/fixture/nas", Some(false)));
    let drawn = f.cx.debug_bounds("picker-rail-row-2");
    let at = drawn.expect("the row is painted").center();
    f.cx.simulate_click(at, gpui::Modifiers::none());
    f.cx.run_until_parked();
    assert_eq!(
        f.read(|picker| picker.listing.location.clone()),
        "/fixture/nas",
        "listing the folder is what triggers the automount"
    );
    let jobs = service.jobs.borrow();
    assert!(
        jobs.iter()
            .all(|(argv, _, _)| !argv.contains(&"/fixture/nas".to_owned())),
        "no helper is asked to mount it"
    );
}

#[gpui::test]
fn a_home_cloud_fuse_mount_is_drawn_on_the_rail_and_a_click_opens_its_folder(
    cx: &mut TestAppContext,
) {
    let (mut f, service) = open(cx);
    let home = f.root.0.join("home");
    let target = home.join("pCloud++");
    let mountinfo = f.root.0.join("mountinfo");
    let line = format!(
        "37 25 0:46 / {} rw - fuse.pcloudpp pcloudpp rw\n",
        target.to_string_lossy()
    );
    std::fs::write(&mountinfo, line).unwrap();
    f.update(|picker, cx| {
        let network = picker.rail.network.as_mut().unwrap();
        network.home = home;
        network.mountinfo = mountinfo;
        picker.read_network(cx);
    });
    f.cx.run_until_parked();
    super::ey313_tests::draw(&mut f);
    let row = f.read(|picker| {
        let labels: Vec<_> = picker.rail.labels.iter().map(|row| row.as_ref()).collect();
        assert_eq!(labels[2..], ["pCloud++", "Alpha", "Beta"]);
        picker.rail.entries[2].clone()
    });
    assert_eq!(
        (&*row.path, row.mounted),
        (target.to_str().unwrap(), Some(true))
    );
    let drawn = f.cx.debug_bounds("picker-rail-row-2");
    let at = drawn.expect("the row is painted").center();
    f.cx.simulate_click(at, gpui::Modifiers::none());
    f.cx.run_until_parked();
    assert_eq!(
        f.read(|picker| picker.listing.location.clone()),
        target.to_str().unwrap(),
        "clicking a mounted cloud folder opens it locally"
    );
    let jobs = service.jobs.borrow();
    assert!(
        jobs.iter()
            .all(|(argv, _, _)| !argv.contains(&target.to_string_lossy().into_owned())),
        "no helper is asked to mount it"
    );
}
