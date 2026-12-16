use super::devices::{Devices, Effect, LIST_TIMEOUT_MS};
use super::process::Outcome;
use super::unlock::{Card, Effect as CardEffect, Part, Phase, Proc};
use flea::ui_logic_device_rail::{unlock::mount_note, Note};

const LOCKED: &str = r#"{"blockdevices":[{"name":"nvme1n1p3","path":"/dev/nvme1n1p3","type":"part","fstype":"BitLocker","label":"Backup","size":500000000000,"mountpoints":[null]}]}"#;

#[test]
fn bitlocker_rail_activation_requests_unlock_instead_of_gio_mount() {
    for show_unmounted in [false, true] {
        let mut devices = Devices::new("fixture");
        devices.show_unmounted = show_unmounted;
        devices.poll(0);
        devices.list_exited(&Outcome {
            code: 0,
            stdout: LOCKED.into(),
            stderr: String::new(),
        });
        assert_eq!(devices.entries.len(), 1);
        assert!(matches!(
            &devices.activate(0)[..],
            [Effect::UnlockRequested { device, label, size: 500_000_000_000, fstype }]
                if device == "/dev/nvme1n1p3" && label == "Backup" && fstype == "BitLocker"
        ));
    }
}

const DEVICE: &str = "/dev/nvme1n1p3";
const MAPPED: &str = "/dev/dm-7";

fn answer(stdout: &str) -> Outcome {
    Outcome {
        stdout: stdout.into(),
        ..Outcome::default()
    }
}

fn mounting(crypto: &str) -> Card {
    let mut card = Card::new();
    card.open_for(DEVICE, "Backup", 500_000_000_000, crypto, "");
    card.type_text("fixture passphrase");
    card.submit(0);
    card.started(Proc::Unlock);
    let effects = card.exited(
        Proc::Unlock,
        &answer("Unlocked /dev/nvme1n1p3 as /dev/dm-7.\n"),
        1,
    );
    assert!(matches!(
        &effects[..],
        [CardEffect::Start(Proc::Mount, job)]
            if job.argv == ["udisksctl", "mount", "--block-device", MAPPED]
    ));
    card
}

fn detect_after_refusal(card: &mut Card) {
    let effects = card.exited(Proc::Mount, &Outcome::code(1), 2);
    assert!(
        matches!(
            &effects[..],
            [CardEffect::Start(Proc::Mount, job)]
                if job.argv == ["lsblk", "--nodeps", "--noheadings", "--output", "FSTYPE", "--", MAPPED]
        ),
        "{effects:?}"
    );
}

fn retry_read_only(card: &mut Card) {
    let effects = card.exited(Proc::Mount, &answer("NTFS\n"), 3);
    assert!(
        matches!(
            &effects[..],
            [CardEffect::Start(Proc::Mount, job)]
                if job.argv == ["udisksctl", "mount", "--block-device", MAPPED, "--filesystem-type", "ntfs", "--options", "ro"]
        ),
        "{effects:?}"
    );
}

fn assert_relock(effects: &[CardEffect]) {
    assert!(
        matches!(
            effects,
            [CardEffect::Start(Proc::Lock, job)]
                if job.argv == ["udisksctl", "lock", "--block-device", DEVICE]
        ),
        "{effects:?}"
    );
}

fn assert_mount_note(card: &mut Card, now: u64) {
    card.exited(Proc::Lock, &Outcome::code(0), now);
    assert!(card.opened && !card.field.error);
    assert_eq!(card.phase, Phase::Typing);
    assert_eq!(card.focus, Some(Part::Field));
    assert!(!card.field.masked() && !card.unlock_available());
    assert!(card.submit(now + 1).is_empty());
    assert_eq!(card.note, Some((mount_note("Backup"), true)));
}

fn assert_ntfs_retry_opens(crypto: &str) {
    let mut card = mounting(crypto);
    assert_eq!(card.crypto, crypto);
    detect_after_refusal(&mut card);
    retry_read_only(&mut card);
    let effects = card.exited(
        Proc::Mount,
        &answer("Mounted /dev/dm-7 at /run/media/gm/Backup.\n"),
        4,
    );
    assert!(matches!(
        &effects[..],
        [CardEffect::Closed, CardEffect::Unlocked { path, note, .. }]
            if path == "/run/media/gm/Backup" && *note == Note::new("feedback.os.read_only", &[])
    ));
}

#[test]
fn bitlocker_unlock_mounts_the_returned_cleartext_device() {
    mounting("BitLocker");
}

#[test]
fn bitlocker_ntfs_refusal_retries_once_read_only() {
    assert_ntfs_retry_opens("BitLocker");
}

#[test]
fn early_typed_luks_card_retries_ntfs_read_only() {
    assert_ntfs_retry_opens("LUKS");
}

#[test]
fn non_ntfs_cleartext_relocks_without_a_mount_retry() {
    for fstype in ["ext4\n", "btrfs\n", "xfs\n", "\n", "ntfs\next4\n"] {
        let mut card = mounting("LUKS");
        detect_after_refusal(&mut card);
        assert_relock(&card.exited(Proc::Mount, &answer(fstype), 3));
        assert_mount_note(&mut card, 4);
    }
}

#[test]
fn both_ntfs_mounts_refused_relock_with_an_unmarked_field() {
    let mut card = mounting("BitLocker");
    detect_after_refusal(&mut card);
    retry_read_only(&mut card);
    assert_relock(&card.exited(Proc::Mount, &Outcome::code(1), 4));
    assert_mount_note(&mut card, 5);
}

#[test]
fn expired_filesystem_probe_never_retries_a_late_ntfs_answer() {
    let mut card = mounting("BitLocker");
    detect_after_refusal(&mut card);
    let expires = 2 + LIST_TIMEOUT_MS;
    assert!(card.tick(expires - 1).is_empty());
    assert!(matches!(
        &card.tick(expires)[..],
        [CardEffect::Kill(Proc::Mount)]
    ));
    assert_relock(&card.exited(Proc::Mount, &answer("ntfs\n"), expires));
    assert_mount_note(&mut card, expires + 1);
}

#[test]
fn cancelling_during_filesystem_probe_relocks_without_retrying() {
    let mut card = mounting("BitLocker");
    detect_after_refusal(&mut card);
    assert!(matches!(
        &card.close()[..],
        [CardEffect::Kill(Proc::Mount), CardEffect::Closed]
    ));
    assert_relock(&card.exited(Proc::Mount, &answer("ntfs\n"), 3));
    assert!(card.exited(Proc::Lock, &Outcome::code(0), 4).is_empty());
    assert!(!card.opened);
}
