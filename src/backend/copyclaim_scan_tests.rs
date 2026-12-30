use super::*;
use crate::backend::testdir::TestDir;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};

fn look(root: &Path) -> Recovered {
    let mut found = Recovered::default();
    let late: Late = Arc::new(|_| {});
    scan(root, &AtomicBool::new(false), &late, &mut found).unwrap();
    found
}

// One test, because every test in this process shares the count.
#[test]
fn records_wait_while_every_worker_is_out_and_go_once_one_returns() {
    let d = TestDir::new("claimslots");
    let root = d.dir("copy-claims");
    fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
    // The process died before it wrote anything, so a worker only has to clear these away.
    let records = ["claim-1-0", "claim-1-1"].map(|name| root.join(name));
    for record in &records {
        fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(record).unwrap();
    }
    let mut out: Vec<Slot> = std::iter::from_fn(Slot::take).collect();
    assert_eq!(out.len(), MAX_IN_FLIGHT);
    let found = look(&root);
    assert_eq!((found.restored.len(), records.iter().filter(|record| record.exists()).count()), (0, 2), "nothing was started");
    assert!(found.report().is_none(), "records that only wait do not refuse the undo");
    out.pop();
    let found = look(&root);
    assert_eq!((found.silent, records.iter().filter(|record| record.exists()).count()), (0, 0), "one slot serves both in turn");
    assert!(Slot::take().is_some(), "a worker that ended gave its slot back");
}

#[test]
fn a_reply_names_the_records_that_still_wait() {
    let stopped = FleaError { where_: "undo".into(), path: "/net/a".into(), msg: "/net is not responding".into() };
    let mut found = Recovered { stopped: Some(stopped), silent: 1, ..Default::default() };
    assert_eq!(found.report().unwrap().msg, "/net is not responding; 1 more item waits for a later undo");
    found.restored.push(PathBuf::from("/home/b"));
    found.silent = 2;
    assert_eq!(
        found.report().unwrap().msg,
        "restored an item from an interrupted copy undo; /net is not responding; 2 more items wait for a later undo"
    );
}
