//! One media subject's player: it drives a decoder through the backend seam and projects status, frame and strip.
use super::engine::{Backend, FrameSlot, Incoming, Playback as Decoder, Request};
use super::mpris::{self, Mpris};
use super::sound::MediaSound;
use super::view::Shown;
use flea::ui_logic_media_preview::frame::{Command, Event, Failure};
use flea::ui_logic_media_preview::player::{Media, Playback, Player, Status};
use flea::ui_logic_media_preview::session::{Remote, Session};
use flea::ui_logic_media_preview::strip::{Level, Scrub};
use gpui::{App, Context, RenderImage, Task};

mod atlas;
mod controls;
pub(crate) mod hide;
mod publish;
use std::{
    cell::RefCell,
    path::PathBuf,
    rc::{Rc, Weak},
    sync::Arc,
};

/// What the host hands the player for one subject.
#[derive(Clone, Debug, PartialEq)]
pub struct Subject {
    pub path: PathBuf,
    pub video: bool,
    /// The picture area in device pixels, so the helper never decodes past what is drawn.
    pub box_w: u32,
    pub box_h: u32,
    /// Quick Look starts playing; the column's explicit Play does too, since its press built the player.
    pub autoplay: bool,
}

/// Turns the idle inhibitor on or off; a stand-in until the window's inhibitor seam lands.
pub type Inhibit = Rc<dyn Fn(bool, &mut App)>;

pub struct MediaPlayer {
    backend: Rc<dyn Backend>,
    pub subject: Option<Subject>,
    decoder: Option<Box<dyn Decoder>>,
    frames: Option<Arc<FrameSlot>>,
    /// The newest picture; the previous subject's stays up until the next one's first frame replaces it.
    pub frame: Option<Arc<RenderImage>>,
    /// What the picture area uploaded; its paint frees a replaced picture, and close, hide and drop free the rest.
    pub painted: Shown,
    /// Bumped per subject, so a late record from the one before is ignored.
    generation: u64,
    /// Generation of the shown frame, so a stale picture is known as one.
    pub frame_generation: u64,
    /// Upright video source pixels from the helper, once known.
    pub source_size: Option<(u32, u32)>,
    /// The box changed and no post-resize frame has answered it yet, holding the pre-resize frame size.
    pub resizing: Option<Option<(u32, u32)>>,
    pub state: Player,
    pub position: i64,
    pub duration: i64,
    transport: RefCell<Weak<RefCell<super::strip::StripCache>>>,
    /// Inline video returns to its poster; Quick Look holds its final frame and clock.
    pub rewind_on_end: bool,
    seeked: bool,
    session: Session,
    mpris: Option<Mpris>,
    remote: Option<(async_channel::Sender<Remote>, Task<()>)>,
    inhibit: Option<Inhibit>,
    awake: bool,
    scrub: Scrub,
    level: Level,
    feed: Option<Task<()>>,
    hide: hide::PictureGate,
    /// Path of the MPRIS helper, the environment's unless a test names one.
    pub mpris_program: PathBuf,
}

impl MediaPlayer {
    pub fn new(backend: Rc<dyn Backend>, inhibit: Option<Inhibit>, cx: &mut Context<Self>) -> Self {
        cx.observe_global::<MediaSound>(|this, cx| this.follow_sound(cx))
            .detach();
        // A host may drop the player without closing it; the decoder goes with its handle, the rest goes here.
        cx.on_release(|this, cx| {
            if let (true, Some(inhibit)) = (this.awake, this.inhibit.as_ref()) {
                inhibit(false, cx);
            }
            atlas::release_painted(&this.painted, this.frame.as_ref(), cx);
        })
        .detach();
        Self {
            backend,
            subject: None,
            decoder: None,
            frames: None,
            frame: None,
            painted: Shown::default(),
            generation: 0,
            frame_generation: 0,
            source_size: None,
            resizing: None,
            state: Player::default(),
            position: 0,
            duration: 0,
            transport: RefCell::default(),
            rewind_on_end: false,
            seeked: false,
            session: Session::default(),
            mpris: None,
            remote: None,
            inhibit,
            awake: false,
            scrub: Scrub::default(),
            level: Level::default(),
            feed: None,
            hide: hide::PictureGate::default(),
            mpris_program: mpris::program(std::env::var_os(mpris::HELPER_ENV)),
        }
    }

