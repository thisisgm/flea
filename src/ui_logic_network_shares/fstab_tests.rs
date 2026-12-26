//! /run/media shares and fstab automounts: which rows show, under which name, without touching a path.
use super::rail::rebuild;
use crate::ui_logic_device_rail::menu::{rail_menu, MenuRow, RailAction};
use crate::ui_logic_device_rail::{eject, RailEntry};

const TRIGGER: &str = "40 1 0:33 / /mnt/nas rw,relatime - autofs systemd-1 rw,direct\n";

/// Each row as "path|label|mounted".
fn drawn(gio: &str, info: &str, fstab: &str) -> Vec<String> {
    rebuild(gio, &[], info, fstab)
        .iter()
        .map(|row| format!("{}|{}|{}", row.path, row.label, row.mounted))
        .collect()
}

fn only(info: &str, fstab: &str) -> RailEntry {
    let mut rows = rebuild("", &[], info, fstab);
    assert_eq!(rows.len(), 1, "{rows:?}");
    rows.remove(0)
}

#[test]
fn run_media_network_mounts_show_and_the_rest_of_run_stays_hidden() {
    for fstype in [
        "cifs",
        "smb2",
        "smb3",
        "smbfs",
        "nfs",
        "nfs4",
        "fuse.sshfs",
        "fuse.rclone",
    ] {
        let info = format!("30 1 0:41 / /run/media/alice/nas rw - {fstype} nas:/media rw\n");
        assert_eq!(
            drawn("", &info, ""),
            ["/run/media/alice/nas|nas|true"],
            "{fstype}"
        );
    }
    for path in [
        "/run/user/1000/gvfs",
        "/run/netns/x",
        "/run/lock/x",
        "/run/systemd/x",
        "/run/mediator/x",
        "/run/media",
        "/run",
        "/proc/x",
        "/sys/x",
        "/dev/x",
        "/dev",
        "/",
    ] {
        let info = format!("30 1 0:41 / {path} rw - nfs4 nas:/media rw\n");
        assert!(drawn("", &info, "").is_empty(), "{path}");
        let fstab = format!("nas:/media {path} nfs4 x-systemd.automount 0 0\n");
        assert!(drawn("", "", &fstab).is_empty(), "{path} from fstab");
    }
    let bridge = "30 1 0:41 / /run/media/alice/gvfs rw - fuse.gvfsd-fuse gvfsd-fuse rw\n";
    assert!(drawn("", bridge, "").is_empty());
}

#[test]
fn an_idle_automount_shows_unmounted_and_offers_open_alone() {
    let fstab = "# //old/share /mnt/old cifs x-systemd.automount 0 0\n\n\
//nas/media\t/mnt/nas/  cifs  noauto,x-systemd.automount,x-gvfs-name=My%20NAS 0 0\n";
    for info in [TRIGGER, ""] {
        let row = only(info, fstab);
        assert_eq!(
            (&*row.path, &*row.label, &*row.fstype),
            ("/mnt/nas", "My NAS", "cifs")
        );
        assert!(!row.mounted && !eject::releasable(&row));
        let actions: Vec<_> = rail_menu(&row).iter().filter_map(MenuRow::action).collect();
        assert_eq!(actions, [RailAction::Open], "no Unmount without a mount");
    }
}

#[test]
fn a_live_trigger_is_enough_but_plain_entries_and_bare_triggers_stay_hidden() {
    let plain = "nas:/media /mnt/nas nfs4 noauto,user 0 0\n";
    assert_eq!(drawn("", TRIGGER, plain), ["/mnt/nas|nas|false"]);
    assert!(
        drawn("", "", plain).is_empty(),
        "nothing would answer a click"
    );
    assert!(
        drawn("", TRIGGER, "").is_empty(),
        "autofs alone names no network share"
    );
    assert!(drawn("", TRIGGER, "nas:/media /mnt/nas2 nfs4 noauto 0 0\n").is_empty());
    assert_eq!(
        drawn("", "", "nas:/media /mnt/nas nfs4 noauto,x-gvfs-show 0 0\n"),
        ["/mnt/nas|nas|false"]
    );
}

