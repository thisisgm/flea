#[cfg(test)]
mod action_key_tests;
mod actions;
mod batch;
mod calendar;
mod capabilities;
pub(crate) mod cells;
mod chafa;
mod claims;
mod combine;
#[cfg(test)]
mod combine_process_tests;
#[cfg(test)]
mod combine_tests;
mod completion;
mod config_watch;
mod contents;
#[cfg(test)]
mod contents_exact_tests;
#[cfg(test)]
mod contents_fix2_tests;
#[cfg(test)]
mod contents_fix_tests;
#[cfg(test)]
mod contents_process_tests;
#[cfg(test)]
mod contents_refresh_tests;
#[cfg(test)]
mod contents_state_tests;
#[cfg(test)]
mod contents_tests;
mod convert;
#[cfg(test)]
mod convert_lifecycle_tests;
#[cfg(test)]
mod convert_process_tests;
#[cfg(test)]
mod convert_real_tests;
#[cfg(test)]
mod convert_review_tests;
#[cfg(test)]
mod convert_tests;
pub(crate) mod cwd;
mod detail;
mod editor;
mod editor_input;
mod editor_words;
mod empty;
#[cfg(test)]
mod exact_name_tests;
mod external_editor;
mod filter;
mod finder;
mod footer_errors;
mod fuzzy_jump;
mod gone;
pub(crate) mod graphics;
mod hold;
#[cfg(test)]
#[path = "hold_tests.rs"]
mod hold_tests;
mod hover;
mod icons;
mod input;
mod job;
mod jobstatus;
mod jump;
mod keycaps;
mod keymap;
mod launch;
mod layout;
#[cfg(test)]
mod live_language_tests;
mod look;
mod media;
#[cfg(test)]
mod media_key_tests;
mod model;
mod model3d;
mod mounts;
mod mpv;
mod office;
mod pane;
mod pane_state;
mod parity;
mod parity17;
mod pdf;
mod picture;
mod places;
mod preview;
mod preview_keys;
mod print;
#[cfg(test)]
mod print_fix_tests;
#[cfg(test)]
mod print_guard_tests;
#[cfg(test)]
mod print_process_tests;
#[cfg(test)]
mod print_tests;
#[cfg(test)]
mod print_ui_tests;
mod prompts;
mod relist;
mod render;
mod run;
mod settings;
mod sort_actions;
mod stage;
mod still;
mod syntax;
mod taildrop;
mod terminal;
mod tmux;
mod trashview;
#[cfg(test)]
mod view_transition_atomicity_tests;
mod wait;
mod wake;
mod words;
// src/gui.rs reads the background hex from here, so the OEM key precedence has one parser.
pub(crate) mod theme;
mod warm;
mod winsize;
mod wire;
pub(crate) use run::run;
#[cfg(test)]
#[path = "run_tests.rs"]
mod run_tests;

use std::io;
#[cfg(test)]
use std::path::PathBuf;

// Sample state: a page whose bytes are still empty keeps the thumbnail bytes and its transmission.
pub(crate) fn frame_image<'a>(
    pdf: Option<&'a pdf::Pdf>,
    thumb: &'a [u8],
    writing: bool,
) -> (&'a [u8], bool) {
    let page = pdf
        .map(|p| p.bytes.as_slice())
        .filter(|bytes| !bytes.is_empty());
    (page.unwrap_or(thumb), writing && page.is_none())
}

fn drain_wire_events(model: &mut model::Model, wire: &mut wire::Wire) -> io::Result<()> {
    while let Ok(event) = wire.events.try_recv() {
        match event {
            Ok(value) => model.receive(value, wire)?,
            Err(wire::ReplyError::Oversized(detail)) => model.fail_text(words::Text::Args(
                "window.backend_protocol",
                vec![words::Text::Data(detail)],
            )),
            Err(wire::ReplyError::Fatal(message)) => return Err(io::Error::other(message)),
        }
    }
    Ok(())
}

// The one footer sentence the state file earns at launch; a refused settle names its own reason first.
fn launch_notice(settled: Result<(), String>, unreadable: bool, held: bool) -> Option<words::Text> {
    match settled {
        Err(why) => Some(words::args("tui.actions.save_settings", vec![why.into()])),
        Ok(()) if unreadable => Some(words::Text::Key("settings.error.unreadable")),
        Ok(()) if held => Some(words::Text::Key("settings.error.save_session")),
        Ok(()) => None,
    }
}

#[cfg(test)]
mod launch_notice_tests;

#[cfg(test)]
mod gone_tests;
#[cfg(test)]
mod parity17_tests;

#[cfg(test)]
mod cells_hig_tests;

#[cfg(test)]
mod hig_s5_tests;

#[cfg(test)]
mod newfolder_tests;
