use super::super::wire;
use super::super::worker::send_pixels;
use super::*;
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::time::Instant;

static TEST_LOCK: Mutex<()> = Mutex::new(());

fn serial() -> std::sync::MutexGuard<'static, ()> {
    TEST_LOCK.lock().unwrap_or_else(|p| p.into_inner())
}

fn picture() -> Arc<RenderImage> {
    Arc::new(RenderImage::new(vec![image::Frame::new(
        image::RgbaImage::new(2, 2),
    )]))
}

fn key(n: u64) -> Answered {
    ((n, n, 0, 0, 0, 0, 0), (2, 2))
}

fn held(key: Answered) -> bool {
    RESTS
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .iter()
        .any(|kept| kept.key == key)
}

fn hold_finished(key: Answered, lead: &Arc<RenderImage>) {
    RESTS
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .push(Arc::new(Rest {
            key,
            lead: Arc::downgrade(lead),
            state: Mutex::new(State::Done(Some(picture()))),
            landed: Condvar::new(),
        }));
}

fn frame() -> wire::View<'static> {
    static PIXELS: [u8; 16] = [9; 16];
    wire::View {
        size: (2, 2),
        delay: image::Delay::from_numer_denom_ms(40, 1),
        bytes: &PIXELS,
    }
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
    let _serial = serial();
    let lead = picture();
    let (reader, writer) = UnixStream::pair().unwrap();
    follow(key(0x5e57), &lead, OwnedFd::from(reader), (2, 2));
    send_pixels(writer.as_raw_fd(), &[frame()], wire::PIXELS).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    let decoded = || {
        RESTS
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .any(|rest| {
                matches!(
                    &*rest.state.lock().unwrap_or_else(|p| p.into_inner()),
                    State::Done(Some(_))
                )
            })
    };
    while !decoded() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(decoded(), "the rest decoded its whole while the lead lives");
    while rest_threads() > 0 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    // The lead is still shown, yet no thread stays behind to watch it.
    assert_eq!(rest_threads(), 0);
    assert_eq!(Arc::strong_count(&lead), 1);
    assert!(claim(key(0x5e57), &|| true).is_some());
}

#[test]
fn a_claim_lets_go_of_a_finished_rest_whose_lead_is_gone() {
    let _serial = serial();
    let gone = picture();
    hold_finished(key(0xc1a1), &gone);
    drop(gone);
    assert!(held(key(0xc1a1)));
    assert!(claim(key(0xc1a2), &|| true).is_none());
    assert!(!held(key(0xc1a1)));
}

#[test]
fn closing_the_card_lets_go_of_a_finished_rest_and_keeps_a_shown_one() {
    let _serial = serial();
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
