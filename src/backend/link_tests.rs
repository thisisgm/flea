//! Paste as links: what each kind says, and what refuses one.
use super::*;
use crate::backend::testdir::TestDir;

#[test]
fn fat_link_failures_name_the_missing_capability() {
    // Sample magics: vfat and exfat hold no links, ext4 and unknown do.
    assert_eq!(
        no_links_sentence(Some(0x4D44)),
        Some("this drive cannot hold links")
    );
    assert_eq!(
        no_links_sentence(Some(0x2011BAB0)),
        Some("this drive cannot hold links")
    );
    assert_eq!(no_links_sentence(Some(0xEF53)), None);
    assert_eq!(no_links_sentence(None), None);
}

#[test]
fn a_hard_link_across_drives_names_both_drives() {
    assert_eq!(
        cross_drive_sentence("ext4", "vfat"),
        "a hard link cannot cross drives (ext4 to vfat)"
    );
}

#[test]
fn relative_link_points_inside_dest() {
    let d = TestDir::new("link-relative");
    d.dir("src");
    let src = d.file("src/a.txt", "a");
    let dest = d.dir("dest");
    let at = dest_path(&dest, &src).expect("a name is always joined");
    assert_eq!(at, dest.join("a.txt"));
    place(&LinkKind::Relative, &src, &at, None).expect("a fresh name links");
    assert_eq!(std::fs::read_to_string(&at).unwrap(), "a");
    assert_eq!(
        std::fs::read_link(&at).unwrap(),
        relative_target(&dest, &src)
    );
}

#[test]
fn an_existing_name_is_refused_and_kept() {
    let d = TestDir::new("link-existing");
    d.dir("src");
    let src = d.file("src/a.txt", "a");
    let dest = d.dir("dest");
    let at = dest_path(&dest, &src).unwrap();
    std::fs::write(&at, "someone else").unwrap();
    assert!(place(&LinkKind::Relative, &src, &at, None).is_err());
    assert_eq!(std::fs::read_to_string(&at).unwrap(), "someone else");
}

#[test]
fn a_hard_link_to_a_directory_is_refused() {
    let d = TestDir::new("link-hard-dir");
    let src = d.dir("src");
    let dest = d.dir("dest");
    let at = dest_path(&dest, &src).unwrap();
    assert_eq!(
        place(&LinkKind::Hard, &src, &at, None)
            .unwrap_err()
            .error
            .msg,
        "a hard link cannot point to a folder"
    );
    assert!(!at.exists() && std::fs::symlink_metadata(&at).is_err());
}

#[test]
fn shared_parser_keeps_optional_fields_and_non_ascii_mountpoints() {
    // Sample mountinfo: one optional field plus a UTF-8 mountpoint escaped as octal bytes.
    let body = "1 0 8:1 / / rw - ext4 /dev/a rw\n\
                2 1 8:17 / /caf\\303\\251 rw shared:2 - vfat /dev/b rw\n";
    assert_eq!(fs_name_in(Path::new("/café/photo.jpg"), body), "vfat");
    assert_eq!(fs_name_in(Path::new("/elsewhere"), body), "ext4");
    assert_eq!(fs_name_in(Path::new("/nowhere"), "junk\n"), "unknown");
}

#[test]
fn an_absolute_link_points_at_the_source_path() {
    let d = TestDir::new("link-absolute");
    d.dir("src");
    let src = d.file("src/a.txt", "a");
    let dest = d.dir("dest");
    let at = dest_path(&dest, &src).unwrap();
    place(&LinkKind::Absolute, &src, &at, None).expect("a fresh name links");
    assert_eq!(std::fs::read_link(&at).unwrap(), src);
    assert_eq!(std::fs::read_to_string(&at).unwrap(), "a");
}

