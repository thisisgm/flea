mod capabilities;
#[cfg(test)]
mod action_key_tests;
pub(crate) mod cwd;
mod external_editor;
mod parity;
mod tmux;
mod actions;
mod calendar;
mod detail;
mod batch;
mod chafa;
mod completion;
mod contents;
#[cfg(test)]
mod contents_tests;
#[cfg(test)]
mod contents_process_tests;
#[cfg(test)]
mod contents_state_tests;
#[cfg(test)]
mod contents_exact_tests;
#[cfg(test)]
mod contents_fix_tests;
#[cfg(test)]
mod contents_fix2_tests;
pub(crate) mod cells;
mod filter;
mod finder;
mod parity17;
mod gone;
mod claims;
mod layout;
mod look;
mod pane;
mod pane_state;
mod picture;
mod stage;
mod still;
mod syntax;
mod icons;
mod editor;
mod editor_words;
mod editor_input;
mod sort_actions;
mod empty;
mod prompts;
mod combine;
mod convert;
#[cfg(test)]
mod combine_tests;
#[cfg(test)]
mod combine_process_tests;
mod print;
#[cfg(test)]
mod convert_tests;
#[cfg(test)]
mod convert_process_tests;
#[cfg(test)]
mod convert_real_tests;
#[cfg(test)]
mod convert_lifecycle_tests;
#[cfg(test)]
mod convert_review_tests;
#[cfg(test)]
mod print_tests;
#[cfg(test)]
mod print_fix_tests;
#[cfg(test)]
mod print_guard_tests;
#[cfg(test)]
mod print_ui_tests;
#[cfg(test)]
mod print_process_tests;
mod trashview;
pub(crate) mod graphics;
mod input;
mod job;
mod jobstatus;
mod keycaps;
mod keymap;
mod media;
#[cfg(test)]
mod media_key_tests;
mod model;
mod footer_errors;
mod office;
mod model3d;
mod mpv;
mod mounts;
mod pdf;
mod preview;
mod preview_keys;
mod render;
mod taildrop;
mod terminal;
mod launch;
mod wait;
mod wake;
mod config_watch;
mod settings;
mod words;
#[cfg(test)]
mod live_language_tests;
mod hold;
#[cfg(test)]
#[path = "hold_tests.rs"]
mod hold_tests;
// src/gui.rs reads the background hex from here, so the OEM key precedence has one parser.
pub(crate) mod theme;
mod warm;
mod wire;
#[cfg(test)]
#[path = "run_tests.rs"]
mod run_tests;

use std::io;
use std::path::PathBuf;
extern "C" {
    fn setlocale(category: i32, locale: *const std::ffi::c_char) -> *mut std::ffi::c_char;
}

// Sample state: a page whose bytes are still empty keeps the thumbnail bytes and its transmission.
pub(crate) fn frame_image<'a>(pdf: Option<&'a pdf::Pdf>, thumb: &'a [u8], writing: bool) -> (&'a [u8], bool) {
    let page = pdf.map(|p| p.bytes.as_slice()).filter(|bytes| !bytes.is_empty());
    (page.unwrap_or(thumb), writing && page.is_none())
}