    /// The current subject's number; a frame from an earlier one has a lower `frame_generation`.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn status(&self) -> Status {
        self.state.status()
    }

    /// Starts a subject, keeping the last picture up until the new one draws.
    pub fn open(&mut self, subject: Subject, cx: &mut Context<Self>) {
        if self.subject.as_ref() == Some(&subject) {
            return;
        }
        self.end(cx);
        self.generation += 1;
        let request = Request {
            path: subject.path.clone(),
            box_w: subject.box_w.max(1),
            box_h: subject.box_h.max(1),
            audio: true,
            autoplay: subject.autoplay,
        };
        self.state = Player {
            media: Media::Loading,
            has_video: subject.video,
            ..Player::default()
        };
        self.subject = Some(subject);
        match self.backend.start(&request) {
            Ok((mut decoder, feed)) => {
                let sound = MediaSound::get(cx);
                decoder.send(Command::Mute(sound.muted));
                decoder.send(Command::Gain(sound.gain()));
                self.decoder = Some(decoder);
                self.frames = Some(feed.frames.clone());
                let generation = self.generation;
                self.feed = Some(cx.spawn(async move |this, cx| {
                    while let Ok(incoming) = feed.incoming.recv().await {
                        let alive =
                            this.update(cx, |this, cx| this.receive(generation, incoming, cx));
                        if !matches!(alive, Ok(true)) {
                            break;
                        }
                    }
                }));
            }
            Err(error) => {
                eprintln!("flea-gui: {error}");
                self.state.failed = true;
            }
        }
        cx.notify();
    }

    /// Resizes the existing decoder while preserving its play state, position and held frame.
    pub fn resize(&mut self, width: u32, height: u32) {
        let (width, height) = (
            width.clamp(1, flea::ui_logic_media_preview::frame::MAX_WIDTH),
            height.clamp(1, flea::ui_logic_media_preview::frame::MAX_HEIGHT),
        );
        let Some(subject) = self.subject.as_mut().filter(|subject| subject.video) else {
            return;
        };
        if (subject.box_w, subject.box_h) == (width, height) {
            return;
        }
        subject.box_w = width;
        subject.box_h = height;
        let prior = (self.frame_generation == self.generation)
            .then(|| self.frame.as_deref().map(frame_pixels))
            .flatten();
        self.resizing = Some(prior);
        self.send(Command::Resize(width, height));
    }

    /// Ends the subject: the decoder, the MPRIS player and the inhibitor go; the picture leaves the atlas.
    pub fn close(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        self.end(cx);
        self.subject = None;
        let frame = self.frame.take();
        atlas::release_painted(&self.painted, frame.as_ref(), cx);
        self.state = Player::default();
        cx.notify();
    }

    fn end(&mut self, cx: &mut Context<Self>) {
        self.feed = None;
        self.decoder = None;
        self.frames = None;
        self.source_size = None;
        self.resizing = None;
        self.mpris = None;
        self.remote = None;
        self.session = Session::default();
        self.position = 0;
        self.duration = 0;
        if self.scrub.active {
            self.scrub = Scrub::default();
        }
        if self.level.pressing {
            MediaSound::update(cx, |sound| self.level.destroyed(sound));
        }
        self.hide.reset(&self.painted);
        self.set_awake(false, cx);
    }

    /// The process ids behind this player, for a memory probe.
    pub fn pids(&self) -> Vec<u32> {
        self.decoder
            .as_ref()
            .map_or_else(Vec::new, |decoder| decoder.pids())
    }

    fn send(&mut self, command: Command) {
        if let Some(decoder) = self.decoder.as_mut() {
            decoder.send(command);
        }
    }

    /// Pushes the shared sound to this decoder; the global's observer calls it on every change.
    pub fn follow_sound(&mut self, cx: &mut Context<Self>) {
        let sound = MediaSound::get(cx);
        self.send(Command::Mute(sound.muted));
        self.send(Command::Gain(sound.gain()));
        cx.notify();
    }

    pub(crate) fn track_transport(&self, strip: Option<&Rc<RefCell<super::strip::StripCache>>>) {
        *self.transport.borrow_mut() = strip.map_or_else(Weak::new, Rc::downgrade);
    }

    fn position_changed(&mut self, ms: i64) -> bool {
        if self.state.has_video && self.state.media == Media::Ended {
            return false;
        }
        let old = std::mem::replace(&mut self.position, ms);
        let Some(strip) = self.transport.borrow().upgrade() else {
            return false;
        };
        let Some(seek) = strip.borrow().seek else {
            return false;
        };
        let width = f32::from(seek.size.width);
        let pixel =
            |ms| (width * flea::ui_logic_media_preview::strip::fraction(ms, self.duration)).round();
        old.max(0) / 1000 != ms.max(0) / 1000 || (!self.scrub.active && pixel(old) != pixel(ms))
    }

    fn receive(&mut self, generation: u64, incoming: Incoming, cx: &mut Context<Self>) -> bool {
        if generation != self.generation {
            return false;
        }
        match incoming {
            Incoming::Frame => {
                if let Some(frame) = self.frames.as_ref().and_then(|slot| slot.take()) {
                    let got = frame_pixels(&frame);
                    self.replace_frame(frame, cx);
                    self.frame_generation = generation;
                    if crate::preview_quality::resize_answered(self, got) {
                        self.resizing = None;
                    }
                    if self.state.media == Media::Loading {
                        self.state.media = Media::Buffered;
                    }
                    self.note_frame(cx);
                }
            }
            Incoming::Event(Event::Position(ms)) => {
                if !self.position_changed(ms) {
                    return true;
                }
            }
            Incoming::Event(event) => self.event(event, cx),
            Incoming::Closed => {
                // A helper that ends while its decoder is still wanted died, so the player fails rather than plays on.
                if self.decoder.is_some() {
                    self.event(Event::Failed(Failure::Helper), cx);
                }
                cx.notify();
                return false;
            }
        }
        cx.notify();
        true
    }

    #[cfg(test)]
    pub(crate) fn test_event(&mut self, event: Event, cx: &mut Context<Self>) {
        self.event(event, cx);
    }

    fn event(&mut self, event: Event, cx: &mut Context<Self>) {
        match event {
            Event::Loaded { video, duration_ms } => {
                self.state.has_video = video;
                self.duration = duration_ms;
                if self.state.media == Media::Loading {
                    self.state.media = Media::Loaded;
                }
            }
            Event::Source { width, height } => {
                self.source_size = Some((width, height));
            }
            Event::Playing => {
                self.state.playback = Playback::Playing;
                // The helper rewound a Play at the end, so the clip is no longer at its end.
                if self.state.media == Media::Ended {
                    self.state.media = Media::Buffered;
                }
            }
            Event::Paused => self.state.playback = Playback::Paused,
            Event::Stopped => {
                self.state.playback = Playback::Stopped;
                self.position = 0;
            }
            Event::Position(_) => return,
            Event::Seeked(ms) => {
                self.position = ms;
                self.seeked = true;
                // A seek leaves the end, so the frame it lands on draws again.
                if self.state.media == Media::Ended {
                    self.state.media = Media::Buffered;
                }
            }
            Event::Ended => {
                self.state.media = Media::Ended;
                self.state.playback = Playback::Stopped;
                if self.state.has_video && self.rewind_on_end {
                    self.position = 0;
                    // Stop pauses and rewinds the decoder so the poster replaces the held picture.
                    self.send(Command::Stop);
                } else if self.duration > 0 {
                    self.position = self.duration;
                }
            }
            Event::Failed(_) => {
                self.state.failed = true;
                self.state.playback = Playback::Stopped;
                self.decoder = None;
            }
        }
        self.session.playback_changed(self.state.playback);
        self.set_awake(self.state.keeps_awake() && !self.picture_off(), cx);
        self.publish(cx);
    }
}

