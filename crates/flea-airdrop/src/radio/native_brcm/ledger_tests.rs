use super::*;

const PEER: MacAddr = MacAddr([0x02, 0x11, 0x22, 0x33, 0x44, 1]);

fn held(last: u8) -> Held {
    let mac = MacAddr([0x02, 0x11, 0x22, 0x33, 0x44, last]);
    Held {
        mac,
        registered: true,
        neighbour: Some(mac.link_local()),
    }
}

fn run() -> (tempfile::TempDir, RunDir) {
    let dir = tempfile::tempdir().unwrap();
    let run = RunDir::new(dir.path().join("flea-airdrop"));
    (dir, run)
}

#[test]
fn it_reads_as_it_was_written_and_goes_once_nothing_is_held() {
    let (_dir, run) = run();
    let mut ledger = Ledger::open(&run, 9).unwrap();
    assert!(ledger.held().is_empty());
    assert!(ledger.save(vec![held(1)]));
    let text = run.read(FILE).unwrap();
    let json: serde_json::Value = serde_json::from_str(&text).unwrap();
    let expected = serde_json::json!({"index": 9, "peers": [{
        "mac": PEER.to_string(), "registered": true, "neighbour": "fe80::11:22ff:fe33:4401",
    }]});
    assert_eq!(json, expected);
    drop(ledger);
    let mut ledger = Ledger::open(&run, 9).unwrap();
    assert_eq!(ledger.held(), [held(1)]);
    assert!(ledger.save(Vec::new()));
    assert!(!run.file(FILE).exists());
}

#[test]
fn one_process_holds_it_at_a_time() {
    let (_dir, run) = run();
    let first = Ledger::open(&run, 9).unwrap();
    let error = Ledger::open(&run, 9).err().unwrap();
    assert_eq!(error.kind(), io::ErrorKind::WouldBlock);
    drop(first);
    Ledger::open(&run, 9).unwrap();
}

#[test]
fn an_unchanged_ledger_is_not_written_again() {
    let (_dir, run) = run();
    let mut ledger = Ledger::open(&run, 9).unwrap();
    assert!(ledger.save(vec![held(1)]));
    fs::remove_file(run.file(FILE)).unwrap();
    assert!(ledger.save(vec![held(1)]));
    assert!(!run.file(FILE).exists());
}

#[test]
fn what_makes_no_sense_says_nothing_is_ours_and_is_replaced() {
    let text = |index, peers: Vec<Held>| serde_json::to_vec(&Saved { index, peers }).unwrap();
    let whole = text(9, vec![held(1)]);
    let elsewhere = Held {
        neighbour: Some(Ipv6Addr::LOCALHOST),
        ..held(1)
    };
    let pinned = |last| Held {
        registered: false,
        ..held(last)
    };
    let pins = MAX_PINS as u8;
    let empty = |last| Held {
        neighbour: None,
        ..pinned(last)
    };
    let mut padded = whole.clone();
    padded.resize(MAX_BYTES as usize + 1, b' ');
    for bytes in [
        Vec::new(),
        b"[]".to_vec(),
        whole[..whole.len() / 2].to_vec(),
        [&whole[..], b"x"].concat(),
        text(8, vec![held(1)]),
        text(9, vec![elsewhere]),
        text(9, vec![held(1), held(1)]),
        text(9, (0..=wire::MAX_PEERS as u8).map(held).collect()),
        text(9, (0..=pins).map(pinned).collect()),
        text(9, vec![held(1), empty(2)]),
        text(9, (0..73).map(empty).collect()),
        padded,
    ] {
        let (_dir, run) = run();
        run.write(FILE, &bytes).unwrap();
        let mut ledger = Ledger::open(&run, 9).unwrap();
        let name = String::from_utf8_lossy(&bytes);
        assert!(ledger.held().is_empty(), "{name}");
        assert!(ledger.save(Vec::new()));
        assert!(!run.file(FILE).exists(), "{name}");
    }
    // As much as there can be is not too much.
    let (_dir, run) = run();
    let mut ledger = Ledger::open(&run, 9).unwrap();
    let registered = |last| Held {
        neighbour: None,
        ..held(last)
    };
    let full: Vec<_> = (0..wire::MAX_PEERS as u8).map(registered).collect();
    let full = [full, (100..100 + pins).map(pinned).collect()].concat();
    assert!(ledger.save(full.clone()));
    drop(ledger);
    assert_eq!(full.len(), 72);
    assert!(fs::metadata(run.file(FILE)).unwrap().len() < MAX_BYTES);
    assert_eq!(Ledger::open(&run, 9).unwrap().held(), full);
}

#[test]
fn no_more_is_read_than_shows_that_it_is_too_much() {
    let bytes = read(Path::new("/dev/zero")).unwrap().unwrap();
    assert_eq!(bytes.len() as u64, MAX_BYTES + 1);
    assert!(parse(&bytes).is_err());
}

#[test]
fn a_file_that_will_not_read_is_an_error_and_stays() {
    let (_dir, run) = run();
    // The address space of a process has nothing at 0, so this fails with EIO.
    run.create().unwrap();
    std::os::unix::fs::symlink("/proc/self/mem", run.file(FILE)).unwrap();
    let error = Ledger::open(&run, 9).err().unwrap();
    assert_eq!(error.raw_os_error(), Some(libc::EIO));
    assert!(run.file(FILE).is_symlink());
}
