use super::*;
use crate::backend::dirsizewatch::TreeWatch;
use crate::backend::testdir::TestDir;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

fn pinned(root: &TestDir, watch: &TreeWatch, folders: usize) -> Pins {
    let mut pins = watch.pins();
    for n in 0..folders {
        watch.arm(&mut pins, &root.dir(&format!("folder-{n}")));
    }
    assert_eq!(pins.watches(), folders);
    pins
}

#[test]
fn a_light_listing_is_dropped_in_place_and_a_heavy_one_leaves_the_caller() {
    let root = TestDir::new("retire-weight");
    let watch = TreeWatch::new();
    let light = Retired::new(vec![pinned(&root, &watch, 3)], Listing::new());
    assert!(!light.heavy());
    light.tear_down();
    assert_eq!(watch.held(), 0, "a light teardown is done on return");

    let heavy = Retired::new(
        vec![pinned(&root, &watch, INLINE_WATCHES + 1)],
        Listing::new(),
    );
    assert!(heavy.heavy());
    heavy.tear_down();
    let deadline = Instant::now() + Duration::from_secs(20);
    while watch.held() != 0 {
        assert!(Instant::now() < deadline, "the retired watches never left");
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn a_large_listing_asks_for_a_trim_and_a_small_one_does_not() {
    let mut listing = Listing::new();
    for n in 0..TRIM_ROWS - 1 {
        listing.push(&format!("{n}"), false);
    }
    assert!(!Retired::new(Vec::new(), listing.clone()).heavy());
    listing.push("last", false);
    assert!(Retired::new(Vec::new(), listing).heavy());
}

fn trim() -> Retired {
    Retired {
        trim: true,
        ..Default::default()
    }
}

fn until(why: &str, done: impl Fn() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !done() {
        assert!(Instant::now() < deadline, "{why}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

// A retirer whose trims this test alone counts, in the state a running thread leaves it.
macro_rules! counted {
    () => {{
        static TRIMS: AtomicUsize = AtomicUsize::new(0);
        static RETIRER: Retirer = Retirer::new(|| {
            TRIMS.fetch_add(1, Ordering::SeqCst);
        });
        (&RETIRER, &TRIMS)
    }};
}

#[test]
fn asks_that_pile_up_share_one_thread_and_one_trim() {
    let (retirer, trims) = counted!();
    // Holding the thread's place keeps every ask queued, however slow this machine is.
    retirer.lock().running = true;
    for _ in 0..500 {
        retirer.take(trim());
    }
    assert!(
        retirer.lock().waiting.is_empty(),
        "a trim alone queues nothing"
    );
    assert_eq!(retirer.lock().threads, 0);
    retirer.serve();
    assert_eq!(trims.load(Ordering::SeqCst), 1);
    assert!(!retirer.lock().running);
    retirer.take(trim());
    until("a later ask trims again", || !retirer.lock().running);
    assert_eq!(trims.load(Ordering::SeqCst), 2);
    assert_eq!(retirer.lock().threads, 2);
}

#[test]
fn old_listings_never_wait_past_the_limit() {
    let (retirer, trims) = counted!();
    retirer.lock().running = true;
    let root = TestDir::new("retire-limit");
    let watch = TreeWatch::new();
    for n in 0..WAITING_LIMIT + 3 {
        let mut pins = watch.pins();
        watch.arm(&mut pins, &root.dir(&format!("folder-{n}")));
        retirer.take(Retired::new(vec![pins], Listing::new()));
    }
    assert_eq!(retirer.lock().waiting.len(), WAITING_LIMIT);
    assert_eq!(watch.held(), WAITING_LIMIT, "the rest left at once");
    retirer.serve();
    assert_eq!(watch.held(), 0);
    assert_eq!(
        trims.load(Ordering::SeqCst),
        0,
        "small listings ask for no trim"
    );
}
