use super::{rotation::Rotation, DURATION, MAX_SIDE, VIDEO};
use flea::ui_logic_media_preview::{
    frame::Event, picture::decode_size, tonemap::Tonemap, tonemap_pace::Pace, transport::Transport,
};
use std::time::Instant;

/// Positions nearer than this count as the same place in the clip.
const SAME_PLACE_MS: i64 = 500;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum PictureState {
    #[default]
    On,
    TrackOff,
    Held,
    Unholding,
}

/// What the loop knows about the open file.
pub(super) struct State {
    pub(super) transport: Transport,
    pub(super) loaded: bool,
    pub(super) video: bool,
    pub(super) duration_ms: i64,
    pub(super) position_ms: i64,
    pub(super) sent_ms: i64,
    pub(super) seeking: Option<i64>,
    pub(super) clip: (i64, i64),
    pub(super) box_size: (u32, u32),
    pub(super) size: (u32, u32),
    pub(super) rotation: Rotation,
    pub(super) tonemap: Tonemap,
    /// Frames sent since the helper started, which the tone map's pace counts against the clip's own.
    pub(super) presented: u64,
    pub(super) pace: Pace,
    /// The pace's wall clock starts here.
    pub(super) origin: Instant,
    /// The CPUs the helper may use, as available_parallelism reports them inside the jail.
    pub(super) cpus: u32,
    /// A short window not caused by the map was logged once.
    pub(super) pace_noted: bool,
    /// The level whose floor was logged, so each floor is logged once.
    pub(super) floor_logged: Option<u32>,
    pub(super) video_track: i64,
    pub(super) audio_track: i64,
    pub(super) picture: PictureState,
    pub(super) vid_offs: u32,
    /// Where a hidden clip goes on: its place when the picture went off, or the newest seek since.
    pub(super) wanted_ms: i64,
}

impl State {
    pub(super) fn new(autoplay: bool) -> Self {
        Self {
            transport: Transport::new(autoplay),
            loaded: false,
            video: false,
            duration_ms: 0,
            position_ms: 0,
            sent_ms: 0,
            seeking: None,
            clip: (0, 0),
            size: (0, 0),
            rotation: Rotation::None,
            box_size: (0, 0),
            tonemap: Tonemap::default(),
            presented: 0,
            pace: Pace::default(),
            origin: Instant::now(),
            cpus: std::thread::available_parallelism().map_or(1, |n| n.get() as u32),
            pace_noted: false,
            floor_logged: None,
            video_track: 0,
            audio_track: 0,
            picture: PictureState::On,
            vid_offs: 0,
            wanted_ms: 0,
        }
    }

    pub(super) fn facts(&self) -> Event {
        Event::Loaded {
            video: self.video,
            duration_ms: self.duration_ms,
        }
    }

    /// Upright source dimensions after rotation, once both clip axes are known.
    pub(super) fn source_size(&self) -> Option<(u32, u32)> {
        let source = (
            self.clip.0.clamp(0, MAX_SIDE) as u32,
            self.clip.1.clamp(0, MAX_SIDE) as u32,
        );
        let (width, height) = self.rotation.dimensions(source);
        (width > 0 && height > 0).then_some((width, height))
    }

    /// Fit upright dimensions so the wire bounds and the host's box apply after rotation.
    pub(super) fn update_size(&mut self) {
        // Under the tone map mpv's dwidth and dheight are the mapped size, and they can arrive one event apart.
        if let Some(size) = self.tonemap.size() {
            self.size = size;
            return;
        }
        let (width, height) = self.source_size().unwrap_or((0, 0));
        self.size = decode_size(width, height, self.box_size.0, self.box_size.1);
    }

    /// A metadata angle that arrives after the clip size refits the upright picture at once.
    pub(super) fn rotate(&mut self, degrees: i64) {
        self.rotation = Rotation::from_degrees(degrees);
        self.update_size();
    }

    pub(super) fn metadata(&mut self, property: u64, value: i64) -> Option<Event> {
        let before = self.facts();
        match property {
            DURATION => self.duration_ms = value,
            VIDEO => self.video = value > 0,
            _ => return None,
        }
        (self.loaded && self.facts() != before).then(|| self.facts())
    }

