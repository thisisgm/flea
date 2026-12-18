//! What the window does with a worker's answers, from a fake worker on a fresh socket: the honest ones pass and every other one is refused.
use super::answer::{receive, Heard};
use super::fdpass;
use super::forkjail::SUCCEEDED;
use super::wire::{self, View};
use super::worker::{
    send_pixels, FROZEN, F_ADD_SEALS, F_SEAL_SEAL, MFD_ALLOW_SEALING, MFD_CLOEXEC,
};
use image::Delay;
use std::ffi::{c_char, c_int, c_uint};
use std::fs::File;
use std::io::Write;
use std::os::fd::{AsRawFd, FromRawFd, RawFd};

unsafe extern "C" {
    fn memfd_create(name: *const c_char, flags: c_uint) -> c_int;
    fn fcntl(fd: c_int, command: c_int, ...) -> c_int;
}

const TARGET: (u32, u32) = (4, 3);
static PIXELS: [u8; 48] = [9; 48];

fn frame(size: (u32, u32)) -> View<'static> {
    View {
        size,
        delay: Delay::from_numer_denom_ms(40, 1),
        bytes: &PIXELS[..size.0 as usize * size.1 as usize * 4],
    }
}

// What `receive` hears once the fake worker has sent everything and hung up; Err is the refusal's reason.
fn heard(lead: bool, worker: impl FnOnce(RawFd)) -> Result<Heard, &'static str> {
    let (mine, theirs) = fdpass::pair().unwrap();
    worker(theirs.as_raw_fd());
    drop(theirs);
    receive(&mine, TARGET, &|| true, lead).map_err(|(_, why)| why)
}

fn frames(heard: Result<Heard, &'static str>) -> (usize, bool) {
    match heard {
        Ok(Heard::Whole(image, exact)) => (image.frame_count(), exact),
        Ok(Heard::Lead(image)) => (image.frame_count(), false),
        Err(why) => panic!("refused: {why}"),
    }
}

#[test]
fn a_sealed_answer_is_the_picture() {
    let answer = heard(false, |fd| {
        send_pixels(fd, &[frame(TARGET)], wire::PIXELS).unwrap();
        fdpass::send(fd, &[SUCCEEDED], &[]).unwrap();
    });
    assert_eq!(frames(answer), (1, false));
}

// A memfd holding `bytes` and `length` long in all, sealed like the worker's answers when `seal` holds.
fn memfd(bytes: &[u8], length: u64, seal: bool) -> File {
    // SAFETY: a NUL-terminated name and memfd_create's own flags.
    let raw = unsafe { memfd_create(c"answer".as_ptr(), MFD_CLOEXEC | MFD_ALLOW_SEALING) };
    assert!(raw >= 0, "memfd_create failed");
    // SAFETY: a fresh descriptor nothing else owns.
    let mut memfd = unsafe { File::from_raw_fd(raw) };
    memfd.write_all(bytes).unwrap();
    memfd.set_len(length).unwrap();
    // SAFETY: fcntl on a descriptor this function owns, with an integer argument.
    assert!(!seal || unsafe { fcntl(memfd.as_raw_fd(), F_ADD_SEALS, FROZEN | F_SEAL_SEAL) } == 0);
    memfd
}

#[test]
fn the_same_bytes_pass_sealed_and_are_refused_unsealed() {
    let mut bytes = wire::layout(&[frame(TARGET)]).unwrap();
    bytes.extend_from_slice(&PIXELS);
    let answer = |seal| {
        heard(false, |fd| {
            let memfd = memfd(&bytes, bytes.len() as u64, seal);
            fdpass::send(fd, &[wire::PIXELS], &[memfd.as_raw_fd()]).unwrap();
        })
    };
    assert_eq!(frames(answer(true)), (1, false));
    assert_eq!(answer(false).err(), Some("the answer failed its checks"));
}

#[test]
fn a_lead_of_two_frames_is_refused() {
    let answer = heard(true, |fd| {
        send_pixels(fd, &[frame(TARGET), frame(TARGET)], wire::LEAD).unwrap();
    });
    assert_eq!(answer.err(), Some("the lead failed its checks"));
}

#[test]
fn an_unknown_answer_is_refused() {
    let answer = heard(false, |fd| fdpass::send(fd, b"?", &[]).unwrap());
    assert_eq!(answer.err(), Some("the worker sent an unknown answer"));
}

#[test]
fn chunks_and_end_are_the_whole_animation() {
    let animation = |fd| {
        send_pixels(fd, &[frame(TARGET)], wire::LEAD).unwrap();
        send_pixels(fd, &[frame(TARGET), frame((2, 2))], wire::CHUNK).unwrap();
        send_pixels(fd, &[frame((1, 1))], wire::CHUNK).unwrap();
        fdpass::send(fd, &[wire::END], &[]).unwrap();
    };
    assert_eq!(
        frames(heard(true, animation)),
        (1, false),
        "the lead comes first"
    );
    assert_eq!(frames(heard(false, animation)), (3, true));
}

#[test]
fn chunks_past_the_frame_bound_together_are_refused() {
    let each: Vec<View> = (0..=wire::MAX_FRAMES / 2).map(|_| frame((1, 1))).collect();
    let answer = heard(false, |fd| {
        send_pixels(fd, &each, wire::CHUNK).unwrap();
        send_pixels(fd, &each, wire::CHUNK).unwrap();
        fdpass::send(fd, &[wire::END], &[]).unwrap();
    });
    assert_eq!(
        answer.err(),
        Some("the animation is past one answer's frame bound")
    );
}

#[test]
fn a_chunk_spanning_past_the_byte_bound_is_refused_before_its_copy() {
    // Sparse, so the test holds no gigabyte; read_frames would refuse it too, but the bound must come first.
    let answer = heard(false, |fd| {
        let memfd = memfd(b"FLPX", wire::MAX_ANSWER_BYTES + 1, true);
        fdpass::send(fd, &[wire::CHUNK], &[memfd.as_raw_fd()]).unwrap();
    });
    assert_eq!(
        answer.err(),
        Some("the animation spans past one answer's byte bound")
    );
}

#[test]
fn chunks_spanning_past_the_byte_bound_only_together_are_refused() {
    // The second chunk alone sits at the bound, so only the running sum refuses it before read_frames would.
    let alone = heard(false, |fd| {
        let memfd = memfd(b"FLPX", wire::MAX_ANSWER_BYTES, true);
        fdpass::send(fd, &[wire::CHUNK], &[memfd.as_raw_fd()]).unwrap();
    });
    assert_eq!(
        alone.err(),
        Some("a chunk failed its checks"),
        "a lone chunk at the bound passes the byte check"
    );
    let answer = heard(false, |fd| {
        send_pixels(fd, &[frame(TARGET)], wire::CHUNK).unwrap();
        let memfd = memfd(b"FLPX", wire::MAX_ANSWER_BYTES, true);
        fdpass::send(fd, &[wire::CHUNK], &[memfd.as_raw_fd()]).unwrap();
    });
    assert_eq!(
        answer.err(),
        Some("the animation spans past one answer's byte bound")
    );
}
