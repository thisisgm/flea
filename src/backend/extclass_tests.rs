// Link-walk bound tests for resolved_in: the file's own module holds the walk, this one pins its bound.
use super::*;

// A loop (a -> b -> a) and a 45-link chain past the bound of 40 answer the raw path, never hang.
#[test]
fn a_symlink_loop_and_a_chain_past_the_hop_bound_answer_the_raw_path() {
    let d = crate::backend::testdir::TestDir::new("extclass-loop");
    let local = "1 0 0:30 / / rw - ext4 /dev/a rw\n";
    let (a, b) = (d.join("a"), d.join("b"));
    std::os::unix::fs::symlink("b", &a).unwrap();
    std::os::unix::fs::symlink("a", &b).unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let probe = a.clone();
    std::thread::spawn(move || tx.send(resolved_in(&probe, local)).unwrap());
    let looped = rx
        .recv_timeout(std::time::Duration::from_secs(10))
        .expect("a symlink loop answers, never hangs");
    assert_eq!(looped, a, "a loop answers the raw path past the hop bound");
    let target = d.dir("real");
    let mut next = target;
    for i in 0..45 {
        let link = d.join(&format!("c{i:03}"));
        std::os::unix::fs::symlink(&next, &link).unwrap();
        next = link;
    }
    assert_eq!(
        resolved_in(&next, local),
        next,
        "a chain past the bound answers the raw path"
    );
}

