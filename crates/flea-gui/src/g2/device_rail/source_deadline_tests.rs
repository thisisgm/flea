//! The driver arms the deadlines on the real timer: a child that never answers is killed and its slot takes the next.
use super::super::process::{Event as ChildEvent, Handle, Job, KillProbe, Outcome};
use super::super::release_deadline::RELEASE_WAIT_MS;
use super::*;
use flea::ui_logic_device_rail::{menu::RailAction, mounts::rail_key};
use gpui::{AppContext, Entity, TestAppContext};

const STICK: &str = r#"{"blockdevices":[{"name":"sda1","path":"/dev/sda1","type":"part","label":"Stick","mountpoints":["/media/stick"],"fstype":"exfat","rm":true}]}"#;
const PHONE: &str = "Volume(0): Pixel\n  Type: GProxyVolume (GProxyVolumeMonitorMTP)\n  activation_root=mtp://Pixel/\n  can_mount=1\n  Mount(0): Pixel -> mtp://Pixel/\n";

/// Listings answer at once; every release hangs until its probe is killed.
#[derive(Default)]
struct Hung {
    releases: RefCell<Vec<(String, KillProbe, async_channel::Sender<ChildEvent>)>>,
}

impl Runner for Hung {
    fn start(&self, job: Job) -> Handle {
        let (handle, send, probe) = Handle::probed();
        let line = job.argv.join(" ");
        let stdout = match line.as_str() {
            "gio mount -li" => PHONE,
            _ if line.starts_with("lsblk") => STICK,
            _ if line.starts_with("cat") => "",
            _ => {
                self.releases.borrow_mut().push((line, probe, send));
                return handle;
            }
        };
        send.try_send(ChildEvent::Exited(Outcome {
            stdout: stdout.into(),
            ..Outcome::default()
        }))
        .unwrap();
        handle
    }
}

fn open(cx: &mut TestAppContext) -> (Rc<Hung>, Entity<Source>) {
    let runner = Rc::new(Hung::default());
    let source = cx.new(|_| Source::new(runner.clone(), Some("host".into()), &Json::Null));
    source.update(cx, |source, cx| source.set_polling(true, cx));
    cx.run_until_parked();
    source.update(cx, |source, _| {
        source.drain_events();
        assert_eq!(
            (source.devices.entries.len(), source.phones.entries.len()),
            (1, 1)
        );
    });
    (runner, source)
}

fn said(source: &Entity<Source>, cx: &mut TestAppContext) -> Vec<&'static str> {
    source.update(cx, |source, _| {
        source
            .drain_events()
            .into_iter()
            .filter_map(|request| match request.event {
                Event::Device(Effect::Message(note, _)) => Some(note.key),
                Event::Device(Effect::Operation { headline, .. }) => headline.map(|note| note.key),
                _ => None,
            })
            .collect()
    })
}

fn unmount(source: &Entity<Source>, cx: &mut TestAppContext) {
    source.update(cx, |source, cx| {
        let key = rail_key(&source.devices.entries[0]);
        source.release_by(RailAction::UnmountVolume, &key, 0, cx);
        source.quiesced("/media/stick", Vec::new(), cx);
    });
    cx.run_until_parked();
}

fn wait(ms: u64, cx: &mut TestAppContext) {
    for _ in 0..ms.div_ceil(1_000) {
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
    }
}

#[gpui::test]
fn l8_a_hung_volume_unmount_is_killed_on_the_timer_and_can_be_retried(cx: &mut TestAppContext) {
    let (runner, source) = open(cx);
    unmount(&source, cx);
    assert_eq!(runner.releases.borrow()[0].0, "gio mount -u /media/stick");
    wait(RELEASE_WAIT_MS + 1_000, cx);
    assert!(runner.releases.borrow()[0].1.killed());
    assert_eq!(said(&source, cx), ["device.unmount_failed"]);
    unmount(&source, cx);
    assert_eq!(runner.releases.borrow().len(), 2, "the slot is free");
    // The first child's late exit is no answer for the second.
    let late = runner.releases.borrow()[0].2.clone();
    let _ = late.try_send(ChildEvent::Exited(Outcome::code(0)));
    cx.run_until_parked();
    source.update(cx, |source, _| assert!(source.devices.releasing()));
}

#[gpui::test]
fn l8_a_hung_phone_unmount_is_killed_on_the_timer_and_can_be_retried(cx: &mut TestAppContext) {
    let (runner, source) = open(cx);
    let key = source.read_with(cx, |source, _| rail_key(&source.phones.entries[0]));
    source.update(cx, |source, cx| source.unmount_phone(&key, 0, cx));
    source.update(cx, |source, cx| source.unmount_phone(&key, 0, cx));
    assert_eq!(said(&source, cx), ["device.still_unmounting"]);
    wait(super::super::phones::UNMOUNT_WAIT_MS + 1_000, cx);
    assert!(runner.releases.borrow()[0].1.killed());
    assert_eq!(said(&source, cx), ["device.unmount_failed"]);
    source.update(cx, |source, cx| source.unmount_phone(&key, 0, cx));
    assert_eq!(runner.releases.borrow().len(), 2, "the slot is free");
}