#[test]
fn a_relative_link_into_a_symlinked_folder_resolves() {
    let d = TestDir::new("link-symdir");
    d.dir("docs");
    let src = d.file("docs/a.txt", "a");
    d.dir("mnt");
    let real = d.dir("mnt/pics");
    let alias = d.join("pics");
    std::os::unix::fs::symlink(&real, &alias).unwrap();
    let at = dest_path(&alias, &src).unwrap();
    place(&LinkKind::Relative, &src, &at, None).expect("a fresh name links");
    assert_eq!(
        std::fs::read_to_string(&at).unwrap(),
        "a",
        "reported ok but the link dangles: {:?}",
        std::fs::read_link(&at)
    );
}

#[test]
fn a_relative_link_to_a_symlink_names_the_symlink() {
    let d = TestDir::new("link-rel-symleaf");
    d.dir("src");
    let target = d.file("src/v2.txt", "two");
    let leaf = d.join("src/current.txt");
    std::os::unix::fs::symlink(&target, &leaf).unwrap();
    let dest = d.dir("dest");
    let at = dest_path(&dest, &leaf).unwrap();
    place(&LinkKind::Relative, &leaf, &at, None).expect("a fresh name links");
    let text = std::fs::read_link(&at).unwrap();
    assert!(
        text.to_string_lossy().ends_with("current.txt"),
        "link text followed the leaf: {:?}",
        text
    );
    assert_eq!(std::fs::read_to_string(&at).unwrap(), "two");
}

#[test]
fn a_relative_link_to_a_dangling_symlink_still_links() {
    let d = TestDir::new("link-rel-dangle");
    d.dir("src");
    let leaf = d.join("src/gone-target.txt");
    std::os::unix::fs::symlink("no-such.txt", &leaf).unwrap();
    let dest = d.dir("dest");
    let at = dest_path(&dest, &leaf).unwrap();
    place(&LinkKind::Relative, &leaf, &at, None).expect("a dangling leaf still links");
    let text = std::fs::read_link(&at).unwrap();
    assert!(
        text.to_string_lossy().ends_with("gone-target.txt"),
        "link text lost the leaf: {:?}",
        text
    );
}

#[test]
fn a_relative_link_to_a_missing_source_is_refused() {
    let d = TestDir::new("link-rel-missing");
    let gone = d.join("gone.txt");
    let dest = d.dir("dest");
    let at = dest_path(&dest, &gone).unwrap();
    assert!(place(&LinkKind::Relative, &gone, &at, None).is_err());
    assert!(
        std::fs::symlink_metadata(&at).is_err(),
        "a link to nothing was never made"
    );
}

// sshfs gives the public name an inode of its own, which is still the link and no other item that took the name.
#[test]
fn a_link_that_sshfs_shows_under_a_new_inode_is_made_and_nothing_is_left() {
    for (fstype, ok) in [("fuse.sshfs", 1), ("ext4", 0)] {
        let d = TestDir::new("link-sshfs");
        let (src, dest) = (d.file("src.txt", "a"), d.dir("dest"));
        let _mount = crate::backend::iomount::test_hold_body(format!(
            "1 0 8:1 / / rw - ext4 /dev/a rw\n2 1 0:45 / {} rw - {fstype} me@nas:/ rw\n",
            d.path().display()
        ));
        crate::backend::renamecompat::test_fail_renameat2(22);
        crate::backend::undo::privatedir::faults::after_link(|to| {
            let mtime = to.metadata().unwrap().modified().unwrap();
            std::fs::remove_file(to).unwrap();
            std::fs::write(to, "a").unwrap();
            let file = File::options().write(true).open(to).unwrap();
            file.set_modified(mtime).unwrap();
        });
        let paths = vec![src.to_string_lossy().into_owned()];
        let done = crate::backend::opsdispatch::run_link("hard", paths, dest.clone(), Default::default());
        assert_eq!((done.ok, done.failed), (ok, 1 - ok), "{fstype}: {}", done.first_err);
        assert_eq!(done.note.is_empty(), ok == 1, "{fstype}: {}", done.note);
        assert_eq!(std::fs::read_dir(&dest).unwrap().count(), 1, "{fstype}");
    }
}