    pub(super) fn picture_active(&self) -> bool {
        !matches!(self.picture, PictureState::TrackOff | PictureState::Held)
    }
    pub(super) fn picture_cmd(&mut self, on: bool, paused: bool) -> Option<(&'static str, String)> {
        if on {
            return match self.picture {
                PictureState::TrackOff => {
                    self.picture = PictureState::On;
                    Some(("vid", self.vid_arg()))
                }
                PictureState::Held => {
                    self.picture = PictureState::Unholding;
                    Some(("pause", "no".into()))
                }
                PictureState::On | PictureState::Unholding => None,
            };
        }
        if !self.video || !self.picture_active() {
            return None;
        }
        self.wanted_ms = self.seeking.unwrap_or(self.position_ms);
        if self.audio_track > 0 {
            self.picture = PictureState::TrackOff;
            self.vid_offs += 1;
            return Some(("vid", "no".into()));
        }
        (!paused || self.picture == PictureState::Unholding).then(|| {
            self.picture = PictureState::Held;
            ("pause", "yes".into())
        })
    }

    pub(super) fn video_event(&mut self, id: i64) -> Option<Event> {
        if id > 0 {
            self.video_track = id;
            self.vid_offs = 0;
        } else if self.picture == PictureState::TrackOff || self.vid_offs > 0 {
            self.vid_offs = self.vid_offs.saturating_sub(1);
            return None;
        }
        self.metadata(VIDEO, id)
    }
    pub(super) fn pause_event(&mut self, paused: bool) -> Option<Event> {
        match self.picture {
            PictureState::Held => None,
            PictureState::Unholding => {
                if !paused {
                    self.picture = PictureState::On;
                }
                None
            }
            PictureState::On | PictureState::TrackOff => self.transport.paused(paused),
        }
    }
    pub(super) fn user_pause(&mut self, native_paused: bool) -> Option<Event> {
        let held = matches!(self.picture, PictureState::Held | PictureState::Unholding);
        if held {
            self.picture = PictureState::On;
        }
        self.transport.pause();
        (held && native_paused)
            .then(|| self.transport.paused(true))
            .flatten()
    }
    pub(super) fn seek_done(&mut self, paused: bool, eof: bool, at_end: bool) -> Option<Event> {
        let held = self.picture == PictureState::Held;
        if held && at_end {
            self.picture = PictureState::On;
        }
        let live = !held || at_end;
        self.transport
            .seek_completed(paused && live, eof && live, at_end)
    }
    fn vid_arg(&self) -> String {
        if self.video_track > 0 {
            self.video_track.to_string()
        } else {
            "auto".into()
        }
    }
    /// Where a clip with picture left goes on, or None at its end; mpv alone falls back to where the sound ended.
    pub(super) fn place_left(&self, pos_ms: i64) -> Option<i64> {
        let place = self.wanted_ms.max(pos_ms);
        (self.duration_ms > 0 && place + SAME_PLACE_MS < self.duration_ms).then_some(place)
    }
    /// A time mpv reports from its fall to the sound's end is no place the clip plays.
    pub(super) fn behind(&self, pos_ms: i64) -> bool {
        self.picture != PictureState::On && pos_ms + SAME_PLACE_MS < self.wanted_ms
    }
    pub(super) fn short_end_hold(&mut self, pos_ms: i64, both: bool) -> Option<String> {
        if self.picture != PictureState::TrackOff || !both {
            return None;
        }
        let place = self.place_left(pos_ms)?;
        let mut probe = self.transport;
        // A seek past the sound can still be open here, so the probe closes it before it judges the end.
        if probe.seek_completed(true, true, false) != Some(Event::Ended) {
            return None;
        }
        self.transport.ended(false);
        self.picture = PictureState::Held;
        (self.wanted_ms, self.position_ms) = (place, place);
        Some(self.vid_arg())
    }
    pub(super) fn eof_event(&mut self, ended: bool) -> Option<Event> {
        if self.picture == PictureState::Held {
            return None;
        }
        if ended && self.picture == PictureState::Unholding {
            self.picture = PictureState::On;
        }
        self.transport.ended(ended)
    }
}
