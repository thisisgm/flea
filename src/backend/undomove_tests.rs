use crate::backend::renamecompat::batch::fake::{nfs, serve, undo, Kind};
use crate::backend::renamecompat::EPERM;
use crate::backend::testdir::TestDir;
use crate::backend::undo::{Entry, ItemIdentity, Journal, Step};
use std::path::Path;

fn moved(from: &Path, to: &Path) -> Step {
    let before = ItemIdentity::inspect(from).unwrap();
    std::fs::rename(from, to).unwrap();
    let after = ItemIdentity::inspect(to).unwrap();
    Step::Moved {
        from: from.into(),
        to: to.into(),
        before,
        after,
        rename_fat: false,
    }
}

fn fixture(d: &TestDir, count: usize) -> Vec<Step> {
    (0..count)
        .map(|n| {
            let from = d.join(&format!("old{n:02}"));
            std::fs::write(&from, n.to_string()).unwrap();
            moved(&from, &d.join(&format!("new{n:02}")))
        })
        .collect()
}

#[test]
fn independent_remote_undo_overlaps_links() {
    let d = TestDir::new("undo-batch");
    let steps = fixture(&d, 4);
    let _mount = nfs(&d);
    let server = serve(None, 2, false);
    undo(steps);
    assert!(server.0.most_links() >= 2 && server.0.most_links() <= 8);
    assert_eq!(server.0.names(Kind::Flag), ["old03"]);
    assert_eq!(server.0.count(Kind::Plain), 0);
    for n in 0..4 {
        assert_eq!(
            std::fs::read_to_string(d.join(&format!("old{n:02}"))).unwrap(),
            n.to_string()
        );
    }
}

#[test]
fn remote_undo_keeps_a_name_taken_after_the_batch_started() {
    let d = TestDir::new("undo-taken");
    let steps = fixture(&d, 19);
    let _mount = nfs(&d);
    let held = serve(None, 0, true);
    let taken = d.join("old11");
    held.0.take_late(&taken);
    let mut journal = Journal::new();
    journal.push(Entry {
        op: "bulkrename".into(),
        steps,
    });
    let error = journal.undo().unwrap_err();
    assert_eq!(error.where_, "rename");
    assert_eq!(error.path, taken.to_str().unwrap());
    assert_eq!(std::fs::read_to_string(&taken).unwrap(), "other");
    assert_eq!(std::fs::read_to_string(d.join("new11")).unwrap(), "11");
    assert!(held
        .0
        .names(Kind::Link)
        .iter()
        .all(|name| name.as_str() >= "old10"));
    assert!(journal.undo().is_err());
}

#[test]
fn foreign_files_fall_back_one_at_a_time_in_remote_undo() {
    let d = TestDir::new("undo-foreign");
    let steps = fixture(&d, 12);
    let _mount = nfs(&d);
    let held = serve(None, 0, false);
    held.0.refuse("new09", EPERM);
    held.0.refuse("new05", EPERM);
    undo(steps);
    assert_eq!(held.0.names(Kind::Plain), ["old09", "old05"]);
    assert_eq!(held.0.most_plains(), 1);
    assert_eq!(held.0.names(Kind::Flag)[0], "old11");
    assert_eq!(std::fs::read_to_string(d.join("old05")).unwrap(), "5");
    assert!(held.0.names(Kind::Link).iter().any(|name| name == "old00"));
}

#[test]
fn a_refused_first_link_does_not_let_undo_replace_a_later_name() {
    let d = TestDir::new("undo-first-refused");
    let steps = fixture(&d, 19);
    let _mount = nfs(&d);
    let held = serve(None, 0, true);
    held.0.refuse("new18", EPERM);
    held.0.refuse_hidden();
    let taken = d.join("old11");
    held.0.take_late(&taken);
    let mut journal = Journal::new();
    journal.push(Entry {
        op: "bulkrename".into(),
        steps,
    });
    let error = journal.undo().unwrap_err();
    assert_eq!(error.path, taken.to_str().unwrap());
    assert_eq!(std::fs::read_to_string(&taken).unwrap(), "other");
    assert_eq!(std::fs::read_to_string(d.join("new11")).unwrap(), "11");
    assert_eq!(std::fs::read_to_string(d.join("old18")).unwrap(), "18");
    assert_eq!(held.0.count(Kind::Plain), 1);
}

#[test]
fn nested_remote_undo_keeps_the_parent_and_child_in_order() {
    let d = TestDir::new("undo-nested");
    let original = d.join("folder");
    std::fs::create_dir(&original).unwrap();
    let file = original.join("file");
    std::fs::write(&file, "payload").unwrap();
    let steps = vec![
        moved(&file, &original.join("renamed")),
        moved(&original, &d.join("new-folder")),
    ];
    let _mount = nfs(&d);
    let server = serve(None, 0, false);
    undo(steps);
    assert_eq!(std::fs::read_to_string(file).unwrap(), "payload");
    assert!(!server.0.helped());
}

#[test]
fn nfs_hard_links_undo_serially() {
    let d = TestDir::new("undo-hardlinks");
    let first = d.join("old0");
    std::fs::write(&first, "shared").unwrap();
    for n in 1..4 {
        std::fs::hard_link(&first, d.join(&format!("old{n}"))).unwrap();
    }
    let steps = (0..4)
        .map(|n| moved(&d.join(&format!("old{n}")), &d.join(&format!("new{n}"))))
        .collect();
    let _mount = nfs(&d);
    let server = serve(None, 0, false);
    undo(steps);
    assert_eq!(server.0.most_links(), 1);
    assert!(!server.0.helped());
    let inode = std::os::unix::fs::MetadataExt::ino(&std::fs::metadata(&first).unwrap());
    for n in 0..4 {
        let path = d.join(&format!("old{n}"));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "shared");
        assert_eq!(
            std::os::unix::fs::MetadataExt::ino(&std::fs::metadata(path).unwrap()),
            inode
        );
    }
}

#[test]
fn parent_alias_keeps_remote_undo_serial() {
    let d = TestDir::new("undo-aliased");
    let target = d.join("target");
    let alias = d.join("alias");
    std::fs::create_dir(&target).unwrap();
    std::os::unix::fs::symlink(&target, &alias).unwrap();
    let old1 = target.join("old1");
    let old2 = alias.join("old2");
    std::fs::write(&old1, "one").unwrap();
    std::fs::write(&old2, "two").unwrap();
    let steps = vec![
        moved(&old1, &target.join("new1")),
        moved(&old2, &alias.join("new2")),
    ];
    let _mount = nfs(&d);
    let server = serve(None, 0, false);
    undo(steps);
    assert_eq!(server.0.count(Kind::Flag), 2);
    assert!(!server.0.helped());
    assert_eq!(std::fs::read_to_string(old1).unwrap(), "one");
    assert_eq!(std::fs::read_to_string(old2).unwrap(), "two");
}