// Links inside the kernel's own 40-link limit: resolved_in counts its hops itself, so 40 resolve and a 41st answers the raw path.
#[test]
fn the_hop_bound_is_forty_links_exactly() {
    let d = crate::backend::testdir::TestDir::new("extclass-bound");
    let local = "1 0 0:30 / / rw - ext4 /dev/a rw\n";
    let real = d.dir("real");
    let mut chains = Vec::new();
    for len in [40, 41] {
        let mut next = real.clone();
        for i in 0..len {
            let link = d.join(&format!("l{len}-{i:03}"));
            std::os::unix::fs::symlink(&next, &link).unwrap();
            next = link;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let probe = next.clone();
        std::thread::spawn(move || tx.send(resolved_in(&probe, local)).unwrap());
        chains.push((
            next,
            rx.recv_timeout(std::time::Duration::from_secs(10))
                .expect("a long chain answers, never hangs"),
        ));
    }
    assert_eq!(chains[0].1, real, "a 40-link chain resolves to its target");
    assert_eq!(
        chains[1].1, chains[1].0,
        "a 41-link chain answers the raw path"
    );
}

#[test]
fn network_magics_are_the_five_this_tree_mounts() {
    for magic in [0x6969, 0xFF534D42, 0xFE534D42, 0x01021997, 0x00C36400] {
        assert!(
            magic_is_network(magic),
            "0x{:x} is a network filesystem",
            magic
        );
    }
    for magic in [0xEF53, 0x9123683E, 0x2011BAB0, 0x01021994, 0x65735546] {
        assert!(
            !magic_is_network(magic),
            "0x{:x} is local or decided elsewhere",
            magic
        );
    }
}

#[test]
fn only_network_and_phone_refuse_a_folder_size() {
    assert!(refuses_folder_sizes("network") && refuses_folder_sizes("phone"));
    assert!(
        !refuses_folder_sizes("usb") && !refuses_folder_sizes(""),
        "a local or removable disk still sizes"
    );
}

#[test]
fn a_gvfs_phone_scheme_is_a_phone_and_any_other_gvfs_path_is_network() {
    for path in [
        "/run/user/1000/gvfs/mtp:host=SAMSUNG/DCIM",
        "/run/user/1000/gvfs/gphoto2:host=usb%3A001%2C014/store",
        "/run/user/1000/gvfs/afc:host=abc/Documents",
    ] {
        assert_eq!(
            gvfs_class(Path::new(path)),
            Some("phone"),
            "{} is a phone",
            path
        );
    }
    for path in [
        "/run/user/1000/gvfs/smb-share:server=nas,share=media",
        "/run/user/1000/gvfs/sftp:host=nas/home/tom",
        "/run/user/1000/gvfs/dav:host=slot,ssl=true/notes.txt",
        "/run/user/1000/gvfs/",
    ] {
        assert_eq!(
            gvfs_class(Path::new(path)),
            Some("network"),
            "{} is network",
            path
        );
    }
    for path in [
        "/home/gm",
        "/run/user/1000/doc/x",
        "/tmp/gvfs/mtp:host=X",
        "/run/user/1000/gvfs",
    ] {
        assert_eq!(
            gvfs_class(Path::new(path)),
            None,
            "{} is not a gvfs share",
            path
        );
    }
}

#[test]
fn the_decision_prefers_phone_then_network_then_usb_then_local() {
    assert_eq!(
        classify_parts(
            Path::new("/media/nas"),
            Some("cifs"),
            Some(0xFF534D42),
            false
        ),
        "network"
    );
    assert_eq!(
        classify_parts(Path::new("/media/nas"), None, Some(0xFE534D42), false),
        "network"
    );
    assert_eq!(
        classify_parts(
            Path::new("/run/user/1000/gvfs/mtp:host=X"),
            Some("ext4"),
            Some(0xEF53),
            true
        ),
        "phone"
    );
    assert_eq!(
        classify_parts(
            Path::new("/run/user/1000/gvfs/smb-share:server=n"),
            None,
            None,
            false
        ),
        "network"
    );
    assert_eq!(
        classify_parts(Path::new("/media/stick"), Some("vfat"), Some(0x4D44), true),
        "usb"
    );
    assert_eq!(
        classify_parts(Path::new("/home/gm"), Some("ext4"), Some(0xEF53), false),
        ""
    );
    assert_eq!(classify_parts(Path::new("/home/gm"), None, None, false), "");
}

#[test]
fn a_gvfs_root_is_the_share_directory_whatever_the_depth() {
    let share = Path::new("/run/user/1000/gvfs/smb-share:server=nas,share=media");
    assert_eq!(
        gvfs_root(&share.join("photos/2026")).as_deref(),
        Some(share)
    );
    assert_eq!(
        gvfs_root(share).as_deref(),
        Some(share),
        "the share itself is its own root"
    );
    assert_eq!(
        gvfs_root(Path::new("/run/user/1000/gvfs")),
        None,
        "the gvfs mount alone names no share"
    );
    assert_eq!(
        gvfs_root(Path::new("/home/gm/gvfs/x")),
        None,
        "a local folder named gvfs is not a share"
    );
}

#[test]
fn only_a_usb_bus_segment_or_a_removable_disk_is_usb() {
    assert!(link_is_usb(
        "../../devices/pci0000:00/0000:00:14.0/usb2/2-1/host0/block/sdb/sdb1"
    ));
    assert!(link_is_usb("../../devices/usb/1-1/block/sda/sda1"));
    assert!(!link_is_usb(
        "../../devices/pci0000:00/0000:00:1f.2/ata1/host0/block/sda/sda1"
    ));
    assert!(!link_is_usb("../../devices/virtual/block/dm-0"));
    assert!(is_usb(None, Some("1\n")));
    assert!(is_usb(None, Some("1")));
    assert!(!is_usb(None, Some("0\n")));
    assert!(!is_usb(None, None));
    assert!(is_usb(
        Some("../../devices/usb/x/block/sdb/sdb1"),
        Some("0")
    ));
}

#[test]
fn the_disk_is_the_name_below_block() {
    assert_eq!(
        disk_of_link("../../devices/pci/host0/block/sdb/sdb1"),
        Some("sdb")
    );
    assert_eq!(
        disk_of_link("../../devices/pci/host0/block/nvme0n1/nvme0n1p2"),
        Some("nvme0n1")
    );
    assert_eq!(
        disk_of_link("../../devices/virtual/block/dm-0"),
        Some("dm-0")
    );
    assert_eq!(disk_of_link("/no/block/here"), Some("here"));
    assert_eq!(disk_of_link("plain/path"), None);
    assert_eq!(disk_of_link("../../devices/pci/block/"), None);
}

#[test]
fn resolved_follows_a_symlink_and_keeps_a_gvfs_path_and_a_failure() {
    let d = crate::backend::testdir::TestDir::new("extclass-resolved");
    let target = d.dir("real");
    let link = d.path().join("link");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    let local = "1 0 0:30 / / rw - ext4 /dev/a rw\n";
    assert_eq!(
        resolved_in(&link, local),
        target,
        "a symlink answers its target"
    );
    assert_eq!(
        resolved_in(&d.join("never-existed"), local),
        d.join("never-existed"),
        "a failure keeps today's path"
    );
}

#[test]
fn a_symlink_into_a_network_mount_classifies_by_its_target() {
    let d = crate::backend::testdir::TestDir::new("extclass-link");
    let target = d.dir("real");
    let link = d.path().join("link");
    std::os::unix::fs::symlink(&target, &link).unwrap();
    let body = format!(
        "1 0 0:30 / / rw - ext4 /dev/a rw\n30 1 0:9 / {} rw - cifs //nas/media rw\n",
        target.display()
    );
    assert_eq!(
        classify_in(&link, &body),
        "network",
        "a symlink into a cifs mount is network, not local"
    );
    let plain = "1 0 0:30 / / rw - ext4 /dev/a rw\n".to_string();
    assert_eq!(
        classify_in(&link, &plain),
        "",
        "the same link stays local when its target is local"
    );
}

// A link into a share is followed no further than the share's edge: no readlink lands inside it, even when the target is gone.
#[test]
fn a_link_into_a_share_classifies_network_with_no_syscall_inside_the_share() {
    test_reset_link_reads();
    let d = crate::backend::testdir::TestDir::new("extclass-link-wedge");
    let share = d.dir("share").canonicalize().unwrap();
    let (link, gone) = (d.path().join("link"), d.path().join("gone"));
    std::os::unix::fs::symlink(&share, &link).unwrap();
    std::os::unix::fs::symlink(share.join("missing").join("deep"), &gone).unwrap();
    let body = format!(
        "1 0 0:30 / / rw - ext4 /dev/a rw\n30 1 0:9 / {} rw - cifs //nas/media rw\n",
        share.display()
    );
    assert_eq!(
        classify_in(&link.join("sub"), &body),
        "network",
        "a link into a share is network"
    );
    assert_eq!(
        classify_in(&gone, &body),
        "network",
        "a link to a path the share cannot show is network too"
    );
    let reads = test_link_reads();
    assert!(
        reads.contains(&link) && reads.contains(&gone),
        "the links themselves are read, so the hook sees the walk: {:?}",
        reads
    );
    assert!(
        reads.iter().all(|p| !p.starts_with(&share)),
        "no syscall reaches the share: {:?}",
        reads
    );
    test_reset_link_reads();
}

#[test]
fn a_network_entry_classifies_without_a_statfs() {
    crate::backend::fsinfo::test_reset_statfs();
    let entry = MountEntry {
        mount: PathBuf::from("/media/nas"),
        fstype: "smb3".to_string(),
        majmin: "0:27".to_string(),
        source: "//nas/media".to_string(),
    };
    assert_eq!(
        classify_entry(Path::new("/media/nas/photos"), Some(&entry)),
        "network"
    );
    assert_eq!(
        crate::backend::fsinfo::statfs_calls(),
        0,
        "classify_entry itself decides on the fstype"
    );
}

// Quick Look reads a Markdown file ahead and inline only on class "": every kernel and FUSE share below must not get it.
#[test]
fn kernel_cifs_nfs_and_fuse_shares_take_the_network_class_that_keeps_quick_look_from_reading_them()
{
    let body = "1 0 0:30 / / rw - ext4 /dev/a rw\n\
        31 1 0:27 / /mnt/cifs rw - cifs //nas/media rw\n\
        32 1 0:28 / /mnt/nfs rw - nfs4 nas:/export rw\n\
        33 1 0:29 / /mnt/smb rw - smb3 //nas/media rw\n\
        34 1 0:40 / /mnt/sshfs rw - fuse.sshfs me@nas:/ rw\n\
        35 1 0:41 / /mnt/rclone rw - fuse.rclone remote: rw\n\
        36 1 0:42 / /mnt/s3 rw - fuse.s3fs bucket rw\n\
        37 1 0:43 / /mnt/local-fuse rw - fuse.mergerfs a:b rw\n";
    for mount in ["cifs", "nfs", "smb", "sshfs", "rclone", "s3"] {
        let path = format!("/mnt/{}/notes/README.md", mount);
        assert_eq!(
            classify_in(Path::new(&path), body),
            "network",
            "{} reaches the class Quick Look refuses",
            mount
        );
    }
    assert_eq!(
        classify_in(Path::new("/mnt/local-fuse/README.md"), body),
        "",
        "an unlisted FUSE type is local, as netfs.rs pins"
    );
}

#[test]
fn a_network_fstype_classifies_without_a_statfs() {
    crate::backend::fsinfo::test_reset_statfs();
    let body = "31 23 0:27 / /media/nas rw - cifs //nas/media rw\n";
    assert_eq!(classify_in(Path::new("/media/nas/photos"), body), "network");
    assert_eq!(
        crate::backend::fsinfo::statfs_calls(),
        0,
        "fstype already decided; no statfs for nothing"
    );
}
