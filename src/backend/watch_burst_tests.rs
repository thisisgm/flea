use super::*;

// Sample input: one event on a watch with no name, 16 bytes.
fn event(wd: i32, mask: u32) -> Vec<u8> {
    let mut out = wd.to_ne_bytes().to_vec();
    out.extend_from_slice(&mask.to_ne_bytes());
    out.extend_from_slice(&[0; 8]);
    out
}

// A change and a delete in separate reads of one round name what a single read of both would.
#[test]
fn reads_merged_into_one_round_lose_no_watch() {
    let mut round = Burst::default();
    for (wd, mask) in [
        (3, IN_CREATE),
        (4, IN_UNMOUNT),
        (4, IN_CREATE),
        (5, IN_CREATE),
        (-1, IN_Q_OVERFLOW),
    ] {
        round.add(&event(wd, mask));
    }
    let (tx, rx) = crate::backend::events::channel();
    assert!(round.send(&tx, false));
    assert!(matches!(rx.try_recv(), Ok(Event::Changed(3))));
    assert!(matches!(rx.try_recv(), Ok(Event::Unmounted(4))));
    assert!(matches!(rx.try_recv(), Ok(Event::Changed(5))));
    assert!(matches!(rx.try_recv(), Ok(Event::WatchOverflow { peek: false })));
    assert!(rx.try_recv().is_err());
}

// Every watch names itself many times across the reads of one round, and each answers once with its strongest word.
#[test]
fn a_round_over_thousands_of_watches_names_each_once() {
    const WATCHES: i32 = 16_000;
    let mut round = Burst::default();
    for mask in [IN_CREATE, IN_MOVE_SELF, IN_CREATE] {
        for wd in 0..WATCHES {
            round.add(&event(wd, if wd % 2 == 0 { mask } else { IN_CREATE }));
        }
    }
    assert_eq!(round.said.len(), WATCHES as usize);
    let (changed, unmounted, vanished) = round.settled();
    assert!(changed.iter().copied().eq((1..WATCHES).step_by(2)));
    assert!(vanished.iter().copied().eq((0..WATCHES).step_by(2)));
    assert!(unmounted.is_empty());
}

// The pause queues far more than one buffer; the round after it answers once for the folder and leaves nothing unread.
#[test]
fn a_copy_that_queues_many_buffers_answers_one_change_a_round() {
    let dir = crate::backend::testdir::TestDir::new("watch-rounds");
    let (tx, rx) = crate::backend::events::channel();
    let mut watch = Watch::start(tx);
    watch.begin(dir.path());
    watch.commit(Vec::new());
    let wd = watch.wd;
    std::fs::write(dir.path().join("first"), b"").unwrap();
    assert!(
        matches!(rx.recv_timeout(COALESCE * 5), Ok(crate::backend::events::Event::Changed(at)) if at == wd)
    );
    for row in 0..2000 {
        std::fs::write(
            dir.path()
                .join(format!("a-name-long-enough-to-fill-the-buffer-{row}")),
            b"",
        )
        .unwrap();
    }
    let mut rounds = 0;
    while rx.recv_timeout(COALESCE * 5).is_ok() {
        rounds += 1;
    }
    // 4,000 events of 64 bytes are 31 buffers, and each used to be a round of its own.
    assert!((1..=10).contains(&rounds), "{rounds} rounds");
}