#[test]
fn a_mounted_automount_is_one_row_that_keeps_its_fstab_name() {
    for (fstype, actual) in [("nfs", "nfs4"), ("cifs", "cifs")] {
        let fstab = format!("x /mnt/nas {fstype} x-systemd.automount,x-gvfs-name=Media 0 0\n");
        let share = format!("41 40 0:44 / /mnt/nas rw - {actual} //nas/media rw\n");
        for info in [format!("{TRIGGER}{share}"), format!("{share}{TRIGGER}")] {
            let row = only(&info, &fstab);
            assert_eq!(
                (&*row.label, &*row.fstype, row.mounted),
                ("Media", actual, true)
            );
            let actions: Vec<_> = rail_menu(&row).iter().filter_map(MenuRow::action).collect();
            assert_eq!(actions, [RailAction::Open, RailAction::Unmount]);
            let gio = "Mount(0): From GIO -> file:///mnt/nas\n";
            assert_eq!(drawn(gio, &info, &fstab), ["/mnt/nas|From GIO|true"]);
        }
    }
}

#[test]
fn x_gvfs_hide_hides_the_share_idle_mounted_or_beside_show() {
    let mounted = format!("{TRIGGER}41 40 0:44 / /mnt/nas rw - cifs //nas/media rw\n");
    let child = format!("{mounted}42 41 0:45 / /mnt/nas/sub rw - cifs //nas/media/sub rw\n");
    for options in [
        "x-systemd.automount,x-gvfs-hide",
        "x-gvfs-hide,x-gvfs-show",
        "x-gvfs-show,comment=x-gvfs-hide",
    ] {
        let fstab = format!("//nas/media /mnt/nas cifs {options} 0 0\n");
        for info in ["", TRIGGER, &mounted, &child] {
            assert!(drawn("", info, &fstab).is_empty(), "{options}: {info}");
        }
    }
}

#[test]
fn names_decode_and_unusable_ones_fall_back_to_the_folder() {
    for (value, label) in [
        ("My%20NAS", "My NAS"),
        ("caf%C3%A9", "café"),
        ("My\\040NAS", "My NAS"),
        ("a%2Cb", "a,b"),
        ("50%", "50%"),
        ("", "nas"),
        ("%20", "nas"),
        ("a%0Ab", "nas"),
    ] {
        let fstab = format!("//nas/m /mnt/nas cifs x-systemd.automount,x-gvfs-name={value} 0 0\n");
        assert_eq!(only("", &fstab).label, label, "{value}");
    }
    let spaced = only(
        "",
        "//nas/m /run/media/alice/My\\040NAS cifs x-systemd.automount 0 0\n",
    );
    assert_eq!(
        (&*spaced.path, &*spaced.label),
        ("/run/media/alice/My NAS", "My NAS")
    );
}

#[test]
fn local_malformed_and_occupied_entries_name_no_idle_share() {
    for line in [
        "/dev/sda1 /mnt/disk ext4 x-systemd.automount 0 0",
        "/dev/sda2 none swap sw,x-gvfs-show 0 0",
        "gvfs /mnt/bridge fuse.gvfsd-fuse x-gvfs-show 0 0",
        "//nas/m relative cifs x-systemd.automount 0 0",
        "//nas/m /mnt/../run/lock cifs x-systemd.automount 0 0",
        "//nas/m /mnt/nas cifs",
        "//nas/m /mnt/nas",
        "//nas/m",
    ] {
        assert!(drawn("", "", line).is_empty(), "{line}");
    }
    let fstab = "//nas/m /mnt/nas cifs x-systemd.automount,x-gvfs-name=First 0 0\n\
nas:/m /mnt/nas nfs4 x-systemd.automount,x-gvfs-name=Second 0 0\n";
    assert_eq!(drawn("", "", fstab), ["/mnt/nas|First|false"]);
    let local = "41 1 8:1 / /mnt/nas rw - ext4 /dev/sda1 rw\n";
    assert!(
        drawn("", local, fstab).is_empty(),
        "a disk mounted there is not the share"
    );
}

