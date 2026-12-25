//! Hidden clips on real libmpv: sound that ends before the picture must not move the clip's place.
use super::{mpv, mpv_api::Api, Options, Output};
use flea::ui_logic_media_preview::frame::{parse_header, Command, Event, Record, HEADER};
use std::io::{self, Write};
use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Twenty seconds of picture with one keyframe, and sound for the first three.
const CLIP: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/e2e_gui/pv3_helper/short-sound.mp4"
);
const PATIENCE: Duration = Duration::from_secs(20);
const SETTLE: Duration = Duration::from_millis(800);
/// A place may differ from the wanted one by a frame or two of the 10 fps clip.
const NEAR_MS: i64 = 250;

enum Seen {
    Event(Event),
    Frame,
}

/// The helper flushes after each whole record, so one flush is one record.
struct Sink {
    bytes: Vec<u8>,
    seen: Sender<Seen>,
}

impl Write for Sink {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        let (header, body) = self.bytes.split_at(HEADER);
        let seen = match parse_header(header.try_into().unwrap()).unwrap() {
            Record::Frame { .. } => Seen::Frame,
            Record::Event { .. } => {
                Seen::Event(Event::parse(std::str::from_utf8(body).unwrap()).unwrap())
            }
        };
        self.bytes.clear();
        let _ = self.seen.send(seen);
        Ok(())
    }
}

/// The helper's own loop on the clip, with the wire's two ends in the test's hands.
struct Helper {
    commands: SyncSender<Command>,
    wake: SyncSender<()>,
    seen: Receiver<Seen>,
    thread: JoinHandle<Result<(), String>>,
    position: i64,
    frames: usize,
}

impl Helper {
    fn start() -> Option<Self> {
        if let Err(error) = Api::load() {
            eprintln!("SKIP hidden clip on libmpv: {error}");
            return None;
        }
        let (commands, received) = mpsc::sync_channel(32);
        let (wake, notified) = mpsc::sync_channel(1);
        let (sender, seen) = mpsc::channel();
        let notify = wake.clone();
        let thread = std::thread::spawn(move || {
            let options = Options {
                box_w: 64,
                box_h: 36,
                audio: false,
                autoplay: true,
            };
            let mut out = Output {
                out: Box::new(Sink {
                    bytes: Vec::new(),
                    seen: sender,
                }),
                started: Instant::now(),
                first_frame: true,
            };
            mpv::run(&options, CLIP, &mut out, &received, notify, &notified)
        });
        let mut helper = Self {
            commands,
            wake,
            seen,
            thread,
            position: 0,
            frames: 0,
        };
        helper.until(
            "the first position",
            |event| matches!(event, Event::Position(ms) if *ms > 0),
        );
        Some(helper)
    }

    fn send(&self, command: Command) {
        self.commands.send(command).unwrap();
        let _ = self.wake.try_send(());
    }

    fn next(&mut self, wait: Duration) -> Option<Event> {
        match self.seen.recv_timeout(wait).ok()? {
            Seen::Frame => {
                self.frames += 1;
                None
            }
            Seen::Event(event) => {
                if let Event::Position(ms) | Event::Seeked(ms) = event {
                    self.position = ms;
                }
                Some(event)
            }
        }
    }

    fn until(&mut self, what: &str, reached: impl Fn(&Event) -> bool) {
        let deadline = Instant::now() + PATIENCE;
        while let Some(left) = deadline.checked_duration_since(Instant::now()) {
            if self.next(left).is_some_and(|event| reached(&event)) {
                return;
            }
        }
        panic!("{what} never came; the clip is at {} ms", self.position);
    }

    /// Every event but positions that arrives in `time`.
    fn listen(&mut self, time: Duration) -> Vec<Event> {
        let deadline = Instant::now() + time;
        let mut events = Vec::new();
        while let Some(left) = deadline.checked_duration_since(Instant::now()) {
            events.extend(
                self.next(left)
                    .filter(|event| !matches!(event, Event::Position(_))),
            );
        }
        events
    }

    fn play_from(&mut self, target: i64) {
        self.send(Command::Seek(target));
        self.until("the seek", |event| *event == Event::Seeked(target));
        self.play_to(target + 300);
    }

