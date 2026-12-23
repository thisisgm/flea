//! A gio or udisks child that never answers is given up by its deadline, and the rail takes the next request.
use super::devices::{Devices, Effect, Moved, Proc};
use super::phones::{self, Phones};
use super::process::Outcome;
use super::release_deadline::{MOUNT_CHILD_WAIT_MS, RELEASE_WAIT_MS};

const STICK: &str = r#"{"blockdevices":[{"name":"sda","path":"/dev/sda","type":"disk","rm":true,"children":[{"name":"sda1","path":"/dev/sda1","type":"part","label":"Stick","mountpoints":["/media/stick"],"fstype":"exfat","rm":true}]}]}"#;
const LOOSE: &str = r#"{"blockdevices":[{"name":"sda","path":"/dev/sda","type":"disk","rm":true,"children":[{"name":"sda1","path":"/dev/sda1","type":"part","label":"Stick","mountpoints":[null],"fstype":"exfat","rm":true}]}]}"#;
const VAULT: &str = r#"{"blockdevices":[{"name":"sdb1","path":"/dev/sdb1","type":"part","fstype":"crypto_LUKS","children":[{"name":"vault","path":"/dev/mapper/vault","type":"crypt","fstype":"ext4","label":"vault","mountpoints":["/run/media/gm/vault"]}]}]}"#;
const PHONE: &str = "Volume(0): Pixel\n  Type: GProxyVolume (GProxyVolumeMonitorMTP)\n  ids:\n   unix-device: '/dev/bus/usb/001/005'\n  activation_root=mtp://Google_Pixel/\n  can_mount=1\n  Mount(0): Pixel -> mtp://Google_Pixel/\n";

fn listed(body: &str) -> Outcome {
    Outcome {
        code: 0,
        stdout: body.into(),
        stderr: String::new(),
    }
}

fn devices(body: &str) -> Devices {
    let mut devices = Devices::new("host");
    devices.poll(0);
    devices.list_exited(&listed(body));
    devices
}

fn at(devices: &Devices, label: &str) -> usize {
    devices
        .entries
        .iter()
        .position(|entry| entry.label == label)
        .unwrap()
}

fn starts(effects: &[Effect], proc: Proc) -> bool {
    effects
        .iter()
        .any(|effect| matches!(effect, Effect::Start(started, _) if *started == proc))
}

fn retires(effects: &[Effect], proc: Proc) -> bool {
    effects
        .iter()
        .any(|effect| matches!(effect, Effect::Retire(retired) if *retired == proc))
}

/// The keys of every error these effects say.
fn errors(effects: &[Effect]) -> Vec<&'static str> {
    effects
        .iter()
        .filter_map(|effect| match effect {
            Effect::Message(note, true) => Some(note.key),
            Effect::Operation { headline, .. } => headline.as_ref().map(|note| note.key),
            _ => None,
        })
        .collect()
}

#[test]
fn l8_a_hung_unmount_is_given_up_and_the_next_release_runs() {
    let mut d = devices(STICK);
    let stick = at(&d, "Stick");
    d.unmount(stick);
    d.child_started(Proc::Unmount, 100);
    assert!(d.deadline().is_some_and(|due| due <= 100 + RELEASE_WAIT_MS));
    let busy = d.unmount(stick);
    assert!(
        matches!(&busy[..], [Effect::Message(note, false)] if note.key == "device.still_unmounting"),
        "{busy:?}"
    );
    assert!(errors(&d.tick(99 + RELEASE_WAIT_MS)).is_empty());
    let late = d.tick(100 + RELEASE_WAIT_MS);
    assert!(retires(&late, Proc::Unmount), "{late:?}");
    assert_eq!(errors(&late), ["device.unmount_failed"]);
    assert!(!d.releasing() && !d.running(Proc::Unmount));
    assert!(starts(&d.eject(stick, 40_000), Proc::Eject));
}

#[test]
fn l8_a_release_held_by_its_quiesce_is_not_timed_until_its_child_starts() {
    let mut d = devices(STICK);
    let stick = at(&d, "Stick");
    d.unmount(stick);
    assert!(errors(&d.tick(10 * RELEASE_WAIT_MS)).is_empty());
    assert!(d.releasing());
}

#[test]
fn l8_a_hung_eject_ends_unconfirmed_and_never_says_safe() {
    let mut d = devices(STICK);
    let stick = at(&d, "Stick");
    d.eject(stick, 10);
    d.moved = (
        "/media/stick".into(),
        vec![Moved {
            side: 0,
            from: "/media/stick/a".into(),
            to: "/home/u".into(),
        }],
    );
    d.child_started(Proc::Eject, 10);
    let late = d.tick(10 + RELEASE_WAIT_MS);
    assert!(retires(&late, Proc::Eject), "{late:?}");
    assert_eq!(errors(&late), ["device.unconfirmed"]);
    assert!(d.moved.1.is_empty(), "a hung volume takes no pane back");
    let gone = d.list_exited(&listed(LOOSE));
    assert!(errors(&gone).is_empty(), "{gone:?}");
    assert!(!d.releasing() && !d.running(Proc::Eject));
}