#[test]
fn a_mount_helper_type_is_the_share_mountinfo_reports_as_fuse() {
    for helper in ["sshfs", "rclone", "glusterfs", "s3fs", "curlftpfs"] {
        let fuse = format!("fuse.{helper}");
        let live = format!("{TRIGGER}41 40 0:44 / /mnt/nas rw - {fuse} gm@nas:/m rw\n");
        for named in [helper, &fuse] {
            let fstab = |options: &str| format!("gm@nas:/m /mnt/nas {named} {options} 0 0\n");
            let shown = fstab("noauto,x-systemd.automount,x-gvfs-name=Media");
            for (info, mounted) in [("", false), (TRIGGER, false), (&live, true)] {
                let row = only(info, &shown);
                assert_eq!(
                    (&*row.path, &*row.label, &*row.fstype, row.mounted),
                    ("/mnt/nas", "Media", &*fuse, mounted),
                    "{named}: {info}"
                );
                let hidden = fstab("x-systemd.automount,x-gvfs-hide");
                assert!(drawn("", info, &hidden).is_empty(), "{named}: {info}");
            }
            assert_eq!(drawn("", TRIGGER, &fstab("noauto")), ["/mnt/nas|nas|false"]);
        }
    }
    for local in ["gvfsd-fuse", "mergerfs", "portal", "fuse"] {
        let fstab = format!("x /mnt/nas {local} x-systemd.automount 0 0\n");
        assert!(drawn("", TRIGGER, &fstab).is_empty(), "{local}");
    }
}

#[test]
fn a_separate_mount_of_the_same_source_keeps_its_own_row() {
    let entry =
        |option: &str| format!("//nas/media /mnt/nas cifs x-systemd.automount,{option} 0 0\n");
    let (named, hidden) = (entry("x-gvfs-name=Media"), entry("x-gvfs-hide"));
    // Sample: "/srv/nas" shares only its folder name, and "/data/xmnt/nas" only part of a parent's.
    for (path, label) in [
        ("/srv/manual", "manual"),
        ("/srv/nas", "nas"),
        ("/nas", "nas"),
        ("/data/xmnt/nas", "nas"),
        ("/mnt/nas/deep", "deep"),
    ] {
        let live = format!("41 1 0:44 / {path} rw - cifs //nas/media rw\n");
        let row = format!("{path}|{label}|true");
        assert_eq!(drawn("", &live, &named), [&*row, "/mnt/nas|Media|false"]);
        assert_eq!(drawn("", &live, &hidden), [&*row], "hiding /mnt/nas alone");
    }
    // A trigger names a renamed parent only where the folder itself keeps its name.
    let manual = "40 1 0:33 / /srv/manual rw - autofs systemd-1 rw\n\
41 40 0:44 / /srv/manual rw - cifs //nas/media rw\n";
    assert_eq!(
        drawn("", manual, &named),
        ["/srv/manual|manual|true", "/mnt/nas|Media|false"]
    );
}

#[test]
fn a_relocated_mountpoint_is_still_its_fstab_entry() {
    // Whether each share sits on a live trigger; only a renamed parent needs one to be recognized.
    for (path, live, trigger) in [
        ("/home/u/nas", "/var/home/u/nas", false),
        ("/mnt/nas", "/var/mnt/nas", false),
        ("/mnt/nas/", "/var/mnt/nas", false),
        ("/media/nas", "/run/media/nas", false),
        ("/var/mnt/nas", "/mnt/nas", false),
        ("/mnt/nas", "/data/mounts/nas", true),
    ] {
        let mut info = format!("41 40 0:44 / {live} rw - cifs //nas/media rw\n");
        if trigger {
            info += &format!("40 1 0:33 / {live} rw - autofs systemd-1 rw\n");
        }
        let fstab =
            |option: &str| format!("//nas/media {path} cifs x-systemd.automount,{option} 0 0\n");
        assert_eq!(
            drawn("", &info, &fstab("x-gvfs-name=Media")),
            [format!("{live}|Media|true")],
            "{path}"
        );
        assert!(drawn("", &info, &fstab("x-gvfs-hide")).is_empty(), "{path}");
    }
}

