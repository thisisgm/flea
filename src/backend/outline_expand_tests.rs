//! What a listing with folders open in place costs, counted rather than timed, and that every lane draws the same rows.
use crate::backend::{events, iomount, mime::Db, testdir::TestDir};
use std::path::Path;
use std::sync::Arc;

fn listed(base: &Path, open: &[String]) -> iomount::ListOut {
    let paths: Vec<String> = open
        .iter()
        .map(|name| crate::json::escape(&base.join(name).to_string_lossy()))
        .collect();
    let line = format!(
        r#"{{"c":"list","by":"name","outlinePaths":{}}}"#,
        crate::json::string_array(&paths)
    );
    iomount::list_dir(
        base.to_string_lossy().into_owned(),
        false,
        32,
        line,
        Arc::new(Db::from_str("")),
        -1,
        events::channel().0,
        &iomount::mount_body(),
    )
    .unwrap()
}

fn names(done: &iomount::ListOut) -> Vec<&str> {
    (0..done.listing.len())
        .map(|i| done.listing.name(i))
        .collect()
}

#[test]
fn outline_expand_reads_the_request_once_however_many_folders_are_open() {
    let dir = TestDir::new("outline-expand-parse");
    let folders: Vec<String> = (0..30).map(|n| format!("d{n:02}")).collect();
    for folder in &folders {
        dir.dir(folder);
        dir.file(&format!("{folder}/f"), "");
    }
    let lookups = |open: &[String]| {
        let before = crate::json::test_lookups();
        assert_eq!(listed(dir.path(), open).listing.len(), 30 + open.len());
        crate::json::test_lookups() - before
    };
    // Reading the array of open folders decodes each element with one lookup, and nothing else may grow.
    assert_eq!(lookups(&folders) - lookups(&folders[..1]), 29);
}

#[test]
fn outline_expand_writes_each_row_of_a_deep_chain_once() {
    let dir = TestDir::new("outline-expand-deep");
    let mut chain: Vec<String> = Vec::new();
    for depth in 0..20 {
        let above = chain
            .last()
            .map_or(String::new(), |above| format!("{above}/"));
        chain.push(format!("{above}d{depth}"));
        dir.dir(chain.last().unwrap());
        dir.file(&format!("{}/f", chain.last().unwrap()), "");
    }
    let before = super::super::appended();
    let done = listed(dir.path(), &chain);
    assert_eq!(done.listing.len(), 40);
    assert_eq!(super::super::appended() - before, 40);
    assert_eq!(done.listing.outline_open.len(), 20);
    assert_eq!(names(&done)[..3], ["d0", "d0/d1", "d0/d1/d2"]);
    assert_eq!(names(&done)[39], "d0/f");
}

// A remote folder draws its nested folders on its own worker, and both lanes answer the same listing.
#[test]
fn outline_expand_draws_a_remote_folder_as_it_draws_a_local_one() {
    let dir = TestDir::new("outline-expand-remote");
    dir.dir("NAS");
    dir.dir("NAS/in");
    dir.dir("NAS/in/deep");
    dir.file("NAS/in/deep/f", "");
    dir.file("NAS/z", "");
    dir.dir("local");
    dir.file("local/f", "");
    let open = ["NAS", "NAS/in", "NAS/in/deep", "local"].map(String::from);
    let local = listed(dir.path(), &open);
    let table = format!(
        "1 0 8:1 / / rw - ext4 /dev/a rw\n2 1 0:45 / {} rw - nfs server:/share rw\n",
        dir.join("NAS").display()
    );
    let _held = iomount::test_hold_body(table);
    iomount::test_reset();
    let remote = listed(dir.path(), &open);
    assert_eq!(
        iomount::test_calls(),
        3,
        "the nested folders are read on the worker, not here"
    );
    assert_eq!(names(&remote), names(&local));
    assert_eq!(
        names(&local),
        [
            "local",
            "local/f",
            "NAS",
            "NAS/in",
            "NAS/in/deep",
            "NAS/in/deep/f",
            "NAS/z"
        ]
    );
    assert_eq!(remote.listing.outline_open, local.listing.outline_open);
    assert_eq!(
        remote.listing.outline_watches,
        local.listing.outline_watches
    );
}
