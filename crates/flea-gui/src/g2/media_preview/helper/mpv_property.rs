//! Native property changes feed the existing transport and metadata state.
use super::*;
use flea::ui_logic_media_preview::tonemap;
use std::ffi::{c_char, CStr};

/// Switches the picture off or on; a clip whose sound ran out meanwhile goes on from its own place.
pub(super) fn picture(
    api: &Api,
    handle: Handle,
    state: &mut State,
    on: bool,
) -> Result<(), String> {
    let paused = get_flag(api, handle, "pause") == Some(true);
    let mut place = None;
    if on && state.picture == PictureState::TrackOff {
        let eof = get_flag(api, handle, "eof-reached") == Some(true);
        if !hold_short_end(api, handle, state, paused && eof)? && eof {
            place = state.place_left(native_position(api, handle, state));
        }
    }
    if let Some((name, value)) = state.picture_cmd(on, paused) {
        set(api, handle, name, &value)?;
    }
    place.map_or(Ok(()), |place| seek_exact(api, handle, place))
}

/// Holds a hidden clip whose sound ended before its picture; the silent seek undoes mpv's fall to the sound's end.
pub(super) fn hold_short_end(
    api: &Api,
    handle: Handle,
    state: &mut State,
    both: bool,
) -> Result<bool, String> {
    if !both || state.picture != PictureState::TrackOff {
        return Ok(false);
    }
    let Some(track) = state.short_end_hold(native_position(api, handle, state), both) else {
        return Ok(false);
    };
    set(api, handle, "pause", "yes")?;
    set(api, handle, "vid", &track)?;
    seek_exact(api, handle, state.wanted_ms)?;
    Ok(true)
}

fn native_position(api: &Api, handle: Handle, state: &State) -> i64 {
    get_double(api, handle, "time-pos").map_or(state.position_ms, ms)
}

pub(super) fn property(
    api: &Api,
    handle: Handle,
    event: &MpvEvent,
    state: &mut State,
    out: &mut Output,
) -> Result<(), String> {
    // SAFETY: PROPERTY_CHANGE carries an mpv_event_property.
    let changed = unsafe { &*(event.data as *const Property) };
    if matches!(event.userdata, VIDEO | AUDIO) {
        let id = if changed.data.is_null() {
            0
        } else {
            unsafe { *(changed.data as *const i64) }
        };
        if event.userdata == AUDIO {
            state.audio_track = id;
            return Ok(());
        }
        if let Some(news) = state.video_event(id) {
            return out.event(news).map_err(|error| error.to_string());
        }
        return Ok(());
    }
    if changed.data.is_null() {
        return Ok(());
    }
    let io = |result: std::io::Result<()>| result.map_err(|error| error.to_string());
    // SAFETY: each id was observed with the format read here.
    let double = || unsafe { *(changed.data as *const f64) };
    let int = || unsafe { *(changed.data as *const i64) };
    match event.userdata {
        PAUSE | EOF => {
            // Queued flags can predate a completed seek; classify the current native state.
            let (first, other) = if event.userdata == PAUSE {
                ("pause", "eof-reached")
            } else {
                ("eof-reached", "pause")
            };
            let Some(v) = get_flag(api, handle, first) else {
                return Ok(());
            };
            let both = v && get_flag(api, handle, other) == Some(true);
            if hold_short_end(api, handle, state, both)? {
                return Ok(());
            }
            if let Some(news) = if event.userdata == PAUSE {
                state.pause_event(v)
            } else {
                state.eof_event(v)
            } {
                io(out.event(news))?;
            }
        }
        TIME if state.behind(ms(double())) => {}
        TIME => {
            state.position_ms = ms(double());
            if (state.position_ms - state.sent_ms).abs() >= POSITION_STEP_MS {
                state.sent_ms = state.position_ms;
                io(out.event(Event::Position(state.position_ms)))?;
            }
        }
        DURATION => {
            if let Some(news) = state.metadata(DURATION, ms(double())) {
                io(out.event(news))?;
            }
        }
        WIDTH => state.clip.0 = int(),
        HEIGHT => state.clip.1 = int(),
        GAMMA => {
            // SAFETY: a string property's data points at one NUL-terminated string mpv owns for this event.
            let gamma = unsafe { CStr::from_ptr(*(changed.data as *const *const c_char)) };
            state.tonemap.source.hdr = tonemap::hdr(&gamma.to_string_lossy());
        }
        PEAK => state.tonemap.source.observe_peak(double()),
        FPS => state.tonemap.set_rate(double()),
        SOURCE_WIDTH => state.tonemap.source.width = int().clamp(0, MAX_SIDE) as u32,
        SOURCE_HEIGHT => state.tonemap.source.height = int().clamp(0, MAX_SIDE) as u32,
        ROTATE => {
            state.tonemap.source.rotated = int() % 360 != 0;
            state.rotate(int());
        }
        _ => {}
    }
    if matches!(event.userdata, WIDTH | HEIGHT) {
        state.update_size();
    }
    Ok(())
}
