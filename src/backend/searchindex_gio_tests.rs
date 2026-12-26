use crate::backend::searchsession::Session;
use crate::backend::searchwalk::WalkProbes;
use crate::backend::testdir::TestDir;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

fn gvfs_body(d: &TestDir) -> String {
    format!(
        "1 0 8:1 / / rw - ext4 /dev/a rw\n30 1 0:45 / {} rw - fuse.gvfsd-fuse gvfsd-fuse rw\n",
        d.join("gvfs").display()
    )
}

fn share_dir(d: &TestDir) -> PathBuf {
    d.dir("gvfs/dav:host=test,ssl=false/share")
}

fn script(d: &TestDir, name: &str, body: &str) -> String {
    d.script(name, body).to_string_lossy().into_owned()
}

fn open_gvfs(
    d: &TestDir,
    root: &Path,
    fake: &str,
    hidden: bool,
    timeout: Option<Duration>,
) -> Session {
    let probes = Arc::new(WalkProbes::new());
    *probes.body.lock().unwrap() = Some(gvfs_body(d));
    *probes.gio_bin.lock().unwrap() = Some(fake.to_string());
    *probes.gio_timeout.lock().unwrap() = timeout;
    let root_str = root.to_str().unwrap();
    let (tx, _) = crate::backend::events::channel();
    Session::open_async_with_probes(root_str, root_str, hidden, tx, probes)
}

#[test]
fn gvfs_patch_updates_changed_added_and_removed_gio_metadata() {
    let d = TestDir::new("gvfs-search-patch");
    let root = share_dir(&d);
    let phase = d.file("phase", "1");
    let fake = script(
        &d,
        "patch-gio",
        &format!(
            r#"#!/bin/sh
dir="$7"
p=$(cat "{phase}")
case "$p:$dir" in
  1:*/share)
    printf 'dav://test/share/a.txt\t10\t(regular)\ttime::modified=100\n'
    printf 'dav://test/share/gone.txt\t20\t(regular)\ttime::modified=100\n'
    printf 'dav://test/share/sub\t0\t(directory)\ttime::modified=100\n' ;;
  1:*/share/sub)
    printf 'dav://test/share/sub/old.txt\t5\t(regular)\ttime::modified=100\n' ;;
  2:*/share)
    printf 'dav://test/share/a.txt\t999\t(regular)\ttime::modified=200\n'
    printf 'dav://test/share/added.txt\t77\t(regular)\ttime::modified=201\n' ;;
  2:*/share/sub)
    echo "gio: dav://test/share/sub: HTTP Error: Not Found" >&2
    exit 2 ;;
  *) exit 2 ;;
esac
"#,
            phase = phase.display(),
        ),
    );
    let body = gvfs_body(&d);
    let mut session = open_gvfs(&d, &root, &fake, false, None);
    session.join_walk();
    {
        let index = session.index.lock().unwrap();
        let a_row = (0..index.len())
            .find(|&r| index.raw(r) == b"a.txt")
            .unwrap();
        assert_eq!(index.gio_for_row(a_row).unwrap().0.size, 10);
    }
    std::fs::write(&phase, "2").unwrap();
    let mut index = session.index.lock().unwrap();
    let read = crate::backend::searchread::gvfs::read_gvfs(
        &root,
        &body,
        &fake,
        Duration::from_secs(5),
        || false,
    )
    .unwrap();
    let p = index.parent(b"").unwrap();
    assert_eq!(
        index.apply_directory_patch(p, &root, Path::new(""), false, &body, None, Some(read)),
        crate::backend::searchindex::Patch::Changed
    );
    let mut paths: Vec<String> = (0..index.len()).map(|r| index.path(r)).collect();
    paths.sort();
    assert_eq!(paths, ["a.txt", "added.txt"]);
    let a_row = (0..index.len())
        .find(|&r| index.raw(r) == b"a.txt")
        .unwrap();
    let added = (0..index.len())
        .find(|&r| index.raw(r) == b"added.txt")
        .unwrap();
    assert_eq!(index.gio_for_row(a_row).unwrap().0.size, 999);
    assert_eq!(index.gio_for_row(a_row).unwrap().0.mtime, 200);
    assert_eq!(index.gio_for_row(added).unwrap().0.size, 77);
    let same = crate::backend::searchread::gvfs::read_gvfs(
        &root,
        &body,
        &fake,
        Duration::from_secs(5),
        || false,
    )
    .unwrap();
    assert_eq!(
        index.apply_directory_patch(p, &root, Path::new(""), false, &body, None, Some(same)),
        crate::backend::searchindex::Patch::Unchanged
    );
    let vanished = crate::backend::searchread::gvfs::read_gvfs(
        &root.join("sub"),
        &body,
        &fake,
        Duration::from_secs(5),
        || false,
    );
    assert_eq!(vanished.err().unwrap().raw_os_error(), Some(2));
}