#[test]
fn l8_data_still_reaching_the_drive_keeps_a_release_alive() {
    let stat = |written: u32| format!("1 0 8 0 5 0 {written} 0 0 0 0");
    let mut d = devices(STICK);
    let stick = at(&d, "Stick");
    d.eject(stick, 0);
    d.child_started(Proc::Eject, 0);
    let read = d.poll(1_000);
    assert!(
        read.iter()
            .any(|e| matches!(e, Effect::ReadSectors(path) if path == "/sys/class/block/sda/stat")),
        "{read:?}"
    );
    d.note_power_sectors(&stat(100), 1_000);
    d.note_power_sectors(&stat(900), 20_000);
    assert!(
        errors(&d.tick(RELEASE_WAIT_MS)).is_empty(),
        "still flushing"
    );
    d.note_power_sectors(&stat(900), 40_000);
    let late = d.tick(20_000 + RELEASE_WAIT_MS);
    assert_eq!(errors(&late), ["device.unconfirmed"], "no more progress");
}

#[test]
fn l8_an_encrypted_unmount_watches_its_partition_not_its_mapping() {
    let mut d = devices(VAULT);
    let vault = at(&d, "vault");
    d.unmount(vault);
    d.child_started(Proc::Unmount, 0);
    let read = d.poll(1_000);
    assert!(
        read.iter().any(
            |e| matches!(e, Effect::ReadSectors(path) if path == "/sys/class/block/sdb1/stat")
        ),
        "{read:?}"
    );
}

#[test]
fn l8_a_hung_lock_is_judged_by_a_fresh_listing_and_frees_the_queue() {
    let mut d = devices(VAULT);
    let vault = at(&d, "vault");
    d.unmount(vault);
    d.child_started(Proc::Unmount, 0);
    assert!(starts(&d.unmount_exited(&Outcome::code(0), 10), Proc::Lock));
    d.child_started(Proc::Lock, 10);
    d.lock_queue.push(("/dev/sdc1".into(), "Other".into()));
    let late = d.tick(10 + RELEASE_WAIT_MS);
    assert!(retires(&late, Proc::Lock), "{late:?}");
    assert!(starts(&late, Proc::Lock), "the queued lock runs: {late:?}");
    let early = d.list_exited(&listed(VAULT));
    assert!(
        errors(&early).is_empty(),
        "that listing began before the lock was given up"
    );
    d.poll(20 + RELEASE_WAIT_MS);
    let open = d.list_exited(&listed(VAULT));
    assert_eq!(errors(&open), ["device.unlock.lock_failed"]);
}

#[test]
fn l8_a_hung_mount_stops_blocking_every_other_drive() {
    let mut d = devices(LOOSE);
    let stick = at(&d, "Stick");
    assert!(starts(&d.activate(stick), Proc::Mount));
    d.child_started(Proc::Mount, 0);
    let late = d.tick(MOUNT_CHILD_WAIT_MS);
    assert!(retires(&late, Proc::Mount), "{late:?}");
    assert_eq!(errors(&late), ["device.mount_failed"]);
    assert!(!d.awaiting_mount());
    assert!(starts(&d.activate(stick), Proc::Mount));
}

fn phone() -> Phones {
    let mut phones = Phones::default();
    phones.rebuild(PHONE);
    assert!(phones.entries[0].mounted, "{:?}", phones.entries);
    phones
}

fn said(effects: &[phones::Effect]) -> Vec<(&'static str, bool)> {
    effects
        .iter()
        .filter_map(|effect| match effect {
            phones::Effect::Message(note, error) => Some((note.key, *error)),
            _ => None,
        })
        .collect()
}

#[test]
fn l8_a_hung_phone_unmount_says_it_is_busy_then_is_given_up() {
    let mut phones = phone();
    assert!(matches!(&phones.unmount(0)[..], [phones::Effect::Start(_)]));
    phones.started(5);
    assert_eq!(
        said(&phones.unmount(0)),
        [("device.still_unmounting", false)]
    );
    assert_eq!(phones.deadline(), Some(5 + phones::UNMOUNT_WAIT_MS));
    assert!(phones.tick(4 + phones::UNMOUNT_WAIT_MS).is_empty());
    let late = phones.tick(5 + phones::UNMOUNT_WAIT_MS);
    assert!(matches!(late[0], phones::Effect::Retire));
    assert_eq!(said(&late), [("device.unmount_failed", true)]);
    assert!(matches!(late.last(), Some(phones::Effect::Released)));
    assert_eq!(phones.deadline(), None);
    assert!(matches!(&phones.unmount(0)[..], [phones::Effect::Start(_)]));
}

#[test]
fn l8_a_phone_refusal_blames_a_transfer_only_when_gio_says_busy() {
    for (stderr, key) in [
        (
            "gio: mtp://Google_Pixel/: Device or resource busy",
            "device.transfer_using",
        ),
        (
            "gio: mtp://Google_Pixel/: Not authorized",
            "device.unmount_refused",
        ),
        (
            "gio: mtp://Google_Pixel/: Unhandled error",
            "device.unmount_failed",
        ),
    ] {
        let mut phones = phone();
        phones.unmount(0);
        let effects = phones.exited(&Outcome {
            code: 2,
            stdout: String::new(),
            stderr: stderr.into(),
        });
        assert_eq!(said(&effects), [(key, true)], "{stderr}");
    }
}
