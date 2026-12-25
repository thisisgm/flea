// Whole disks that Replace must leave alone, and what undo still reads there.
use super::*;

#[test]
fn an_opted_out_or_unknown_disk_never_gets_a_trash_but_undo_still_reads_one() {
    let _g = Guard;
    let d = TestDir::new("whole-disk-notrash");
    let home = d.dir("home-trash");
    let disk = d.dir("disk");
    let file = d.file("disk/a.txt", "one");
    set_test_trash_root(Some(home.clone()));
    test_set_other_filesystem(true);
    test_set_mount_body(Some(whole_ext4(&disk)));
    let attempt = || rename_to_replace_topdir(&mut Batch::read(), &file, &mut Default::default());
    let at = disk.display();
    let utab = format!("ID=29 SRC=/dev/loop0 TARGET={at} ROOT=/ OPTS=x-gvfs-notrash\n");
    let fstab = format!("/dev/loop0 {at} ext4 rw,x-gvfs-notrash 0 2\n");
    for tables in [
        Some([utab.clone(), String::new()]),
        Some([String::new(), fstab]),
        None,
    ] {
        test_set_mount_options(tables.clone());
        assert!(attempt().is_none(), "{tables:?}");
    }
    assert!(!own_trash_dir(&disk).exists(), "no Trash made on the disk");

    // An unknown home and a folder that cannot be read both count as the home disk.
    test_set_mount_options(Some(Default::default()));
    test_set_other_filesystem(false);
    let on_home = crate::backend::hometrash::on_home_filesystem;
    assert!(on_home(&d.join("disk/gone/b.txt")), "failed stat");
    set_test_trash_root(None);
    assert!(on_home(&file), "unknown home");
    assert!(attempt().is_none(), "unknown home");
    assert!(!own_trash_dir(&disk).exists(), "no Trash made on the disk");

    // The option added after a Replace does not strand what that Replace moved.
    set_test_trash_root(Some(home));
    test_set_other_filesystem(true);
    let entry = attempt().expect("served").expect("renamed");
    test_set_mount_options(Some([utab, String::new()]));
    restore(&entry).expect("undo restores");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "one");
}
