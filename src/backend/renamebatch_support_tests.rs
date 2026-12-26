// What a batch may conclude about hard links while other links are still under way.
use super::fake::{serve, Kind};
use super::*;
use crate::backend::renamecompat::{test_fail_hard_link, test_fail_hard_link_probe, ENOSYS, EPERM};
use crate::backend::testdir::TestDir;
use std::sync::{Arc, OnceLock};

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap()
}

fn words(code: i32) -> String {
    from_io("rename", "", &std::io::Error::from_raw_os_error(code)).msg
}

#[test]
fn a_probe_answer_that_contradicts_eperm_moves_nothing() {
    for code in [EOPNOTSUPP, ENOSYS] {
        for batched in [false, true] {
            let d = TestDir::new("eperm-contradicted");
            let work = d.dir("work");
            let (from, to) = (d.file("work/a", "mine"), work.join("b"));
            let held = serve(None, 0, false);
            test_fail_hard_link(Some(EPERM));
            test_fail_hard_link_probe(Some(code));
            let answer = if batched { RenameBatch::default().rename(&from, &to, true) } else { rename_path(&from, &to) };
            assert_eq!(answer.map_err(|error| error.msg), Err(words(EPERM)), "code {code}, batched: {batched}");
            assert_eq!((held.0.count(Kind::Plain), held.0.count(Kind::ProbeCreate)), (0, 0));
            assert_eq!((read(&from), std::fs::read_dir(&work).unwrap().count()), ("mine".into(), 1));
        }
    }
}

#[test]
fn a_refusal_beside_a_link_in_flight_leaves_the_next_file_its_own_link() {
    for code in [EOPNOTSUPP, ENOSYS] {
        let d = TestDir::new("batch-in-flight");
        let file = |name: &str| (d.file(name, name), d.join(&format!("{name}2")), true);
        let folder = |name: &str| (d.dir(name), d.join(&format!("{name}2")), false);
        let items = [folder("first"), file("seed"), file("odd"), file("b"), folder("last")];
        let (b, b2) = (&items[3].0, &items[3].1);
        let held = serve(None, 0, false);
        held.0.refuse("odd", code);
        held.0.take_late(b2);
        // seed stays inside its link until the other worker has asked for b's link or has gone past b.
        let (in_flight, past_b) = (Arc::new(OnceLock::new()), Arc::new(OnceLock::new()));
        let (seed_in, seed_out) = (Arc::clone(&in_flight), Arc::clone(&past_b));
        held.0.at_link(move |to| {
            if to.ends_with("seed2") {
                let _ = seed_in.set(());
                seed_out.wait();
            } else if to.ends_with("odd2") {
                seed_in.wait();
                test_fail_hard_link_probe(Some(EPERM));
            } else if to.ends_with("b2") {
                let _ = seed_out.set(());
            }
        });
        let batch = RenameBatch::default();
        let (landed, error) = batch.rename_together(
            2,
            &items,
            |item| {
                if item.0.ends_with("last") {
                    let _ = past_b.set(());
                }
                (&item.0, &item.1, item.2)
            },
            |item| item.1.clone(),
        );
        test_fail_hard_link_probe(None);
        assert_eq!(error.map(|error| error.msg), Some(words(EEXIST)), "code {code}");
        assert_eq!((read(b), read(b2)), ("b".into(), "other".into()));
        assert_eq!(landed, [items[0].1.clone(), items[1].1.clone()]);
        assert_eq!((read(&items[1].1), read(&items[2].0)), ("seed".into(), "odd".into()));
        let mut asked = held.0.names(Kind::Link);
        asked.sort();
        assert_eq!(asked, ["b2", "odd2", "seed2"]);
        assert_eq!((held.0.names(Kind::Plain), held.0.count(Kind::ProbeCreate)), (vec!["first2".to_string()], 0));
        assert_eq!(batch.links.support(), LinkSupport::Supported);
    }
}

