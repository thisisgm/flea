use super::*;

const TABLE: &str = "1 0 8:1 / / rw - ext4 /dev/a rw
2 1 0:5 / /proc rw - proc proc rw
3 1 8:2 / /home rw - ext4 /dev/b rw
4 3 0:45 / /home/gm/My\\040NAS rw - nfs server:/share rw
5 4 8:3 / /home/gm/My\\040NAS/disk rw - ext4 /dev/c rw
6 3 0:46 / /home/gmail rw - nfs server:/mail rw
7 1 0:47 / /srv rw - fuse.sshfs host: rw
8 4 0:48 / /home/gm/My\\040NAS/disk rw - fuse.sshfs host: rw
";

#[test]
fn the_nearby_mounts_answer_every_path_under_the_folder_as_the_whole_table_does() {
    let near = mounts_near(Path::new("/home/gm"), TABLE);
    let kept: Vec<&str> = near.lines().map(|line| &line[..1]).collect();
    assert_eq!(kept, ["1", "3", "4", "5", "8"]);
    for path in [
        "a",
        "a/b",
        "My NAS",
        "My NAS/x",
        "My NAS/disk",
        "My NAS/disk/y",
        "My NASA",
    ] {
        let path = Path::new("/home/gm").join(path);
        let both = |body: &str| {
            (
                crate::backend::iomount::mount_key(&path, body),
                crate::backend::iomount::is_remote(&path, body),
            )
        };
        assert_eq!(both(&near), both(TABLE), "{}", path.display());
    }
    assert_eq!(mounts_near(Path::new("/"), TABLE).lines().count(), 8);
}
