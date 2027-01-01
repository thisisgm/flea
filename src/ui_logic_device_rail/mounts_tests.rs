//! Port of tests/js/mounts.js, first half: gio listings, bookmarks, rail rows, keys, holding and polls.
use super::menu::{rail_menu, MenuRow};
use super::mounts::{non_file_bookmarks, normalize, parse_mounts};
use super::{DeviceOrigin, Group, Kind, RailEntry};

#[path = "mounts_keys_tests.rs"]
mod keys_tests;
#[path = "mounts_menu_tests.rs"]
mod menu_tests;

/// The action ids a rail entry's menu offers, separators skipped.
fn ids(entry: &RailEntry) -> Vec<&'static str> {
    rail_menu(entry)
        .iter()
        .filter_map(MenuRow::action)
        .map(|a| a.id())
        .collect()
}

/// The glyph of each action a rail entry's menu offers, separators skipped.
fn glyphs(entry: &RailEntry) -> Vec<&'static str> {
    rail_menu(entry)
        .iter()
        .filter_map(MenuRow::action)
        .map(|a| a.glyph())
        .collect()
}

#[test]
fn parse_mounts_reads_live_gio_output() {
    let live = concat!(
        "Drive(0): KBG40ZNS256G NVMe KIOXIA 256GB\n",
        "  Type: GProxyDrive (GProxyVolumeMonitorUDisks2)\n",
        "Mount(0): isos on 192.168.1.10 -> smb://192.168.1.10/isos/\n",
        "  Type: GDaemonMount\n",
    );
    let mounts = parse_mounts(live);
    assert_eq!(mounts.len(), 1, "a Drive() line is not a mount");
    assert_eq!(
        mounts[0].label, "isos",
        "the on-host suffix is stripped from the label"
    );
    assert_eq!(
        mounts[0].uri, "smb://192.168.1.10/isos/",
        "the target uri survives whole"
    );
}

#[test]
fn parse_mounts_ignores_text_without_mount_lines() {
    let drive_only = concat!(
        "Drive(0): KBG40ZNS256G NVMe KIOXIA 256GB\n",
        "  Type: GProxyDrive (GProxyVolumeMonitorUDisks2)\n",
    );
    assert_eq!(
        parse_mounts(drive_only).len(),
        0,
        "no Mount() line means no entries"
    );
    assert_eq!(
        parse_mounts("").len(),
        0,
        "empty gio output parses to nothing"
    );
    assert_eq!(
        parse_mounts("not gio output at all\n").len(),
        0,
        "garbage gio output parses to nothing"
    );
}

#[test]
fn parse_mounts_excludes_local_file_mounts() {
    let local = "Mount(1): 32GB USB Drive -> file:///run/media/gm/32GB%20USB%20Drive/\n";
    assert_eq!(parse_mounts(local).len(), 0, "a file:// mount is excluded");
}

#[test]
fn parse_mounts_reads_each_mount_line() {
    let multi = concat!(
        "Mount(0): isos on 192.168.1.10 -> smb://192.168.1.10/isos/\n",
        "Mount(1): data on 192.168.1.10 -> smb://192.168.1.10/data/\n",
    );
    let mounts = parse_mounts(multi);
    assert_eq!(mounts.len(), 2, "two Mount() lines parse to two entries");
    assert_eq!(
        mounts[1].label, "data",
        "the second entry's label is its own"
    );
}

#[test]
fn non_file_bookmarks_keeps_only_network_uris() {
    let marks = concat!(
        "file:///home/gm/Downloads Downloads\n",
        "file:///home/gm/Projects Projects\n",
        "file:///home/gm/Pictures Pictures\n",
        "file:///home/gm/Videos Videos\n",
        "smb://192.168.1.10/ NAS\n",
    );
    let b = non_file_bookmarks(marks);
    assert_eq!(b.len(), 1, "only the non-file bookmark survives");
    assert_eq!(
        b[0].uri, "smb://192.168.1.10/",
        "the uri is the bare server root"
    );
    assert_eq!(b[0].label, "NAS", "the trailing label wins");
    assert_eq!(
        non_file_bookmarks("").len(),
        0,
        "empty bookmarks parses to nothing"
    );
    assert_eq!(
        non_file_bookmarks("not a bookmarks file\n").len(),
        0,
        "garbage bookmarks parses to nothing"
    );
}