// Fedora Atomic links /home to /var/home, and systemd mounts at the resolved path.
#[test]
fn a_share_below_a_linked_folder_is_its_fstab_entry_once_mounted() {
    for (source, named, actual) in [
        ("//nas/media", "cifs", "cifs"),
        ("//nas/media/", "smb3", "cifs"),
        ("//nas/my\\040media", "cifs", "cifs"),
        ("nas:/media", "nfs", "nfs4"),
        ("gm@nas:/m", "sshfs", "fuse.sshfs"),
    ] {
        let kernel = source.trim_end_matches('/');
        let info = format!(
            "40 1 0:33 / /var/home/u/nas rw - autofs systemd-1 rw\n\
41 40 0:44 / /var/home/u/nas rw - {actual} {kernel} rw\n"
        );
        let fstab = |options: &str| format!("{source} /home/u/nas {named} {options} 0 0\n");
        let row = only(&info, &fstab("x-systemd.automount,x-gvfs-name=Media"));
        assert_eq!(
            (&*row.path, &*row.label, &*row.fstype, row.mounted),
            ("/var/home/u/nas", "Media", actual, true)
        );
        let actions: Vec<_> = rail_menu(&row).iter().filter_map(MenuRow::action).collect();
        assert_eq!(actions, [RailAction::Open, RailAction::Unmount]);
        let hidden = fstab("x-systemd.automount,x-gvfs-hide");
        assert!(drawn("", &info, &hidden).is_empty(), "{source}");
    }
}

#[test]
fn a_mount_elsewhere_is_taken_only_by_the_entry_it_belongs_to() {
    let at = |path: &str, tail: &str| format!("41 1 0:44 / {path} rw - {tail} rw\n");
    let entry = |source: &str, path: &str, name: &str| {
        format!("{source} {path} cifs x-systemd.automount,x-gvfs-name={name} 0 0\n")
    };
    let nas = entry("//nas/m", "/home/u/nas", "Media");
    let idle = "/home/u/nas|Media|false";
    for (path, tail) in [
        ("/var/home/u/nas", "cifs //nas/other"),
        ("/var/home/u/nas", "nfs4 //nas/m"),
    ] {
        let live = format!("{path}|nas|true");
        assert_eq!(drawn("", &at(path, tail), &nas), [&*live, idle], "{tail}");
    }
    let bind = "41 1 0:44 /sub /srv/sub rw - cifs //nas/m rw\n";
    assert_eq!(drawn("", bind, &nas), ["/srv/sub|sub|true", idle]);

    // Another entry names the live path, so this one is still idle.
    let both = format!("{nas}{}", entry("//nas/m", "/var/home/u/nas", "Direct"));
    let live = at("/var/home/u/nas", "cifs //nas/m");
    assert_eq!(
        drawn("", &live, &both),
        ["/var/home/u/nas|Direct|true", idle]
    );

    // An entry with a trigger or a share at its own path is no link, so a second mount of its source is its own row.
    let trigger = "40 1 0:33 / /home/u/nas rw - autofs systemd-1 rw\n";
    let second = at("/srv/nas", "cifs //nas/m");
    assert_eq!(
        drawn("", &format!("{trigger}{second}"), &nas),
        ["/srv/nas|nas|true", idle]
    );
    let first = "42 1 0:45 / /home/u/nas rw - cifs //nas/m rw\n";
    assert_eq!(
        drawn("", &format!("{second}{first}"), &nas),
        ["/srv/nas|nas|true", "/home/u/nas|Media|true"]
    );

    // One source on two linked folders pairs each mount with the path that ends like it.
    let two = format!(
        "{}{}",
        entry("//nas/m", "/home/u/a", "A"),
        entry("//nas/m", "/home/u/b", "B")
    );
    let b = at("/var/home/u/b", "cifs //nas/m");
    assert_eq!(
        drawn("", &b, &two),
        ["/var/home/u/b|B|true", "/home/u/a|A|false"]
    );
    let a = "42 1 0:45 / /var/home/u/a rw - cifs //nas/m rw\n";
    assert_eq!(
        drawn("", &format!("{b}{a}"), &two),
        ["/var/home/u/b|B|true", "/var/home/u/a|A|true"]
    );

    // A CIFS child mounted under its share has no row of its own, so it cannot stand in for an idle one.
    let tree = "41 1 0:44 / /mnt/nas rw - cifs //nas/m rw\n\
42 41 0:45 / /mnt/nas/sub rw - cifs //nas/m/sub rw\n";
    assert_eq!(
        drawn("", tree, &entry("//nas/m/sub", "/srv/sub", "Sub")),
        ["/mnt/nas|nas|true", "/srv/sub|Sub|false"]
    );
}