fn frame_pixels(frame: &RenderImage) -> (u32, u32) {
    let size = frame.size(0);
    (size.width.0 as u32, size.height.0 as u32)
}

#[cfg(test)]
#[gpui::test]
fn position_notifies_only_for_visible_clock_or_seek_changes(cx: &mut gpui::TestAppContext) {
    use gpui::{point, px, size, AppContext, Bounds};
    let player = cx.new(|cx| {
        MediaPlayer::new(
            Rc::new(super::sandbox::Sandbox::current().unwrap()),
            None,
            cx,
        )
    });
    player.update(cx, |player, _| {
        player.duration = 10_000;
        assert!(!player.position_changed(100));
        let strip = Rc::new(RefCell::new(super::strip::StripCache::default()));
        player.track_transport(Some(&strip));
        assert!(!player.position_changed(200));
        strip.borrow_mut().seek = Some(Bounds::new(point(px(0.), px(0.)), size(px(10.), px(4.))));
        assert!(!player.position_changed(300));
        assert!(player.position_changed(600));
        assert!(player.position_changed(1_000));
        player.scrub.active = true;
        assert!(!player.position_changed(1_600));
        assert!(player.position_changed(2_000));
        drop(strip);
        assert!(!player.position_changed(3_000));
        assert_eq!(player.position, 3_000);
    });
}
