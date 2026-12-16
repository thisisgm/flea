//! Issue 232: an emulated Apple GPT USB disk (EFI plus journaled HFS+) driven through the pure Devices state machine.
use crate::g2::device_rail::{
    devices::{Devices, Effect, Proc},
    process::Outcome,
};

/// lsblk's own answer for the disk, verbatim apart from the host's other disks.
const PLUGGED: &str = concat!(
    r#"{"blockdevices":[{"name":"sdb","path":"/dev/sdb","label":null,"mountpoints":[],"rm":false,"ro":false,"tran":"usb","size":805306368,"type":"disk","model":"Elements 25A2","fstype":null,"fsver":null,"parttypename":null,"parttype":null,"pttype":"gpt","partn":null,"uuid":null,"children":["#,
    r#"{"name":"sdb1","path":"/dev/sdb1","label":"EFI","mountpoints":["/run/media/root/EFI"],"rm":false,"ro":false,"tran":null,"size":209715200,"type":"part","model":null,"fstype":"vfat","fsver":"FAT32","parttypename":"EFI System","parttype":"c12a7328-f81f-11d2-ba4b-00a0c93ec93b","pttype":"gpt","partn":1,"uuid":"0FC5-1BE2"},"#,
    r#"{"name":"sdb2","path":"/dev/sdb2","label":"FleaHFS","mountpoints":["/run/media/root/FleaHFS"],"rm":false,"ro":false,"tran":null,"size":594525696,"type":"part","model":null,"fstype":"hfsplus","fsver":null,"parttypename":"Apple HFS/HFS+","parttype":"48465300-0000-11aa-aa11-00306543ecac","pttype":"gpt","partn":2,"uuid":"db641b8d-6f28-3a23-ab4d-3f7cc3fb8ecf"}"#,
    r#"]}]}"#,
);

/// gio's stderr under LC_ALL=C (gvfs 1.62, udisks 2.12) when a reader holds the HFS+ volume.
const BUSY: &str = "gio: file:///run/media/root/FleaHFS: One or more programs are preventing the unmount operation.";

fn starts(effects: &[Effect], proc: Proc, argv: &[&str]) -> bool {
    effects
        .iter()
        .any(|effect| matches!(effect, Effect::Start(p, job) if *p == proc && job.argv == argv))
}

/// The disk listed with udiskie's two mounts, and Eject pressed on its only row.
fn ejecting() -> (Devices, Vec<Effect>) {
    let mut devices = Devices::new("fixture");
    devices.poll(0);
    devices.list_exited(&Outcome {
        stdout: PLUGGED.into(),
        ..Outcome::default()
    });
    let labels: Vec<&str> = devices.entries.iter().map(|e| e.label.as_str()).collect();
    assert_eq!(
        labels,
        ["FleaHFS"],
        "the ESP stays hidden and the HFS+ volume is the disk's one row"
    );
    assert!(
        !devices.entries[0].media_removable,
        "a USB hard disk reports fixed media"
    );
    let effects = devices.eject(0, 1);
    (devices, effects)
}

#[test]
fn drives_232_apple_usb_disk_powers_off_after_both_volumes() {
    let (mut devices, effects) = ejecting();
    assert!(
        effects
            .iter()
            .any(|e| matches!(e, Effect::Quiesce(p) if p == "/run/media/root/FleaHFS")),
        "{effects:?}"
    );
    assert!(
        starts(
            &effects,
            Proc::Unmount,
            &["gio", "mount", "-u", "/run/media/root/EFI"]
        ),
        "the hidden ESP leaves first: {effects:?}"
    );
    let effects = devices.unmount_exited(&Outcome::code(0), 2);
    assert!(
        starts(
            &effects,
            Proc::Unmount,
            &["gio", "mount", "-u", "/run/media/root/FleaHFS"]
        ),
        "{effects:?}"
    );
    let effects = devices.unmount_exited(&Outcome::code(0), 3);
    assert!(
        starts(&effects, Proc::Eject, &["gio", "mount", "-t", "/dev/sdb"]),
        "power-off, so nothing can mount it again: {effects:?}"
    );
}

#[test]
fn drives_232_apple_usb_disk_held_by_a_reader_says_busy() {
    let (mut devices, _) = ejecting();
    devices.unmount_exited(&Outcome::code(0), 2);
    let effects = devices.unmount_exited(
        &Outcome {
            code: 2,
            stderr: BUSY.into(),
            ..Outcome::default()
        },
        3,
    );
    let said = effects.iter().find_map(|effect| match effect {
        Effect::Operation { headline, detail } => {
            Some((headline.as_ref().map(|n| n.key), detail.as_str()))
        }
        _ => None,
    });
    assert_eq!(
        said,
        Some((
            Some("device.busy"),
            "One or more programs are preventing the unmount operation."
        )),
        "{effects:?}"
    );
    assert!(
        !effects
            .iter()
            .any(|e| matches!(e, Effect::Start(Proc::Eject, _))),
        "a refused leg never powers the disk off"
    );
}