#[test]
fn non_file_bookmarks_label_falls_back_to_leaf_or_host() {
    let no_label = "smb://192.168.1.10/isos/\n";
    assert_eq!(
        non_file_bookmarks(no_label)[0].label,
        "isos",
        "a bookmark with no label falls back to the share leaf"
    );
    let bare_root = "smb://192.168.1.10/\n";
    assert_eq!(
        non_file_bookmarks(bare_root)[0].label,
        "192.168.1.10",
        "a bare server root with no label falls back to the host"
    );
}

#[test]
fn normalize_gives_one_canonical_uri_per_share() {
    assert_eq!(
        normalize("smb://h/data/"),
        "smb://h/data",
        "a share uri normalizes its trailing slash away"
    );
    assert_eq!(
        normalize("smb://h/data"),
        "smb://h/data",
        "a share uri with no trailing slash is already canonical"
    );
    assert_eq!(
        normalize("smb://h/data"),
        normalize("smb://h/data/"),
        "smb://h/data and smb://h/data/ cannot coexist as two rows"
    );
    assert_eq!(
        normalize("smb://h/"),
        "smb://h/",
        "a bare server root keeps its one trailing slash"
    );
    assert_eq!(
        normalize("smb://h"),
        "smb://h/",
        "a bare server root typed with no slash still canonicalizes to one"
    );
    assert_ne!(
        normalize("smb://h/data/"),
        normalize("smb://h/other/"),
        "two different shares stay distinct after normalizing"
    );
}

#[test]
fn rail_menu_offers_open_beside_releases_for_mounted_volume() {
    let volume = RailEntry {
        label: "128GB".into(),
        group: Group::Device,
        kind: Kind::Volume,
        device: "/dev/sda1".into(),
        mounted: true,
        removable: true,
        ..RailEntry::default()
    };
    assert_eq!(
        ids(&volume),
        vec!["open", "unmountVolume", "eject", "flashImage", "hideDevice"],
        "a mounted removable volume opens beside its releases and Hide"
    );
    assert_eq!(
        ids(&volume)[0],
        "open",
        "Open runs the row's own activation"
    );
    assert_eq!(
        glyphs(&volume)[0],
        "folder-open",
        "Open takes the listing menu's own mark"
    );
    assert_eq!(
        ids(&volume)[1],
        "unmountVolume",
        "the Unmount row carries the unmount action"
    );
    assert_eq!(
        glyphs(&volume)[1],
        "drive",
        "the Unmount row draws the drive mark"
    );
    assert_eq!(
        ids(&volume)[2],
        "eject",
        "the Eject row carries the eject action"
    );
    assert_eq!(
        glyphs(&volume)[2],
        "eject",
        "the Eject row draws the eject mark"
    );
    assert_eq!(
        ids(&volume)[4],
        "hideDevice",
        "the Hide row carries the hide action"
    );
    assert_eq!(
        glyphs(&volume)[4],
        "eye-off",
        "the Hide row draws the eye-off mark"
    );
    assert_eq!(
        rail_menu(&volume).len(),
        8,
        "a group change draws the listing menu's own separator"
    );
}

#[test]
fn rail_menu_offers_eject_for_mounted_loop_device() {
    // A loop device is never removable at the kernel level, yet still offers Eject.
    let loop_row = RailEntry {
        label: "OMARCHY_202608".into(),
        group: Group::Device,
        kind: Kind::Volume,
        device: "/dev/loop0p1".into(),
        mounted: true,
        origin: DeviceOrigin::Loop,
        ..RailEntry::default()
    };
    assert_eq!(
        ids(&loop_row),
        vec!["open", "unmountVolume", "eject", "hideDevice"],
        "a mounted loop device opens beside its releases and Hide despite removable being false"
    );
    assert_eq!(
        ids(&loop_row)[2],
        "eject",
        "the loop row's Eject carries the eject action"
    );
}

#[test]
fn rail_menu_offers_share_rows_and_their_marks() {
    let share = RailEntry {
        label: "isos".into(),
        group: Group::Network,
        kind: Kind::Share,
        uri: "smb://example.com/isos/".into(),
        mounted: true,
        ..RailEntry::default()
    };
    assert_eq!(
        ids(&share),
        vec!["open", "unmount", "rename", "editPlace", "remove"],
        "a mounted network share opens beside its release"
    );
    assert_eq!(
        ids(&share),
        vec!["open", "unmount", "rename", "editPlace", "remove"],
        "its Open is the listing menu's own row too"
    );
    assert_eq!(
        glyphs(&share),
        vec!["folder-open", "drive", "rename", "sliders", "minus"],
        "Mount and Unmount share the drive mark, Eject keeps its own"
    );
}