    fn play_to(&mut self, place: i64) {
        self.until(
            "the place to play to",
            |event| matches!(event, Event::Position(ms) if *ms >= place),
        );
    }

    /// Hides the clip past its sound's end: it must wait at its place and tell the window nothing.
    fn hide_and_hold(&mut self) {
        let place = self.position;
        self.send(Command::Picture(false));
        assert_eq!(self.listen(SETTLE), [], "a hold is not news");
        self.near(place, "held");
        let (held, frames) = (self.position, self.frames);
        assert_eq!(self.listen(SETTLE), []);
        assert_eq!((self.position, self.frames), (held, frames), "it waits");
    }

    /// Shows the clip again: it must play on from `place`, with pictures and without a word.
    fn show_and_play_on(&mut self, place: i64) {
        let frames = self.frames;
        self.send(Command::Picture(true));
        assert_eq!(self.listen(SETTLE), [], "the return is not news");
        assert!(
            self.position > place && self.position < place + 2_000,
            "returned at {place} ms, then played at {} ms",
            self.position
        );
        assert!(self.frames > frames + 2, "the picture moves again");
    }

    fn near(&self, place: i64, what: &str) {
        assert!(
            (self.position - place).abs() <= NEAR_MS,
            "{what} at {} ms, wanted {place} ms",
            self.position
        );
    }

    fn quit(self) {
        self.send(Command::Quit);
        assert_eq!(self.thread.join().unwrap(), Ok(()));
    }
}

// Played, not seeked, to its place: mpv falls back only to a sound that it played to the end.
#[test]
fn hiding_after_the_sound_ended_keeps_the_place() {
    let Some(mut helper) = Helper::start() else {
        return;
    };
    helper.play_to(8_000);
    let place = helper.position;
    helper.hide_and_hold();
    helper.show_and_play_on(place);
    helper.quit();
}

#[test]
fn a_second_hide_after_the_return_keeps_its_place() {
    let Some(mut helper) = Helper::start() else {
        return;
    };
    helper.send(Command::Picture(false));
    assert_eq!(helper.listen(Duration::from_millis(3_800)), []);
    helper.near(3_000, "held where the sound ended");
    helper.show_and_play_on(3_000);
    helper.play_to(4_500);
    let place = helper.position;
    helper.hide_and_hold();
    helper.show_and_play_on(place);
    helper.quit();
}

#[test]
fn a_hidden_seek_past_the_sound_holds_at_its_target() {
    let Some(mut helper) = Helper::start() else {
        return;
    };
    helper.send(Command::Picture(false));
    helper.listen(Duration::from_millis(300));
    helper.send(Command::Seek(10_000));
    let news = helper.listen(SETTLE);
    assert_eq!(news, [Event::Seeked(10_000), Event::Playing]);
    helper.near(10_000, "held");
    assert_eq!(helper.listen(SETTLE), []);
    helper.near(10_000, "still held");
    helper.show_and_play_on(10_000);
    helper.quit();
}

#[test]
fn a_hidden_seek_past_the_sound_keeps_the_users_pause() {
    let Some(mut helper) = Helper::start() else {
        return;
    };
    helper.send(Command::Picture(false));
    helper.listen(Duration::from_millis(300));
    helper.send(Command::Pause);
    helper.until("the pause", |event| *event == Event::Paused);
    helper.send(Command::Seek(10_000));
    helper.until("the seek", |event| *event == Event::Seeked(10_000));
    helper.listen(SETTLE);
    helper.send(Command::Picture(true));
    assert!(!helper.listen(SETTLE).contains(&Event::Playing));
    helper.near(10_000, "paused");
    helper.send(Command::Play);
    helper.until("play", |event| *event == Event::Playing);
    helper.listen(SETTLE);
    assert!(helper.position > 10_000 && helper.position < 12_000);
    helper.quit();
}

#[test]
fn a_pause_while_held_draws_the_picture_of_its_place() {
    let Some(mut helper) = Helper::start() else {
        return;
    };
    helper.play_from(7_700);
    let place = helper.position;
    helper.hide_and_hold();
    let frames = helper.frames;
    helper.send(Command::Pause);
    assert_eq!(helper.listen(SETTLE), [Event::Paused]);
    assert!(helper.frames > frames, "the paused picture is sent");
    helper.near(place, "paused");
    helper.quit();
}
