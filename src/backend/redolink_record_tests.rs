//! What a link's redo is held to: the folder and the source it recorded, and the history around it.
use super::*;
use crate::backend::hometrash::set_test_trash_root;
use crate::backend::opsdispatch::{report_op, Ops};
use crate::backend::opsreq::OpMsg;
use crate::backend::redo::Replay;
use crate::backend::undoshare::JOURNAL_FILE;

const EIO: i32 = 5;

// Only the folder itself tells the new A from the old one.
#[test]
fn redo_refuses_another_folder_behind_an_unchanged_link() {
    for kind in KINDS {
        for shared in [false, true] {
            let mut made = made(&kind, true);
            if shared {
                made.journal.attach_test_shared(made.root.join("undo"));
            }
            made.journal.undo().unwrap();
            made.swap()();
            let refused = made.redo().unwrap_err();
            assert_eq!(refused.msg, REPLACED, "{kind:?} {shared}");
            made.both_folders_are_empty(&format!("{kind:?} {shared}"));
        }
    }
}

// The same swap while undo holds the claimed link: it goes from B, and what its path leads to by then is not its folder.
#[test]
fn undo_in_a_folder_that_lost_its_name_arms_no_redo_into_the_new_one() {
    for kind in KINDS {
        for through_link in [false, true] {
            for shared in [false, true] {
                let what = format!("{kind:?} {through_link} {shared}");
                let mut made = made(&kind, through_link);
                if shared {
                    made.journal.attach_test_shared(made.root.join("undo"));
                }
                let swap = made.swap();
                faults::after_claim(move |_| swap());
                made.journal.undo().unwrap();
                made.both_folders_are_empty(&what);
                let armed = made.journal.redo_info().unwrap_err();
                assert_eq!(armed.msg, REPLACED, "{what}");
                assert_eq!(made.redo().unwrap_err().msg, REPLACED, "{what}");
                made.both_folders_are_empty(&what);
            }
        }
    }
}

