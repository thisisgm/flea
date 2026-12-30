//! A quit signals every child a hung peer keeps open: the drive's, the share's and the Taildrop send's.
use crate::{
    backend::Backend,
    g2::device_rail::process::{Event, Handle, Job, KillProbe, Outcome, Runner},
    state::{tests::shell_with, Shell},
    window::rail::mount_with_source,
};
use flea::ui_logic_device_rail::{menu::RailAction, mounts::rail_key, Kind, RailEntry};
use gpui::{AnyView, Entity, TestAppContext, VisualTestContext};
use std::{cell::RefCell, rc::Rc};

const STICK: &str = r#"{"blockdevices":[{"name":"sda1","path":"/dev/sda1","type":"part","label":"Stick","mountpoints":["/media/stick"],"fstype":"exfat","rm":true}]}"#;

/// Listings answer at once; every release hangs until its probe is killed.
#[derive(Default)]
struct Hung(RefCell<Vec<(String, KillProbe, async_channel::Sender<Event>)>>);

impl Runner for Hung {
    fn start(&self, job: Job) -> Handle {
        let (handle, send, probe) = Handle::probed();
        let line = job.argv.join(" ");
        let stdout = match line.as_str() {
            _ if line.starts_with("lsblk") => STICK,
            _ if line.contains("mount") && line.contains(" -u ") => {
                self.0.borrow_mut().push((line, probe, send));
                return handle;
            }
            _ => "",
        };
        let _ = send.try_send(Event::Exited(Outcome {
            stdout: stdout.into(),
            ..Outcome::default()
        }));
        handle
    }
}

fn open(runner: Rc<Hung>, cx: &mut TestAppContext) -> (Entity<Shell>, VisualTestContext) {
    let (backend, _lines) = Backend::test_lines();
    let (shell, cx) = cx.add_window_view(|window, cx| {
        let mut shell = shell_with(backend, cx);
        let mut join = mount_with_source(
            shell.locale.catalog.clone(),
            &shell.launch.settings.data,
            0,
            runner.clone(),
            Some("testhost".into()),
            None,
            cx,
        );
        join.network_runner = runner;
        shell.slots.rail = Some(AnyView::from(join.host.clone()));
        shell.rail = Some(join);
        shell.ensure_network(window, cx);
        shell
    });
    cx.run_until_parked();
    (shell, cx)
}

#[gpui::test]
fn l8_a_quit_kills_the_drive_share_and_taildrop_children_it_leaves(cx: &mut TestAppContext) {
    let runner = Rc::new(Hung::default());
    let (shell, mut cx) = open(runner.clone(), cx);
    shell.update(&mut cx, |shell, cx| {
        let devices = shell.rail.as_ref().unwrap().devices.clone();
        devices.update(cx, |source, cx| {
            let key = rail_key(&source.devices.entries[0]);
            source.release_by(RailAction::UnmountVolume, &key, 0, cx);
            source.quiesced("/media/stick", Vec::new(), cx);
        });
        let share = RailEntry {
            kind: Kind::Share,
            label: "nas".into(),
            path: "/mnt/nas".into(),
            uri: "/mnt/nas".into(),
            fstype: "fuse.rclone".into(),
            mounted: true,
            ..RailEntry::default()
        };
        let service = shell.network().unwrap().service.clone();
        service.update(cx, |service, cx| service.unmount(&share, "", 1, cx));
    });
    cx.run_until_parked();
    let killed = || -> Vec<bool> { runner.0.borrow().iter().map(|job| job.1.killed()).collect() };
    assert_eq!(
        killed(),
        [false, false],
        "{:?}",
        runner.0.borrow().iter().map(|j| &j.0).collect::<Vec<_>>()
    );
    shell.update(&mut cx, |shell, cx| shell.quit(cx));
    assert_eq!(killed(), [true, true]);
    assert!(
        shell.read_with(&cx, |shell, _| shell.panes[0]
            .as_ref()
            .unwrap()
            .backend
            .is_none()),
        "closing backend stdin ends detached backend jobs including Taildrop"
    );
}