pub fn run(path: Option<&str>, select: Option<&str>, options: &cwd::Options) -> i32 {
    // Before any thread starts: a picture job's thread would otherwise open an arena that keeps a few hundred KB.
    crate::heap::one_arena();
    let result = (|| -> io::Result<i32> {
        // SAFETY: NUL-terminated and no threads yet; category 0 is LC_CTYPE, so wcwidth follows the terminal locale and numeric formatting stays unchanged.
        unsafe {
            setlocale(0, c"".as_ptr());
        }
        let path = path.map(PathBuf::from).unwrap_or(std::env::current_dir()?);
        let path = if path.is_absolute() {
            path
        } else {
            std::env::current_dir()?.join(path)
        };
        // A start folder spelled with .. or a trailing slash opens under its own name, as Go to does.
        let path = completion::lexical(&path);
        // The gvfs head start, before the state settle: gio runs beside settle, spawn and the UI build.
        let gvfs = warm::start(&path.to_string_lossy());
        let store = crate::uistore::Store::user().map_err(io::Error::other)?;
        // A refused settle (a lock another process keeps, a linked file) opens on what the file reads as and says why.
        let settled = store.settle();
        let (settings, unreadable) = store.read_checked();
        // Only after a settle that did not need the lock, so a stuck holder costs one LOCK_WAIT, not two.
        let held = settled.is_ok() && !unreadable && store.held_elsewhere();
        let mut wire = wire::Wire::start(gvfs.as_ref())?;
        // The keyboard group readback runs beside the listing and terminal setup.
        let mut keycaps = keycaps::Keycaps::start();
        let mut model = model::Model::new(path.clone(), &settings);
        if let Some(preset) = &options.keymap { model.preset = preset.clone(); }
        model.choosing = options.chooser_file.is_some();
        model.store = Some(store);
        if let Some(notice) = launch_notice(settled, unreadable, held) {
            model.fail_text(notice);
        }
        let mut size = terminal::size();
        model.resize_body(render::body_height(size.1));
        model.columns = size.0;
        model.restore_path = select.map(PathBuf::from);
        // The listing goes out before the terminal is entered, so gio runs beside raw mode, keymap and theme.
        model.open(path, &mut wire)?;
        let mut terminal = terminal::Terminal::enter()?;
        // Rebound after the terminal so it drops first on every exit: mpv's relay writes before the screen is restored.
        let mut model = model;
        model.capabilities = terminal.decoder.negotiation.detected;
        let map = keymap::Map::load();
        model.hints = keymap::Hints::new(&map, &model.preset);
        keycaps.settle(&mut model, &map, keycaps::FIRST_WAIT);
        let mut style = layout::Live::new(&mut model)?;
        let mut locale = settings::Live::new(&model);
        let started = std::time::Instant::now();
        let mut frame = render::Screen::new();
        let mut graphics = graphics::Graphics::new();
        let mut sixel_place = None;
        let mut sixel_playing = false;
        let mut shown = stage::Shown::default();
        let mut menu_tracking = false;
        // The listing, peek and preview hold below owns painted and start.
        let mut hold = hold::Hold::new();
        let mut last_input = std::time::Instant::now();
        let input_override = wait::input_override();
        let timeout = input_override.unwrap_or(wait::INPUT_TIMEOUT);
        preview::refresh_locale(&mut model);
        render::cards::refresh_locale(&mut model);
        while !model.quit && !terminal.stopped() {
            locale.prepare(&mut model, &mut wire)?;
            keycaps.apply(&mut model, &map);
            hold.sync(&model, std::time::Instant::now());
            while let Ok(event) = wire.events.try_recv() {
                match event {
                    Ok(value) => model.receive(value, &mut wire)?,
                    Err(e) => return Err(io::Error::other(e)),
                }
            }
            model.poll_launches();
            if let Some(path) = model.edit_file.take() {
                graphics.clear();
                model.player = None;
                model.pdf = None;
                match external_editor::run(&mut terminal, &path) {
                    Ok(()) => {}
                    Err(error) => {
                        if !terminal.ready() { return Err(error); }
                        model.fail_io(&error);
                    }
                }
                model.refresh(&mut wire)?;
                frame.clear();
                shown.forget();
                model.capabilities = terminal.decoder.negotiation.detected;
                graphics.protocol = model.capabilities.graphics;
            }
            if model.menu_action == "bulkEditor" {
                graphics.clear();
                model.player = None;
                model.pdf = None;
                let mut batch = model.bulk.take().unwrap();
                match batch.edit(&mut terminal) {
                    Ok(()) => {
                        model.bulk = Some(batch);
                        model.next_rename(&mut wire)?;
                    }
                    Err(error) => {
                        if !terminal.ready() { if terminal.stopped() { break; } return Err(error); }
                        model.fail_io(&error);
                        model.menu_action.clear();
                        wire.send(vec![("c", wire::word("menuaction")), ("op", wire::word("close")), ("id", wire::number(model.action_id))])?;
                    }
                }
                frame.clear();
                shown.forget();
                model.capabilities = terminal.decoder.negotiation.detected;
                graphics.protocol = model.capabilities.graphics;
            }
            if model.menu_action == "openWaiting" && model.pending.is_none() {
                model.menu_action = "open".into();
                wire.send(vec![("c", wire::word("menuaction")), ("op", wire::word("validate")), ("id", wire::number(model.action_id)), ("action", wire::word("open"))])?;
            }
            model.resize_body(render::body_height(size.1));
            let prepared = std::time::Instant::now();
            style.prepare(&mut model, &mut wire, prepared)?;
            model.model3d_palette = graphics::palette(&style.theme);
            detail::prepare(&mut model, &mut wire)?;
            convert::poll(&mut model);
            combine::poll(&mut model);
            model.taildrop.poll();
            model.advance_taildrop(&mut wire)?;
            if let Some(result) = model.taildrop.take_sent() {
                match result {
                    Ok(message) => model.say_text(message),
                    Err(error) => model.fail_text(error),
                }
            }
            completion::land(&mut model);
            model.expire_message(std::time::Instant::now());
            let overlay = model.menu || model.properties.is_some() || model.sheet || model.editor.is_some() || model.deletion.is_some() || model.prompts.question.is_some() || (model.printing.card.is_some() || model.converting.card.is_some() || model.combining.card.is_some());
            if (model.menu || model.deletion.is_some() || (model.printing.card.is_some() || model.converting.card.is_some() || model.combining.card.is_some())) != menu_tracking {
                menu_tracking = model.menu || model.deletion.is_some() || (model.printing.card.is_some() || model.converting.card.is_some() || model.combining.card.is_some());
                print!("{}", if menu_tracking { "\x1b[?1003h" } else { "\x1b[?1003l\x1b[?1002h" });
                std::io::Write::flush(&mut std::io::stdout())?;
            }
            let cell_pixels = terminal::cell_pixels();
            model.preview_state.cell = cell_pixels;
            if sixel_playing && model.player.as_ref().is_none_or(media::Player::at_rest) {
                frame.invalidate();
            }
            let place = stage::step(&mut model, &mut graphics, &mut shown, &mut wire, size, overlay, &mut frame)?;
            sixel_playing = graphics.protocol == graphics::Protocol::Sixel
                && model.player.as_ref().is_some_and(|player| !player.at_rest());
            // Keep the previous frame until rows, peek and the first screen's preview body land, at most the slow-source cap.
            let frame_at = std::time::Instant::now();
            let held = hold.hold(&model, frame_at, started);
            model.held = held;
            if !held {
                let writing = !overlay || model.combining.card.is_some();
                let (image, thumbnail) = frame_image(model.pdf.as_ref(), &graphics.bytes, writing);
                let next_sixel = (graphics.protocol == graphics::Protocol::Sixel
                    && writing
                    && !image.is_empty())
                    .then_some((place.0, place.1, thumbnail));
                graphics.invalidate_sixel(sixel_place, next_sixel, &mut frame);
                let changed = render::draw(
                    &model,
                    &style.theme,
                    &map,
                    render::TerminalSize { columns: size.0, lines: size.1 },
                    frame_at.duration_since(started),
                    frame_at,
                    &mut frame,
                )?;
                if changed {
                    sixel_place = next_sixel;
                }
                let (image, take) = frame_image(model.pdf.as_ref(), &graphics.bytes, writing);
                let transmit = if changed && take { std::mem::take(&mut graphics.transmit) } else { Vec::new() };
                // Lowercase d=i drops the placements and keeps kitty's stored copy, so a redraw never re-sends the picture.
                if changed && graphics.protocol == graphics::Protocol::Kitty {
                    tmux::write_graphics(&mut std::io::stdout().lock(), b"\x1b_Ga=d,d=i,i=42,q=2\x1b\\")?;
                    std::io::Write::flush(&mut std::io::stdout())?;
                }
                if changed && writing && !image.is_empty() {
                    tmux::place_graphics(&mut std::io::stdout().lock(), place, transmit, image)?;
                }
                hold.mark_painted();
            }
            let now = std::time::Instant::now();
            let input_wait = wait::poll_wait_ms(terminal.decoder.waiting(), now.duration_since(last_input), input_override);
            let mut budget = wait::Wait::new(terminal.decoder.negotiation.wait_ms(now, input_wait), now);
            budget.at(locale.deadline());
            if held { budget.at(hold.deadline(started)); }
            budget.model(&model, &graphics, size, prepared, frame_at);
            if std::mem::take(&mut model.parity17.suspend) { terminal.request_suspend(); }
            let bytes = terminal.read_with_config(wire.wake_fd(), locale.fd(), budget.ms)?;
            if terminal.take_resumed() {
                frame.clear();
                keycaps.resume();
            }
            wire.drain_wake();
            if !bytes.is_empty() {
                last_input = std::time::Instant::now();
            }
            for key in terminal.decode(&bytes, wait::escape_due(bytes.is_empty(), last_input.elapsed(), timeout))? {
                let key = if model.editor.is_some() { std::borrow::Cow::Borrowed(&key) } else { key.for_action() };
                if let Err(e) = actions::key(&mut model, &key, &map, &mut wire) {
                    model.fail_io(&e);
                }
            }
            model.capabilities = terminal.decoder.negotiation.detected;
            let protocol = model.capabilities.graphics;
            if protocol != graphics.protocol {
                if graphics.protocol == graphics::Protocol::Sixel {
                    frame.invalidate();
                }
                graphics.clear();
                model.player = None;
                model.pdf = None;
                graphics.protocol = protocol;
                shown.forget();
            }
            let next = terminal::size();
            if next != size {
                size = next;
                model.resize_body(render::body_height(size.1));
                model.columns = size.0;
                model.window(&mut wire)?;
            }
        }
        let clean = model.quit && !terminal.stopped();
        let directory = model.last_directory.clone();
        let chosen = model.chosen.take();
        let no_cwd = model.no_cwd;
        model.model3d.stop(&mut wire)?;
        drop(graphics);
        drop(terminal);
        model.taildrop.finish_stock_send(&model.i18n);
        drop(model);
        options.finish(directory.as_deref(), chosen.as_deref(), clean, no_cwd)
    })();
    match result {
        Ok(code) => code,
        Err(e) => {
            eprintln!("flea: terminal interface: {}", crate::error::io_message(&e));
            2
        }
    }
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
mod parity17_tests;
#[cfg(test)]
mod gone_tests;

#[cfg(test)]
mod cells_hig_tests;

#[cfg(test)]
mod hig_s5_tests;

#[cfg(test)]
mod newfolder_tests;
