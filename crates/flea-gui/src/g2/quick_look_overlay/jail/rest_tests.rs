use super::*;
use std::os::unix::net::UnixStream;
use std::time::Instant;

fn picture() -> Arc<RenderImage> {
    Arc::new(RenderImage::new(vec![image::Frame::new(
        image::RgbaImage::new(2, 2),
    )]))
}

fn key(n: u64) -> Answered {
    ((n, n, 0, 0, 0, 0, 0), (2, 2))
}

fn held(key: Answered) -> bool {
    RESTS.lock().unwrap().iter().any(|kept| kept.key == key)
}

fn hold_finished(key: Answered, lead: &Arc<RenderImage>) {
    RESTS.lock().unwrap().push(Arc::new(Rest {
        key,
        lead: Arc::downgrade(lead),
        state: Mutex::new(State::Done(Some(picture()))),
        landed: Condvar::new(),
    }));
}

fn rest_threads() -> usize {
    std::fs::read_dir("/proc/self/task")
        .unwrap()
        .filter_map(|task| std::fs::read_to_string(task.ok()?.path().join("comm")).ok())
        .filter(|name| name.trim() == "flea-preview-re")
        .count()
}

#[test]
fn a_rest_thread_ends_with_its_decode_instead_of_waiting_on_its_lead() {
    let lead = picture();
    let (reader, writer) = UnixStream::pair().unwrap();
    drop(writer);
    follow(key(0x5e57), &lead, OwnedFd::from(reader), (2, 2));
    let deadline = Instant::now() + Duration::from_secs(5);
    while rest_threads() > 0 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    // The lead is still shown, yet no thread stays behind to watch it.
    assert_eq!(rest_threads(), 0);
    assert!(Arc::strong_count(&lead) == 1);
    drop_key(key(0x5e57));
}

#[test]
fn a_claim_lets_go_of_a_finished_rest_whose_lead_is_gone() {
    let gone = picture();
    hold_finished(key(0xc1a1), &gone);
    drop(gone);
    assert!(held(key(0xc1a1)));
    assert!(claim(key(0xc1a2), &|| true).is_none());
    assert!(!held(key(0xc1a1)));
}

#[test]
fn closing_the_card_lets_go_of_a_finished_rest_and_keeps_a_shown_one() {
    let shown = picture();
    let gone = picture();
    hold_finished(key(0xc105), &shown);
    hold_finished(key(0xc106), &gone);
    drop(gone);
    super::super::release_rests();
    assert!(held(key(0xc105)));
    assert!(!held(key(0xc106)));
    let whole = claim(key(0xc105), &|| true);
    assert!(whole.is_some(), "a shown lead still hands over its whole");
    assert!(!held(key(0xc105)));
}
