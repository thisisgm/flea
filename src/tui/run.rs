use super::{
    actions, combine, completion, convert, cwd, detail, drain_wire_events, external_editor,
    frame_image, graphics, hold, hover, jump, keycaps, keymap, launch_notice, layout, media, model, places, preview,
    relist, render, settings, stage, taildrop, terminal, tmux, wait, warm, winsize, wire,
};
use flea::bytename::{exact, ExactText as _};
use std::io;

unsafe extern "C" {
    fn setlocale(category: i32, locale: *const std::ffi::c_char) -> *mut std::ffi::c_char;
}

pub fn run(path: Option<&str>, select: Option<&str>, options: &cwd::Options) -> i32 {
    // Before any thread starts: a picture job's thread would otherwise open an arena that keeps a few hundred KB.
    crate::heap::one_arena();
    let result = (|| -> io::Result<i32> {
        // SAFETY: NUL-terminated and no threads yet; category 0 is LC_CTYPE, so wcwidth follows the terminal locale and numeric formatting stays unchanged.
        unsafe {
            setlocale(0, c"".as_ptr());
        }
        let path = path.map(exact).unwrap_or(std::env::current_dir()?);
        let path = if path.is_absolute() {
            path
        } else {
            std::env::current_dir()?.join(path)
        };
        // A start folder spelled with .. or a trailing slash opens under its own name, as Go to does.
        let path = completion::lexical(&path);
        // The gvfs head start, before the state settle: gio runs beside settle, spawn and the UI build.
        let gvfs = warm::start(&path.exact_text());
        let store = crate::uistore::Store::user().map_err(io::Error::other)?;
        // A refused settle (a lock another process keeps, a linked file) opens on what the file reads as and says why.
        let (settings, refused) = store.settle_and_read();
        let settled = refused.map_or(Ok(()), Err);
        // A file that settles but does not parse reads as the defaults, so only those are read again to tell the two apart.
        let unreadable =
            settled.is_ok() && settings == crate::uischema::defaults() && store.read_checked().1;
        // Only after a settle that did not need the lock, so a stuck holder costs one LOCK_WAIT, not two.
        let held = settled.is_ok() && !unreadable && store.held_elsewhere();
        let mut wire = wire::Wire::start(gvfs.as_ref())?;
        // The keyboard group readback runs beside the listing and terminal setup.
        let mut keycaps = keycaps::Keycaps::start();
        let mut model = model::Model::new(path.clone(), &settings);
        if let Some(preset) = &options.keymap {
            model.preset = preset.clone();
        }
        model.choosing = options.chooser_file.is_some();
        model.store = Some(store);
        if let Some(notice) = launch_notice(settled, unreadable, held) {
            model.fail_text(notice);
        }
        let mut size = terminal::size();
        model.resize_body(render::body_height(size.1));
        model.columns = size.0;
        model.restore_path = select.map(exact);
        // The listing goes out before the terminal is entered, so gio runs beside raw mode, keymap and theme.
        model.track_paint();
        model.held = true;
        model.open(path, &mut wire)?;
        let mut terminal = terminal::Terminal::enter()?;
        // Rebound after the terminal so it drops first on every exit: mpv's relay writes before the screen is restored.
        let mut model = model;
        model.capabilities = terminal.decoder.negotiation.detected;
        let map = keymap::Map::load();
        model.hints = keymap::Hints::new(&map, &model.preset);
        let mut window = winsize::Window::follow();
        let mut style = layout::Live::new(&mut model)?;
        let mut locale = settings::Live::new(&model);
        let started = std::time::Instant::now();
        let mut frame = render::Screen::new();
        let mut graphics = graphics::Graphics::new();
        let mut sixel_place = None;
        let mut sixel_playing = false;
        let mut shown = stage::Shown::default();
        let mut hover = hover::Hover::default();
        // The listing, peek and preview hold below owns painted and start.
        let mut hold = hold::Hold::new();
        let mut last_input = std::time::Instant::now();
        let input_override = wait::input_override();
        let timeout = input_override.unwrap_or(wait::INPUT_TIMEOUT);
        preview::refresh_locale(&mut model);
        render::cards::refresh_locale(&mut model);
        // Its own closure, so an error in the loop leaves through the same cleanup as a quit.
        let looped = (|| -> io::Result<()> {
            while !model.quit && !terminal.stopped() {
                locale.prepare(&mut model, &mut wire)?;
                keycaps.apply(&mut model, &map);
                hold.sync(&model, std::time::Instant::now());
                drain_wire_events(&mut model, &mut wire)?;
                model.relist_due(&mut wire)?;
                model.poll_launches();
                if let Some(path) = model.edit_file.take() {
                    graphics.clear();
                    model.player = None;
                    model.pdf = None;
                    match external_editor::run(&mut terminal, &path) {
                        Ok(()) => {}
                        Err(error) => {
                            if !terminal.ready() {
                                return Err(error);
                            }
                            model.fail_io(&error);
                        }
                    }
                    hover.reset();
                    model.clear_painted();
                    model.refresh(&mut wire)?;
                    window.changed();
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
                            if !terminal.ready() {
                                if terminal.stopped() {
                                    break;
                                }
                                return Err(error);
                            }
                            model.fail_io(&error);
                            model.menu_action.clear();
                            wire.send(vec![
                                ("c", wire::word("menuaction")),
                                ("op", wire::word("close")),
                                ("id", wire::number(model.action_id)),
                            ])?;
                        }
                    }
                    hover.reset();
                    window.changed();
                    frame.clear();
                    model.clear_painted();
                    shown.forget();
                    model.capabilities = terminal.decoder.negotiation.detected;
                    graphics.protocol = model.capabilities.graphics;
                }
                if model.menu_action == "openWaiting" && model.pending.is_none() {
                    model.menu_action = "open".into();
                    wire.send(vec![
                        ("c", wire::word("menuaction")),
                        ("op", wire::word("validate")),
                        ("id", wire::number(model.action_id)),
                        ("action", wire::word("open")),
                    ])?;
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
                jump::poll(&mut model, &mut wire)?;
                places::poll(&mut model);
                model.expire_message(std::time::Instant::now());
                let overlay = model.menu
                    || model.properties.is_some()
                    || model.sheet
                    || model.places.is_open()
                    || model.editor.is_some()
                    || model.deletion.is_some()
                    || model.prompts.question.is_some()
                    || (model.printing.card.is_some()
                        || model.converting.card.is_some()
                        || model.combining.card.is_some())
                    // The rows of a long error cross the preview, and a picture there would cover a part of a file's path.
                    || !model.error_rows(size.0.saturating_sub(2), model.height).is_empty();
                if let Some(motion) = hover.follow(&model) {
                    print!("{motion}");
                    std::io::Write::flush(&mut std::io::stdout())?;
                }
                window.refresh();
                let cell_pixels = window.cell_pixels;
                model.preview_state.cell = cell_pixels;
                if sixel_playing && model.player.as_ref().is_none_or(media::Player::at_rest) {
                    frame.invalidate();
                }
                let place = stage::step(
                    &mut model,
                    &mut graphics,
                    &mut shown,
                    &mut wire,
                    size,
                    overlay,
                    &mut frame,
                )?;
                sixel_playing = graphics.protocol == graphics::Protocol::Sixel
                    && model
                        .player
                        .as_ref()
                        .is_some_and(|player| !player.at_rest());
                // Keep the previous frame until rows, peek and the first screen's preview body land, at most the slow-source cap.
                let frame_at = std::time::Instant::now();
                let held = hold.hold(&model, frame_at, started);
                model.held = held;
                if !held && relist::replay_keys(&mut model, &map, &mut wire)? {
                    continue;
                }
                if !held {
                    let writing = !overlay || model.combining.card.is_some();
                    let (image, thumbnail) =
                        frame_image(model.pdf.as_ref(), &graphics.bytes, writing);
                    let next_sixel = (graphics.protocol == graphics::Protocol::Sixel
                        && writing
                        && !image.is_empty())
                    .then_some((place.0, place.1, thumbnail));
                    graphics.invalidate_sixel(sixel_place, next_sixel, &mut frame);
                    let changed = render::draw(
                        &model,
                        &style.theme,
                        &map,
                        render::TerminalSize {
                            columns: size.0,
                            lines: size.1,
                        },
                        frame_at.duration_since(started),
                        frame_at,
                        &mut frame,
                    )?;
                    if changed {
                        sixel_place = next_sixel;
                    }
                    let (image, take) = frame_image(model.pdf.as_ref(), &graphics.bytes, writing);
                    let transmit = if changed && take {
                        std::mem::take(&mut graphics.transmit)
                    } else {
                        Vec::new()
                    };
                    // Lowercase d=i drops the placements and keeps kitty's stored copy, so a redraw never re-sends the picture.
                    if changed && graphics.protocol == graphics::Protocol::Kitty {
                        tmux::write_graphics(
                            &mut std::io::stdout().lock(),
                            b"\x1b_Ga=d,d=i,i=42,q=2\x1b\\",
                        )?;
                        std::io::Write::flush(&mut std::io::stdout())?;
                    }
                    if changed && writing && !image.is_empty() {
                        tmux::place_graphics(
                            &mut std::io::stdout().lock(),
                            place,
                            transmit,
                            image,
                        )?;
                    }
                    hold.mark_painted();
                    if !model.find.waiting && !model.find.cancelling {
                        model.note_painted_surface(frame.drawn_surface());
                    }
                }
                let now = std::time::Instant::now();
                let input_wait = wait::poll_wait_ms(
                    terminal.decoder.waiting(),
                    now.duration_since(last_input),
                    input_override,
                );
                let mut budget =
                    wait::Wait::new(terminal.decoder.negotiation.wait_ms(now, input_wait), now);
                budget.at(locale.deadline());
                if held {
                    budget.at(hold.deadline(started));
                }
                budget.model(&model, &graphics, size, prepared, frame_at);
                if shown.poster_pending {
                    budget.poll_worker();
                }
                if std::mem::take(&mut model.parity17.suspend) {
                    terminal.request_suspend();
                }
                let bytes = terminal.read_with_config(wire.wake_fd(), locale.fd(), budget.ms)?;
                if terminal.take_resumed() {
                    hover.reset();
                    window.changed();
                    frame.clear();
                    model.clear_painted();
                    keycaps.resume();
                }
                wire.drain_wake();
                if !bytes.is_empty() {
                    last_input = std::time::Instant::now();
                }
                for key in terminal.decode(
                    &bytes,
                    wait::escape_due(bytes.is_empty(), last_input.elapsed(), timeout),
                )? {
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
                window.refresh();
                let next = window.cells;
                if next != size {
                    size = next;
                    model.resize_body(render::body_height(size.1));
                    model.columns = size.0;
                    model.window(&mut wire)?;
                }
            }
            Ok(())
        })();
        let clean = model.quit && !terminal.stopped();
        let looped = looped.and_then(|()| model.model3d.stop(&mut wire));
        // Drop the player with its relay stopped. Reaping mpv can wait until the terminal is restored.
        let _process = model.player.take().and_then(|mut player| player.leave());
        drop(graphics);
        drop(terminal);
        looped?;
        taildrop::finish_quit(model, options, clean, &mut std::io::stderr())
    })();
    match result {
        Ok(code) => code,
        Err(e) => {
            eprintln!("flea: terminal interface: {}", crate::error::io_message(&e));
            2
        }
    }
}
