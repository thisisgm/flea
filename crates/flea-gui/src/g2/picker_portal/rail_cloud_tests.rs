//! PickerPlaces hides Dropbox per flea.dropbox and reads it only inside the fixture home.
use super::tests::fixture::{fixture, Fixture};
use crate::g2::device_rail::process::{
    Event as ChildEvent, Handle, Job, KillProbe, Outcome, Runner,
};
use crate::g2::device_rail::source::fixture::Services;
use gpui::{Modifiers, TestAppContext};
use std::path::{Path, PathBuf};
use std::{cell::RefCell, rc::Rc};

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
    fn finish(&self, head: &[&str], stdout: &str) {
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
                code: 0,
                stdout: stdout.into(),
                stderr: String::new(),
            }))
            .unwrap();
    }

    fn invoked(&self, path: &Path) -> bool {
        let path = path.to_string_lossy().into_owned();
        self.jobs
            .borrow()
            .iter()
            .any(|(argv, _, _)| argv.iter().any(|arg| arg.contains(path.as_str())))
    }
}

fn open<'a>(
    cx: &'a mut TestAppContext,
    state: &flea::jsondoc::Json,
) -> (Fixture<'a>, Rc<FakeDevices>) {
    let service = Rc::new(FakeDevices::default());
    let runner = service.clone();
    cx.update(|cx| {
        cx.set_global(Services {
            runner,
            hostname: "testhost".into(),
            watch_wakes: None,
        })
    });
    let mut f = fixture(cx, r#"{"folder":"/d"}"#, None);
    f.update(|picker, cx| picker.start_places(state, cx));
    f.cx.run_until_parked();
    service.finish(&["lsblk"], r#"{"blockdevices":[]}"#);
    service.finish(&["gio", "mount", "-li"], "");
    f.cx.run_until_parked();
    (f, service)
}

fn labels(f: &mut Fixture) -> Vec<String> {
    f.read(|picker| {
        picker
            .rail
            .labels
            .iter()
            .map(|label| label.to_string())
            .collect()
    })
}

// The fixture home holds Dropbox's info.json, and the network read derives the path from it.
fn place(f: &mut Fixture, cloud: bool) -> (PathBuf, PathBuf) {
    let home = f.root.0.join("home");
    let dropbox = home.join("Dropbox");
    std::fs::create_dir_all(&dropbox).unwrap();
    let info = home.join(".dropbox/info.json");
    std::fs::create_dir_all(info.parent().unwrap()).unwrap();
    let text = format!(r#"{{"personal":{{"path":"{}"}}}}"#, dropbox.display());
    std::fs::write(&info, text).unwrap();
    let mountinfo = f.root.0.join("mountinfo");
    let line = if cloud {
        let target = home.join("pCloud++");
        format!(
            "37 25 0:46 / {} rw - fuse.pcloudpp pcloudpp rw\n",
            target.to_string_lossy()
        )
    } else {
        String::new()
    };
    std::fs::write(&mountinfo, line).unwrap();
    f.update(|picker, cx| {
        let network = picker.rail.network.as_mut().unwrap();
        network.home = home.clone();
        network.mountinfo = mountinfo;
        picker.read_network(cx);
    });
    f.cx.run_until_parked();
    (home, dropbox)
}

#[gpui::test]
fn dropbox_inside_the_fixture_home_draws_and_opens_locally(cx: &mut TestAppContext) {
    let state = flea::jsondoc::parse("{}").unwrap();
    let (mut f, service) = open(cx, &state);
    let (_home, dropbox) = place(&mut f, false);
    super::ey313_tests::draw(&mut f);
    let index = f.read(|picker| {
        let names: Vec<_> = picker.rail.labels.iter().map(|l| l.as_ref()).collect();
        let at = names
            .iter()
            .position(|name| *name == "Dropbox")
            .expect("Dropbox row");
        assert_eq!(
            picker.rail.entries[at].kind,
            flea::ui_logic_rail_places::rail::Kind::Dropbox
        );
        assert_eq!(&*picker.rail.entries[at].path, dropbox.to_str().unwrap());
        at
    });
    const ROW_IDS: [&str; 4] = [
        "picker-rail-row-0",
        "picker-rail-row-1",
        "picker-rail-row-2",
        "picker-rail-row-3",
    ];
    let drawn =
        f.cx.debug_bounds(ROW_IDS[index])
            .expect("the row is painted");
    f.cx.simulate_click(drawn.center(), Modifiers::none());
    f.cx.run_until_parked();
    assert_eq!(
        f.read(|picker| picker.listing.location.clone()),
        dropbox.to_str().unwrap(),
        "clicking Dropbox opens it locally"
    );
    assert!(!service.invoked(&dropbox), "no helper is asked to mount it");
}

#[gpui::test]
fn disabled_dropbox_setting_hides_it_and_keeps_the_cloud_mount(cx: &mut TestAppContext) {
    let state = flea::jsondoc::parse(r#"{"plugins":{"flea.dropbox":{"enabled":false}}}"#).unwrap();
    let (mut f, _service) = open(cx, &state);
    let (home, _dropbox) = place(&mut f, true);
    f.update(|picker, cx| {
        let network = picker.rail.network.as_mut().unwrap();
        network.dropbox = home.join(".dropbox/info.json");
        picker.read_network(cx);
    });
    f.cx.run_until_parked();
    let shown = labels(&mut f);
    assert!(!shown.iter().any(|label| label == "Dropbox"), "{shown:?}");
    let cloud = home.join("pCloud++");
    let row = f.read(|picker| {
        let at = picker
            .rail
            .entries
            .iter()
            .position(|entry| &*entry.path == cloud.to_str().unwrap())
            .expect("pCloud++ row");
        (
            picker.rail.labels[at].to_string(),
            picker.rail.entries[at].kind,
        )
    });
    assert_eq!(
        row,
        (
            "pCloud++".to_owned(),
            flea::ui_logic_rail_places::rail::Kind::Cloud
        )
    );
}

#[gpui::test]
fn live_dropbox_toggle_hides_and_restores_through_a_late_read(cx: &mut TestAppContext) {
    let on = flea::jsondoc::parse(r#"{"plugins":{"flea.dropbox":{"enabled":true}}}"#).unwrap();
    let off = flea::jsondoc::parse(r#"{"plugins":{"flea.dropbox":{"enabled":false}}}"#).unwrap();
    let (mut f, service) = open(cx, &on);
    let (home, _dropbox) = place(&mut f, true);
    assert!(labels(&mut f).iter().any(|label| label == "Dropbox"));
    f.update(|picker, cx| picker.rail_favourites(&off, cx));
    f.cx.run_until_parked();
    let hidden = labels(&mut f);
    assert!(!hidden.iter().any(|label| label == "Dropbox"), "{hidden:?}");
    assert!(hidden.iter().any(|label| label == "pCloud++"), "{hidden:?}");
    f.update(|picker, cx| picker.read_network(cx));
    f.cx.run_until_parked();
    let late = labels(&mut f);
    assert!(!late.iter().any(|label| label == "Dropbox"), "{late:?}");
    assert!(late.iter().any(|label| label == "pCloud++"), "{late:?}");
    let focus = f.read(|picker| picker.rail.focus.clone());
    f.cx.update(|window, cx| window.focus(&focus, cx));
    f.cx.run_until_parked();
    let cloud = home.join("pCloud++").to_string_lossy().into_owned();
    f.update(|picker, cx| {
        let at = picker
            .rail
            .entries
            .iter()
            .position(|entry| entry.path.as_str() == cloud.as_str())
            .expect("pCloud++ row");
        picker.rail.cursor = at;
        cx.notify();
    });
    f.cx.run_until_parked();
    f.update(|picker, cx| picker.rail_favourites(&on, cx));
    f.cx.run_until_parked();
    let back = labels(&mut f);
    assert!(back.iter().any(|label| label == "Dropbox"), "{back:?}");
    assert!(back.iter().any(|label| label == "pCloud++"), "{back:?}");
    assert_eq!(
        f.read(|picker| picker.rail.entries[picker.rail.cursor].path.clone()),
        cloud,
        "restoring Dropbox keeps the cursor on pCloud++"
    );
    f.cx.simulate_keystrokes("enter");
    f.cx.run_until_parked();
    assert_eq!(
        f.read(|picker| picker.listing.location.clone()),
        cloud,
        "Enter opens pCloud++, not Dropbox"
    );
    let cloud_path = PathBuf::from(&cloud);
    assert!(
        !service.invoked(&cloud_path),
        "no helper is asked to mount it"
    );
}

#[gpui::test]
fn duplicate_path_favourites_keep_cursor_on_second_entry_across_rebuild(cx: &mut TestAppContext) {
    let first = concat!(
        r#"{"places":{"favourites":["#,
        r#"{"label":"First","path":"/shared"},"#,
        r#"{"label":"Second","path":"/shared"}]}}"#,
    );
    let state = flea::jsondoc::parse(first).unwrap();
    let (mut f, _service) = open(cx, &state);
    f.update(|picker, cx| picker.rail_favourites(&state, cx));
    f.cx.run_until_parked();
    let focus = f.read(|picker| picker.rail.focus.clone());
    f.cx.update(|window, cx| window.focus(&focus, cx));
    f.cx.run_until_parked();
    let shown = labels(&mut f);
    let second = shown
        .iter()
        .position(|label| label.as_str() == "Second")
        .expect("Second row");
    f.update(|picker, cx| {
        picker.rail.cursor = second;
        picker.rebuild_rail(cx);
    });
    f.cx.run_until_parked();
    assert_eq!(f.read(|picker| picker.rail.cursor), second);
    assert_eq!(
        labels(&mut f).get(second).map(String::as_str),
        Some("Second")
    );

    let same = concat!(
        r#"{"places":{"favourites":["#,
        r#"{"label":"Same","path":"/shared"},"#,
        r#"{"label":"Same","path":"/shared"}]}}"#,
    );
    let state = flea::jsondoc::parse(same).unwrap();
    f.update(|picker, cx| picker.rail_favourites(&state, cx));
    f.cx.run_until_parked();
    let shown = labels(&mut f);
    let rows: Vec<_> = shown
        .iter()
        .enumerate()
        .filter(|(_, label)| label.as_str() == "Same")
        .map(|(at, _)| at)
        .collect();
    assert_eq!(rows.len(), 2, "{shown:?}");
    let second = rows[1];
    f.update(|picker, cx| {
        picker.rail.cursor = second;
        picker.rebuild_rail(cx);
    });
    f.cx.run_until_parked();
    assert_eq!(f.read(|picker| picker.rail.cursor), second);
    assert_eq!(labels(&mut f).get(second).map(String::as_str), Some("Same"));
}