#[test]
fn only_the_first_item_alone_can_end_hard_links_for_the_workers() {
    for code in [EPERM, EOPNOTSUPP, ENOSYS] {
        for folder_first in [false, true] {
            let d = TestDir::new("batch-first-learns");
            let items: Vec<_> = (0..12)
                .map(|n| {
                    let (name, folder) = (format!("old{n:02}"), folder_first && n == 0);
                    let from = if folder { d.dir(&name) } else { d.file(&name, &name) };
                    (from, d.join(&format!("new{n:02}")), !folder)
                })
                .collect();
            let held = serve(Some(code), 0, false);
            let batch = RenameBatch::default();
            let (landed, error) = batch.rename_together(8, &items, |item| (&item.0, &item.1, item.2), |item| item.1.clone());
            assert!(error.is_none() && landed.iter().eq(items.iter().map(|item| &item.1)), "code {code}");
            let asked = [Kind::Link, Kind::Probe, Kind::ProbeCreate, Kind::Plain].map(|kind| held.0.count(kind));
            // After a folder, or after EPERM, each file asks for itself; after a clear refusal of the first file nobody asks again.
            let want = match (folder_first, code == EPERM) {
                (true, eperm) => ([11, 11 * usize::from(eperm), 0, 12], LinkSupport::Unknown),
                (false, true) => ([12, 13, 1, 12], LinkSupport::Unknown),
                (false, false) => ([1, 1, 1, 12], LinkSupport::Unsupported),
            };
            assert_eq!((asked, batch.links.support()), want, "code {code}, folder first: {folder_first}");
            assert_eq!(held.0.most_plains(), 1);
        }
    }
}

#[test]
fn a_server_that_denies_links_to_hidden_names_leaves_the_next_file_its_own_link() {
    for code in [None, Some(EOPNOTSUPP), Some(ENOSYS)] {
        let d = TestDir::new("batch-hidden-denied");
        let items = [("odd", ".odd2"), ("b", "b2")].map(|(old, new)| (d.file(old, old), d.join(new), true));
        let (b, b2) = (&items[1].0, &items[1].1);
        let held = serve(None, 0, false);
        held.0.refuse_hidden();
        if let Some(code) = code {
            held.0.refuse("odd", code);
        }
        held.0.take_late(b2);
        let batch = RenameBatch::default();
        let (landed, error) = batch.rename_together(2, &items, |item| (&item.0, &item.1, item.2), |item| item.1.clone());
        assert_eq!(error.map(|error| error.msg), Some(words(EEXIST)), "code {code:?}");
        assert_eq!((landed, read(b), read(b2)), (vec![items[0].1.clone()], "b".into(), "other".into()));
        assert_eq!((held.0.names(Kind::Plain), held.0.count(Kind::ProbeCreate)), (vec![".odd2".to_string()], 1));
        assert_eq!(batch.links.support(), LinkSupport::Unknown);
    }
}

// sshfs -o follow_symlinks answers a stat of a dangling link with "not found", and there are no hard links to tell better.
#[test]
fn a_dangling_link_of_another_client_keeps_its_name_where_sshfs_has_no_links() {
    use std::os::unix::fs::MetadataExt as _;
    let d = TestDir::new("rename-dangling");
    let info = format!("1 0 {} / / rw - fuse.sshfs nas:/ rw\n", crate::backend::mountinfo::dev_majmin(d.path().metadata().unwrap().dev()));
    let _mount = crate::backend::iomount::test_hold_body(info);
    let _held = serve(Some(libc::EOPNOTSUPP), 0, false);
    let batch = RenameBatch::default();
    batch.rename(&d.file("a0", "0"), &d.join("b0"), true).unwrap();
    let (from, to) = (d.file("a1", "1"), d.join("b1"));
    std::os::unix::fs::symlink("nowhere", &to).unwrap();
    crate::backend::renamecompat::test_fail_target_stat(libc::ENOENT);
    let refused = batch.rename(&from, &to, true).unwrap_err();
    assert!(refused.msg.contains("already exists"), "{}", refused.msg);
    assert!(to.is_symlink() && from.exists());
    assert_eq!(std::fs::read_to_string(d.join("b0")).unwrap(), "0");
}
