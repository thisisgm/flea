//! The libmpv arm: one thread drains commands and events and renders BGRx frames into one reused buffer.
use super::mpv_api::{Event as MpvEvent, *};
use super::{opaque, Options, Output};
use flea::ui_logic_media_preview::frame::{Command, Event, Failure};
use flea::ui_logic_media_preview::tonemap::{stall_due, STALL};
use std::ffi::{c_int, c_void};
use std::ptr;
use std::sync::mpsc::{Receiver, SyncSender};
use std::time::{Duration, Instant};

#[path = "mpv_state.rs"]
mod state;
use state::{PictureState, State};

#[path = "mpv_rotation.rs"]
mod rotation;

#[path = "mpv_render.rs"]
mod render;
use render::{frame_due, render};

#[path = "mpv_property.rs"]
mod properties;
use properties::{hold_short_end, picture, property};

#[path = "mpv_filter.rs"]
mod filter;
use filter::{drop_filter, moving, pace, set_filter};

#[cfg(test)]
#[path = "mpv_tests.rs"]
mod tests;

// Observed property ids.
const PAUSE: u64 = 1;
const TIME: u64 = 2;
const DURATION: u64 = 3;
const EOF: u64 = 4;
const WIDTH: u64 = 5;
const HEIGHT: u64 = 6;
const VIDEO: u64 = 7;
const GAMMA: u64 = 8;
const SOURCE_WIDTH: u64 = 9;
const SOURCE_HEIGHT: u64 = 10;
const ROTATE: u64 = 11;
const PEAK: u64 = 12;
const FPS: u64 = 13;
const AUDIO: u64 = 14;
// The clock the strip draws moves in steps no finer than this.
const POSITION_STEP_MS: i64 = 100;
// A frame released before the clip's size is known renders into a 2x2 RGBA scrap nobody shows.
const SCRAP_SIDE: u32 = 2;
const SCRAP_STRIDE: usize = SCRAP_SIDE as usize * 4;
// A size mpv reports is clamped to this side before it can size a frame buffer.
const MAX_SIDE: i64 = 1 << 16;

unsafe extern "C" fn wake(data: *mut c_void) {
    // SAFETY: data is the SyncSender `run` keeps alive until both callbacks are cleared.
    let sender = unsafe { &*(data as *const SyncSender<()>) };
    let _ = sender.try_send(());
}

fn ms(seconds: f64) -> i64 {
    (seconds * 1000.).round().max(0.) as i64
}

fn failure(error: c_int) -> Failure {
    match error {
        ERROR_NOTHING_TO_PLAY | ERROR_UNKNOWN_FORMAT => Failure::Unsupported,
        _ => Failure::Unreadable,
    }
}

pub fn run(
    options: &Options,
    input: &str,
    out: &mut Output,
    commands: &Receiver<Command>,
    notify: SyncSender<()>,
    notified: &Receiver<()>,
) -> Result<(), String> {
    let api = Api::load()?;
    // SAFETY: mpv_create has no preconditions; the handle is checked.
    let handle = unsafe { (api.create)() };
    if handle.is_null() {
        return Err("mpv_create failed".into());
    }
    let pause = if options.autoplay { "no" } else { "yes" };
    let audio = if options.audio { "pulse" } else { "null" };
    for (name, value) in [
        ("config", "no"),
        ("load-scripts", "no"),
        ("terminal", "no"),
        ("input-default-bindings", "no"),
        ("audio-file-auto", "no"),
        ("audio-display", "no"),
        ("sub-auto", "no"),
        ("ytdl", "no"),
        ("hwdec", "no"),
        // The software VO crashes on metadata rotation in mpv 0.41; Flea rotates its output.
        ("video-rotate", "no"),
        ("vo", "libmpv"),
        ("ao", audio),
        ("keep-open", "yes"),
        ("pause", pause),
    ] {
        let (name, value) = (text(name), text(value));
        // SAFETY: options are set before initialize, as the API requires.
        check(
            unsafe { (api.set_option)(handle, name.as_ptr(), value.as_ptr()) },
            "option",
        )?;
    }
    // SAFETY: a created, not yet initialized handle.
    check(unsafe { (api.initialize)(handle) }, "initialize")?;
    let notify = Box::new(notify);
    let notify_ptr = (&*notify as *const SyncSender<()>).cast_mut().cast();
    let mut context: Handle = ptr::null_mut();
    let mut parameters = [
        Param {
            kind: RENDER_API_TYPE,
            data: c"sw".as_ptr().cast_mut().cast(),
        },
        Param {
            kind: 0,
            data: ptr::null_mut(),
        },
    ];
    // SAFETY: an initialized handle and a terminated parameter list.
    let created = unsafe { (api.render_create)(&mut context, handle, parameters.as_mut_ptr()) };
    let result = check(created, "render create").and_then(|()| {
        // SAFETY: the sender outlives both callbacks, which are cleared before it drops.
        unsafe {
            (api.render_callback)(context, Some(wake), notify_ptr);
            (api.set_wakeup)(handle, Some(wake), notify_ptr);
        }
        // eof-reached is observed first: at the end libmpv then reports it before the pause keep-open makes.
        for (id, name, format) in [
            (EOF, "eof-reached", FORMAT_FLAG),
            (PAUSE, "pause", FORMAT_FLAG),
            (TIME, "time-pos", FORMAT_DOUBLE),
            (DURATION, "duration", FORMAT_DOUBLE),
            (WIDTH, "dwidth", FORMAT_INT64),
            (HEIGHT, "dheight", FORMAT_INT64),
            (VIDEO, "vid", FORMAT_INT64),
            (AUDIO, "aid", FORMAT_INT64),
            // The decoder's own output, which the tone-map filter never changes.
            (GAMMA, "video-dec-params/gamma", FORMAT_STRING),
            (SOURCE_WIDTH, "video-dec-params/dw", FORMAT_INT64),
            (SOURCE_HEIGHT, "video-dec-params/dh", FORMAT_INT64),
            (ROTATE, "video-dec-params/rotate", FORMAT_INT64),
            (PEAK, "video-dec-params/sig-peak", FORMAT_DOUBLE),
            (FPS, "container-fps", FORMAT_DOUBLE),
        ] {
            let name = text(name);
            // SAFETY: a live handle and a NUL-terminated name.
            check(
                unsafe { (api.observe)(handle, id, name.as_ptr(), format) },
                "observe",
            )?;
        }
        command(&api, handle, &["loadfile", input])?;
        play(&api, handle, context, options, out, commands, notified)
    });
    // SAFETY: callbacks are cleared and the render context freed before the core is destroyed.
    unsafe {
        if !context.is_null() {
            (api.render_callback)(context, None, ptr::null_mut());
            (api.render_free)(context);
        }
        (api.set_wakeup)(handle, None, ptr::null_mut());
        (api.terminate)(handle);
    }
    drop(notify);
    result
}