// Sample output: {"d":56,"i":12,"k":33188,...}, an identity as the journal file spells one.
fn spelled(path: &Path) -> String {
    let (dev, ino, kind, len, mtime, changed, _) = ItemIdentity::inspect(path).unwrap().to_parts();
    let time = |(s, ns): (i64, i64)| format!("[{s},{ns}]");
    let (m, c) = (time(mtime), time(changed));
    format!(r#"{{"d":{dev},"i":{ino},"k":{kind},"l":{len},"m":{m},"c":{c},"b":null}}"#)
}

// The file an older build wrote once a Replace through a link was undone: the original is back, and the link's record
// names no folder. That cannot be proved, and is said before the original goes to the Trash again.
#[test]
fn redo_of_an_older_replace_through_a_link_leaves_the_original_in_place() {
    let root = TestDir::new("redolink-legacy");
    let (source, real) = (root.file("source", "mine"), root.dir("A"));
    let (alias, original) = (root.join("alias"), root.file("A/one", "original"));
    symlink(&real, &alias).unwrap();
    let mut journal = Journal::new();
    journal.attach_test_shared(root.join("undo"));
    let path = alias.join("one");
    let (at, dir, src) = (path.display(), alias.display(), source.display());
    let (was, linked, parent) = (spelled(&original), spelled(&source), spelled(&alias));
    let trashed = format!(
        r#"{{"s":{{"k":"t","path":"{at}","uri":"trash:///one"}},"in":{was},"parent":null}}"#
    );
    let link = format!(r#"{{"k":"l","path":"{at}","id":{linked},"src":"{src}","kind":"hard"}}"#);
    let link = format!(r#"{{"s":{link},"in":{linked},"parent":["{dir}",{parent}]}}"#);
    let steps = format!(r#"[{{"op":"link","steps":[{trashed},{link}]}}]"#);
    let text = format!(r#"{{"v":3,"gen":1,"jobGen":2,"undo":[],"redo":{steps}}}"#);
    std::fs::write(root.join("undo").join(JOURNAL_FILE), text).unwrap();
    assert_eq!(journal.redo_info().unwrap(), ("link".to_string(), 2));

    let before = ItemIdentity::inspect(&original).unwrap();
    set_test_trash_root(Some(root.dir("Trash")));
    let refused = journal.redo(1, &AtomicBool::new(false), &channel().0);
    set_test_trash_root(None);
    assert_eq!(refused.unwrap_err().msg, UNPROVEN);
    let after = ItemIdentity::inspect(&original).unwrap();
    assert!(before.unchanged_for_move(&after), "the original was moved");
    assert_eq!(std::fs::read_to_string(&original).unwrap(), "original");
    assert!(names(&root.join("Trash")).is_empty());
    assert!(journal.take_last_touched().dirs.is_empty());
}

// A record from before the folder was kept: a parent that is itself the folder proves it, a link to one does not.
#[test]
fn redo_of_an_older_record_needs_a_parent_that_is_the_folder() {
    for through_link in [false, true] {
        let made = made(&LinkKind::Hard, through_link);
        let step = Step::Linked {
            path: made.link.clone(),
            identity: ItemIdentity::inspect(&made.link).unwrap(),
            source: made.root.join("source"),
            kind: LinkKind::Hard,
        };
        std::fs::remove_file(&made.link).unwrap();
        let entry = Entry {
            op: "link".into(),
            steps: vec![step],
        };
        let folder = ItemIdentity::record(&made.dir.metadata().unwrap());
        let replay = Replay::capture(entry, vec![Ok(folder)]).unwrap().unwrap();
        let (op, mut steps) = replay.steps_data();
        assert!(steps[0].3.take().is_some_and(|folder| folder.is_dir()));
        let (tx, _rx) = channel();
        let ran = Replay::from_steps(op, steps).run(1, &AtomicBool::new(false), &tx);
        if through_link {
            assert_eq!(ran.result.unwrap_err().msg, UNPROVEN);
            assert!(names(&made.dir).is_empty());
        } else {
            assert_eq!(ran.result.unwrap(), "link");
            assert_eq!(names(&made.dir), ["one"]);
        }
    }
}

// The folder itself is made again by an earlier redo, so the record follows it to the new one.
#[test]
fn redo_follows_a_folder_that_was_redone_first() {
    for shared in [false, true] {
        let root = TestDir::new("redolink-folder");
        let source = root.file("source", "mine");
        let mut journal = Journal::new();
        if shared {
            journal.attach_test_shared(root.join("undo"));
        }
        let (dir, steps) = crate::backend::newfolder::mkdir(root.path(), "").unwrap();
        journal.push(Entry {
            op: "mkdir".into(),
            steps,
        });
        let path = dir.join("one");
        let (identity, _) = link::place(&LinkKind::Hard, &source, &path, None).unwrap();
        let (kind, link) = (LinkKind::Hard, path.clone());
        let steps = vec![Step::Linked {
            path,
            identity,
            source,
            kind,
        }];
        journal.push(Entry {
            op: "link".into(),
            steps,
        });
        journal.undo().unwrap();
        journal.undo().unwrap();
        let (tx, _rx) = channel();
        let mut redo = || journal.redo(1, &AtomicBool::new(false), &tx).unwrap();
        assert_eq!(
            (redo(), redo()),
            ("mkdir".into(), "link".into()),
            "{shared}"
        );
        assert_eq!(std::fs::read_to_string(link).unwrap(), "mine");
    }
}

// The source passed its check, and gives its name to another file just before the link is made of it.
#[test]
fn redo_never_links_a_file_that_took_the_source_s_name() {
    let mut made = made(&LinkKind::Hard, false);
    made.journal.undo().unwrap();
    let (source, aside) = (made.root.join("source"), made.root.join("aside"));
    made.root.assert_contains(&source);
    let from = source.clone();
    faults::after_mkdir(move |_| {
        std::fs::rename(&from, &aside).unwrap();
        std::fs::write(&from, "another").unwrap();
    });
    let refused = made.redo().unwrap_err();
    assert!(refused.msg.contains("source changed"), "{}", refused.msg);
    assert!(names(&made.dir).is_empty());
    assert!(made.journal.is_empty(), "nothing landed to journal");
    assert_eq!(std::fs::read_to_string(source).unwrap(), "another");
}

// The source passed its check, and is written in place just before the link is made of it: it is the same item, edited.
#[test]
fn redo_never_links_a_source_that_was_edited_while_the_link_was_made() {
    let mut made = made(&LinkKind::Hard, false);
    made.journal.undo().unwrap();
    let source = made.root.join("source");
    let from = source.clone();
    faults::after_mkdir(move |_| std::fs::write(&from, "mine, and longer").unwrap());
    let refused = made.redo().unwrap_err();
    assert!(refused.msg.contains("source changed"), "{}", refused.msg);
    assert!(names(&made.dir).is_empty());
    assert!(made.journal.is_empty(), "nothing landed to journal");
    let there = std::fs::read_to_string(source).unwrap();
    assert_eq!(there, "mine, and longer");
}

// The link has its name when its folder is swapped, its source goes and it is edited: it is the only name left.
#[test]
fn redo_that_is_taken_back_keeps_the_last_name_of_an_edited_file() {
    for replaced in [false, true] {
        let mut made = made(&LinkKind::Hard, false);
        made.journal.undo().unwrap();
        let (dir, moved) = (made.dir.clone(), made.root.join("B"));
        let (source, left) = (made.root.join("source"), moved.join("one"));
        made.root.assert_contains(&source);
        let edited = left.clone();
        test_hook::after_check(&made.link, 1, move || {
            std::fs::rename(&dir, &moved).unwrap();
            std::fs::create_dir(&dir).unwrap();
            std::fs::remove_file(&source).unwrap();
            if replaced {
                std::fs::write(&source, "another").unwrap();
            }
            std::fs::write(&edited, "the only copy").unwrap();
        });
        let refused = made.redo().unwrap_err();
        assert_eq!(std::fs::read_to_string(&left).unwrap(), "the only copy");
        let said = format!("its last name was left at {}", left.display());
        assert!(refused.msg.ends_with(&said), "{}", refused.msg);
        assert!(names(&made.dir).is_empty());
    }
}

// Two links undone, and the first redo cannot clean up: it is done all the same, says so, and the second still follows.
#[test]
fn redo_that_leaves_a_second_name_says_where_and_keeps_the_rest_of_the_history() {
    for shared in [false, true] {
        let mut made = made(&LinkKind::Absolute, false);
        if shared {
            made.journal.attach_test_shared(made.root.join("undo"));
        }
        let (source, path) = (made.root.join("source"), made.dir.join("two"));
        let kind = LinkKind::Absolute;
        let (identity, _) = link::place(&kind, &source, &path, None).unwrap();
        let second = path.clone();
        let steps = vec![Step::Linked {
            path,
            identity,
            source,
            kind,
        }];
        made.journal.push(Entry {
            op: "link".into(),
            steps,
        });
        made.journal.undo().unwrap();
        made.journal.undo().unwrap();
        assert!(names(&made.dir).is_empty());
        test_fail_renameat2(EOPNOTSUPP);
        faults::UNLINK.set(Some(EIO));
        assert_eq!(made.redo().unwrap(), "link", "{shared}");
        let touched = made.journal.take_last_touched();
        assert_eq!(touched.dirs, [made.link.clone()]);
        let (_, kept) = touched.left.split_once("was kept as ").unwrap();
        let kept = PathBuf::from(kept);
        assert!(kept.symlink_metadata().is_ok(), "{}", touched.left);
        assert!(made.link.symlink_metadata().is_ok());
        // The line the client reads is the success, with the warning on it.
        let (tx, _rx) = channel();
        let (mut ops, mut out) = (Ops::new(tx), Vec::new());
        let journal = Box::new(std::mem::replace(&mut made.journal, Journal::new()));
        let result = Ok("link".to_string());
        report_op(
            &mut out,
            &mut ops,
            OpMsg::RedoDone {
                journal,
                result,
                touched,
            },
        );
        let line = String::from_utf8(out).unwrap();
        assert!(
            line.starts_with(r#"{"t":"redone","op":"link","ok":true,"note":""#),
            "{line}"
        );
        assert!(line.contains(&*kept.to_string_lossy()), "{line}");
        let mut redo = || ops.journal.redo(1, &AtomicBool::new(false), &channel().0);
        assert_eq!(redo().unwrap(), "link", "the second redo is still there");
        assert!(second.symlink_metadata().is_ok());
        assert_eq!(ops.journal.take_last_touched().left, "");
        ops.journal.undo().unwrap();
        ops.journal.undo().unwrap();
        assert!(second.symlink_metadata().is_err() && made.link.symlink_metadata().is_err());
    }
}

#[path = "redolink_recycled_tests.rs"]
mod recycled;
