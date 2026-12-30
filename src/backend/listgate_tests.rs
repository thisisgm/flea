use super::*;
use std::time::Duration;

#[test]
fn a_panicking_read_closure_clears_gate_reading_cleanly() {
    let (tx, rx) = crate::backend::events::channel();
    let mut gate = Gate::new(tx);
    let mount = PathBuf::from("/mnt/share");
    gate.read("window", mount.clone(), mount.clone(), Some(7), |_p| {
        panic!("simulated reader panic")
    });
    assert!(gate.reading(), "gate holds while the read is out");
    let Event::Rows(landing) = rx
        .recv_timeout(Duration::from_secs(5))
        .expect("panic must still answer on the event channel")
    else {
        panic!("expected Event::Rows");
    };
    match gate.landed(*landing) {
        Some(Rows::Failed { error, picker }) => {
            assert_eq!(error.where_, "window");
            assert_eq!(error.path, "/mnt/share");
            assert_eq!(picker, Some(7));
        }
        _ => panic!("expected Rows::Failed"),
    }
    assert!(!gate.reading(), "gate.reading must clear after landing");
    assert_eq!(gate.row_active(&mount), 0, "panic must release row permit");
    assert!(gate.idle(), "gate must return to idle");
}

#[test]
fn a_spawn_failure_never_wedges_gate_reading() {
    let (tx, rx) = crate::backend::events::channel();
    let mut gate = Gate::new(tx);
    let mount = PathBuf::from("/mnt/share");
    gate.read_with(
        "sort",
        mount.clone(),
        mount.clone(),
        None,
        || |_p: RowPermit| unreachable!("closure is never run when spawn fails"),
        |_| Err(std::io::Error::from_raw_os_error(libc::EAGAIN)),
    );
    assert!(gate.reading(), "queued failure awaits landing on the loop");
    let Event::Rows(landing) = rx
        .recv_timeout(Duration::from_secs(1))
        .expect("spawn failure must queue an immediate failure landing")
    else {
        panic!("expected Event::Rows");
    };
    assert!(matches!(
        gate.landed(*landing),
        Some(Rows::Failed { ref error, picker: None }) if error.where_ == "sort"
    ));
    assert!(!gate.reading(), "gate.reading clears once failure lands");
    assert_eq!(gate.row_active(&mount), 0, "spawn failure frees row permit");
    // With the receiver gone, spawn failure leaves reading clear immediately.
    drop(rx);
    gate.read_with(
        "sort",
        mount.clone(),
        mount.clone(),
        None,
        || |_p: RowPermit| unreachable!("closure is never run when spawn fails"),
        |_| Err(std::io::Error::from_raw_os_error(libc::EAGAIN)),
    );
    assert!(!gate.reading(), "closed channel cannot wedge gate.reading");
}

#[test]
fn listpaths_state_ends_with_its_ticket() {
    let (tx, rx) = crate::backend::events::channel();
    let mut gate = Gate::new(tx);
    let start = |gate: &mut Gate| gate.read_with(
        "listpaths", "/".into(), "/".into(), None,
        || |_: RowPermit| unreachable!(),
        |_| Err(std::io::Error::from_raw_os_error(libc::EAGAIN)),
    );
    let landing = || {
        let Event::Rows(rows) = rx.recv_timeout(Duration::from_secs(1)).unwrap() else { panic!("expected rows") };
        *rows
    };
    let same = Requested { path: "/".into(), reload: false };
    start(&mut gate);
    assert!(gate.let_go_rows(&same, Path::new("/")));
    assert!(!gate.reading_paths);
    start(&mut gate);
    assert!(gate.landed(landing()).is_none());
    assert!(gate.reading_paths);
    assert!(gate.landed(landing()).is_some());
    assert!(!gate.reading_paths);
    start(&mut gate);
    gate.abandon();
    assert!(!gate.reading_paths);
    drop(rx);
    start(&mut gate);
    assert!(!gate.reading_paths);
}