fn play(
    api: &Api,
    handle: Handle,
    context: Handle,
    options: &Options,
    out: &mut Output,
    commands: &Receiver<Command>,
    notified: &Receiver<()>,
) -> Result<(), String> {
    let mut state = State::new(options.autoplay);
    let mut buffer: Vec<u8> = Vec::new();
    let mut rotated = Vec::new();
    // A frame released unseen while its size was unknown; it is drawn again once the size is known.
    let mut owed = false;
    state.box_size = (options.box_w, options.box_h);
    let mut redraw = false;
    let mut sent_source = None;
    // The last frame, command, load, restart or pause change: frames are owed only after it.
    let mut progress = Instant::now();
    let io = |result: std::io::Result<()>| result.map_err(|error| error.to_string());
    loop {
        for command in commands.try_iter() {
            progress = Instant::now();
            state.pace.restart();
            match command {
                Command::Play if state.picture != PictureState::Held => {
                    if state.transport.play() {
                        seek(api, handle, &mut state, 0);
                    }
                    set(api, handle, "pause", "no")?;
                }
                Command::Play => {}
                Command::Pause => {
                    redraw |= state.picture == PictureState::Held;
                    let news = state.user_pause(get_flag(api, handle, "pause") == Some(true));
                    set(api, handle, "pause", "yes")?;
                    if let Some(news) = news {
                        io(out.event(news))?;
                    }
                }
                Command::Stop => {
                    if matches!(state.picture, PictureState::Held | PictureState::Unholding) {
                        state.picture = PictureState::On;
                    }
                    set(api, handle, "pause", "yes")?;
                    seek(api, handle, &mut state, 0);
                    // A stop's rewind is not a user seek, so it reports no Seeked.
                    state.seeking = None;
                    io(out.event(state.transport.stop()))?;
                }
                Command::Seek(target) => seek(api, handle, &mut state, target),
                Command::Mute(muted) => set(api, handle, "mute", if muted { "yes" } else { "no" })?,
                // mpv's volume is cubic, so a linear gain g is 100 * cbrt(g).
                Command::Gain(gain) => {
                    set(api, handle, "volume", &format!("{:.3}", 100. * gain.cbrt()))?
                }
                Command::Resize(w, h) => {
                    state.box_size = (w, h);
                    state.update_size();
                    redraw = state.picture_active();
                }
                Command::Picture(on) => {
                    picture(api, handle, &mut state, on)?;
                    redraw &= state.picture_active();
                }
                Command::Quit => return Ok(()),
            }
        }
        loop {
            // SAFETY: a live handle; a zero timeout never blocks.
            let event = unsafe { &*(api.wait_event)(handle, 0.) };
            match event.id {
                EVENT_NONE => break,
                EVENT_SHUTDOWN => return Ok(()),
                EVENT_COMMAND_REPLY => {
                    if event.userdata == SEEK_REPLY {
                        if let Err(error) = check(event.error, "seek") {
                            state.seeking = None;
                            state.wanted_ms = 0;
                            eprintln!("flea-media: seek dropped: {error}");
                        }
                    } else if event.userdata == FILTER_REPLY {
                        if let Err(error) = check(event.error, "vf") {
                            drop_filter(api, handle, &mut state, &error);
                        }
                    } else {
                        check(event.error, "command reply")?;
                    }
                }
                EVENT_END_FILE => {
                    // SAFETY: END_FILE carries an mpv_event_end_file.
                    let end = unsafe { &*(event.data as *const EndFile) };
                    if end.reason == END_FILE_ERROR {
                        io(out.event(Event::Failed(failure(end.error))))?;
                        return Ok(());
                    }
                }
                EVENT_FILE_LOADED => {
                    progress = Instant::now();
                    // Observers supply metadata without a synchronous core call on the render thread.
                    state.loaded = true;
                    io(out.event(state.facts()))?;
                    io(out.event(state.transport.loaded()))?;
                    if let Some(target) = state.transport.pending() {
                        seek(api, handle, &mut state, target);
                    }
                }
                EVENT_PLAYBACK_RESTART => {
                    progress = Instant::now();
                    state.pace.restart();
                    if let Some(target) = state.seeking
                        && let Some((paused, eof, at_end)) = completed_seek(api, handle, target)
                    {
                        state.seeking = None;
                        hold_short_end(api, handle, &mut state, paused && eof)?;
                        io(out.event(Event::Seeked(target)))?;
                        if let Some(news) = state.seek_done(paused, eof, at_end) {
                            io(out.event(news))?;
                        }
                    }
                }
                EVENT_PROPERTY_CHANGE => {
                    if event.userdata == PAUSE {
                        progress = Instant::now();
                        state.pace.restart();
                    }
                    let before = (state.size, state.rotation);
                    property(api, handle, event, &mut state, out)?;
                    if let Some((width, height)) = state.source_size()
                        && sent_source != Some((width, height))
                    {
                        sent_source = Some((width, height));
                        io(out.event(Event::Source { width, height }))?;
                    }
                    redraw |= before != (state.size, state.rotation);
                }
                _ => {}
            }
        }
        pace(&mut state);
        if let Some(filter) = state.tonemap.update(state.box_size.0, state.box_size.1) {
            progress = Instant::now();
            set_filter(api, handle, &mut state, &filter);
        }
        let picture_on = state.picture_active();
        if stall_due(picture_on && state.tonemap.on(), progress.elapsed()) {
            progress = Instant::now();
            if moving(api, handle) {
                drop_filter(api, handle, &mut state, "no frame came");
            }
        }
        // SAFETY: a live render context.
        let pending =
            picture_on && (unsafe { (api.render_update)(context) } & RENDER_UPDATE_FRAME != 0);
        let draw = if picture_on {
            super::draw(pending, state.size.0 > 0, owed || redraw)
        } else {
            super::Draw::Nothing
        };
        if draw != super::Draw::Nothing {
            progress = Instant::now();
        }
        if draw == super::Draw::Release {
            let mut scrap = [0_u8; SCRAP_STRIDE * SCRAP_SIDE as usize];
            render(
                api,
                context,
                SCRAP_SIDE,
                SCRAP_SIDE,
                SCRAP_STRIDE,
                &mut scrap,
            )?;
            owed = true;
        }
        if draw == super::Draw::Frame && (owed || redraw || frame_due(api, context)?) {
            owed = false;
            redraw = false;
            let (width, height) = state.rotation.dimensions(state.size);
            let stride = width as usize * 4;
            buffer.resize(stride * height as usize, 0);
            render(api, context, width, height, stride, &mut buffer)?;
            opaque(&mut buffer);
            let pixels = state.rotation.apply(width, height, &buffer, &mut rotated);
            io(out.frame(state.size.0, state.size.1, pixels))?;
            state.presented += 1;
            continue;
        }
        match wait_timeout(
            picture_on && state.tonemap.on(),
            picture_on && state.tonemap.on() && moving(api, handle),
            progress.elapsed(),
        ) {
            Some(wait) => {
                let _ = notified.recv_timeout(wait);
            }
            None => {
                let _ = notified.recv();
            }
        }
    }
}

/// Only active playback under the HDR tone map needs a deadline; idle, paused, and SDR clips sleep until woken.
fn wait_timeout(tonemap_on: bool, is_moving: bool, elapsed: Duration) -> Option<Duration> {
    (tonemap_on && is_moving).then(|| STALL.saturating_sub(elapsed))
}

/// Seeks now, or once the file loads; a seek mpv refuses is dropped as Qt drops it, never the end of the helper.
fn seek(api: &Api, handle: Handle, state: &mut State, target: i64) {
    let Some(target) = state.transport.seek(target) else {
        return;
    };
    match seek_exact(api, handle, target) {
        Ok(()) => {
            state.transport.seek_accepted();
            state.seeking = Some(target);
            state.wanted_ms = target;
        }
        Err(error) => eprintln!("flea-media: seek dropped: {error}"),
    }
}