#[test]
fn gvfs_reclaim_carries_gio_stat_and_symlink_target() {
    let dir = TestDir::new("gvfs-reclaim");
    let root = share_dir(&dir);
    let body = gvfs_body(&dir);
    let fake = script(
        &dir,
        "gio",
        "#!/bin/sh\n         printf 'smb://h/s/keep.txt\t321\t(regular)\ttime::modified=777 unix::mode=33188\n'\n         printf 'smb://h/s/link_keep\t8\t(symlink)\tstandard::symlink-target=keep.txt time::modified=888 unix::mode=41471\n'\n",
    );
    let mut index = crate::backend::searchindex::Index::new();
    let initial = crate::backend::searchread::gvfs::read_gvfs(
        &root,
        &body,
        &fake,
        Duration::from_secs(5),
        || false,
    )
    .unwrap();
    assert!(index.push_directory_read(std::ffi::OsStr::new(""), &initial, false));
    // Add and remove >1 MiB of unique names in pad/ so reclaim() compacts and renumbers ids.
    let pad_out = dir.path().join("pad.out");
    let pad_text: String = (0..25_000)
        .map(|i| format!("smb://h/s/pad/junk_entry_name_padding_{i:06}_abcdefghij.txt\t1\t(regular)\ttime::modified=1\n"))
        .collect();
    std::fs::write(&pad_out, pad_text).unwrap();
    let pad_gio = script(
        &dir,
        "gio-pad",
        &format!("#!/bin/sh\ncat '{}'\n", pad_out.display()),
    );
    let big = crate::backend::searchread::gvfs::read_gvfs(
        &root.join("pad"),
        &body,
        &pad_gio,
        Duration::from_secs(5),
        || false,
    )
    .unwrap();
    assert!(index.push_directory_read(std::ffi::OsStr::new("pad"), &big, false));
    index.finish();
    assert_eq!(index.compactions, 0);
    let pad_parent = index.parent(b"pad").unwrap();
    let empty = crate::backend::searchread::Directory::default();
    assert_eq!(
        index.apply_directory_patch(
            pad_parent,
            &root,
            Path::new("pad"),
            false,
            &body,
            None,
            Some(empty)
        ),
        crate::backend::searchindex::Patch::Changed
    );
    assert_eq!(
        index.compactions, 1,
        "reclaim() must have compacted the index"
    );
    let keep = (0..index.len())
        .find(|&r| index.raw(r) == b"keep.txt")
        .unwrap();
    let (st, is_link, target) = index
        .gio_for_row(keep)
        .expect("keep.txt stat survived reclaim");
    assert_eq!(
        (st.size, st.mtime, st.mode, is_link, target.as_str()),
        (321, 777, 33188, false, "")
    );
    let link = (0..index.len())
        .find(|&r| index.raw(r) == b"link_keep")
        .unwrap();
    let (lst, l_link, ltarget) = index
        .gio_for_row(link)
        .expect("link_keep stat survived reclaim");
    assert_eq!(
        (lst.size, lst.mtime, lst.mode, l_link, ltarget.as_str()),
        (8, 888, 41471, true, "keep.txt")
    );
}
