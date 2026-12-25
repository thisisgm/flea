use super::{escape_due, poll_wait_ms, Wait};
use crate::tui;
use std::time::{Duration, Instant};

const MS: fn(u64) -> Duration = Duration::from_millis;

#[test]
fn a_lone_escape_waits_out_the_timeout_whatever_woke_the_loop() {
    // A backend event 10 ms after the Escape byte wakes the loop with nothing read: still not a key.
    assert!(!escape_due(true, MS(10), MS(100)));
    // The rest of a sequence arrived: never a lone Escape, however long ago the last byte was.
    assert!(!escape_due(false, MS(500), MS(100)));
    // A microsecond short is short: the old millisecond count read 99.9 ms as 99 and waited another whole timeout.
    assert!(!escape_due(true, Duration::from_micros(99_999), MS(100)));
    assert!(escape_due(true, MS(100), MS(100)));
}

#[test]
fn a_waiting_escape_polls_only_for_the_time_it_has_left() {
    // Woken 99 ms after the Escape, the loop waits 1 ms more, not another 100.
    assert_eq!(poll_wait_ms(true, MS(99), None), 1);
    // 99.4 ms rounds the wait up to 1 ms, so the loop sleeps instead of spinning on a 0 ms poll.
    assert_eq!(poll_wait_ms(true, Duration::from_micros(99_400), None), 1);
    assert_eq!(poll_wait_ms(true, MS(150), None), 0);
    // With nothing pending the loop waits for an event.
    assert_eq!(poll_wait_ms(false, MS(99), None), -1);
}

#[test]
fn the_loop_holds_the_decoders_lone_escape_for_the_rest_of_the_timeout() {
    // The loop's own calls on a real decoder: an Escape byte, then a backend wake 99 ms later that reads nothing.
    let mut decoder = tui::input::Decoder::default();
    assert!(decoder
        .feed(b"\x1b", escape_due(false, MS(0), MS(100)))
        .is_empty());
    assert_eq!(poll_wait_ms(decoder.waiting(), MS(99), None), 1);
    assert!(decoder
        .feed(b"", escape_due(true, MS(99), MS(100)))
        .is_empty());
    assert_eq!(
        decoder.feed(b"", escape_due(true, MS(100), MS(100))),
        vec![tui::input::Key::named("Escape", "")]
    );
    // An incomplete sequence waits for its next byte.
    assert!(decoder.feed(b"\x1b[1;", false).is_empty());
    assert_eq!(poll_wait_ms(decoder.waiting(), MS(99), None), -1);
}

#[test]
fn a_chosen_file_ends_the_loop_without_another_key() {
    let mut model = tui::render::frame_tests::model();
    let graphics = tui::graphics::Graphics::new();
    assert_eq!(model_wait(&model, &graphics, Instant::now()), -1);
    model.quit = true;
    assert_eq!(model_wait(&model, &graphics, Instant::now()), 0);
}

#[test]
fn caption_deadline_survives_long_input_waits_and_ends_on_the_last_caption() {
    let mut model = tui::render::frame_tests::model();
    model.total = 0;
    model.rows.clear();
    let start = Instant::now();
    model.empty_at = start;
    let beat_ms = tui::empty::ROTATE_MS as u64;
    let cycle_ms = beat_ms * tui::empty::PHRASES.len() as u64;
    let timeout = MS(cycle_ms * 2);
    let mut now = start;
    for _ in 1..tui::empty::PHRASES.len() {
        let input_wait = poll_wait_ms(false, now.duration_since(start), Some(timeout));
        assert_eq!(
            caption_wait(&model, (130, 31), now, input_wait),
            beat_ms as i32
        );
        now += MS(beat_ms);
    }
    // The last caption is up: no deadline, so an empty folder at rest never wakes the loop.
    for settled in [now, now + MS(1), now + MS(cycle_ms * 3)] {
        assert_eq!(caption_wait(&model, (130, 31), settled, -1), -1);
        assert_eq!(
            model_wait(&model, &tui::graphics::Graphics::new(), settled),
            -1
        );
    }
    let now = start;
    let overshot = now + MS(beat_ms / 2);
    assert_eq!(
        caption_wait(&model, (130, 31), overshot, timeout.as_millis() as i32),
        (beat_ms - beat_ms / 2) as i32
    );
    let almost_due = now + MS(beat_ms) - Duration::from_micros(1);
    assert_eq!(
        caption_wait(&model, (130, 31), almost_due, beat_ms as i32),
        1
    );
    assert_eq!(caption_wait(&model, (130, 31), now, 1), 1);
}

#[test]
fn undisplayed_empty_caption_adds_no_loop_deadline() {
    let mut model = tui::render::frame_tests::model();
    let start = Instant::now();
    model.empty_at = start;
    let beat_ms = tui::empty::ROTATE_MS as u64;
    let input_wait = (beat_ms * tui::empty::PHRASES.len() as u64 * 2) as i32;
    let unchanged = |model: &tui::model::Model, size| {
        for beat in 0..tui::empty::PHRASES.len() * 3 {
            assert_eq!(
                caption_wait(model, size, start + MS(beat as u64 * beat_ms), input_wait),
                input_wait
            );
        }
    };
    unchanged(&model, (130, 31));
    model.total = 0;
    model.rows.clear();
    model.pending = Some(model.path.clone());
    unchanged(&model, (130, 31));
    model.pending = None;
    unchanged(&model, (11, 31));
    unchanged(&model, (130, tui::render::CHROME_ROWS));
    let (mut wire, reader) = tui::wire::echo_wire();
    tui::trashview::open(&mut model, &mut wire).unwrap();
    unchanged(&model, (130, 31));
    tui::wire::finish(wire, reader);
}

fn caption_wait(model: &tui::model::Model, size: (usize, usize), now: Instant, ms: i32) -> i32 {
    let mut wait = Wait::new(ms, now);
    wait.caption(model, size, now);
    wait.ms
}

fn model_wait(model: &tui::model::Model, graphics: &tui::graphics::Graphics, at: Instant) -> i32 {
    let mut wait = Wait::new(-1, at);
    wait.model(model, graphics, (130, 31), at, at);
    wait.ms
}

#[test]
fn a_held_preview_wakes_the_loop_once_the_cursor_has_rested() {
    let mut model = tui::render::frame_tests::model();
    let graphics = tui::graphics::Graphics::new();
    let now = Instant::now();
    model.preview_reader.held = Some((1, now + MS(35)));
    assert_eq!(model_wait(&model, &graphics, now), 35);
    model.preview_reader.held = None;
    assert_eq!(model_wait(&model, &graphics, now), -1);
}

#[test]
fn settled_model_blocks_without_a_periodic_wake() {
    let model = tui::render::frame_tests::model();
    assert_eq!(
        model_wait(&model, &tui::graphics::Graphics::new(), Instant::now()),
        -1
    );
    assert_eq!(poll_wait_ms(false, MS(0), Some(MS(5000))), 5000);
    assert_eq!(poll_wait_ms(true, MS(4999), Some(MS(5000))), 1);
    assert_eq!(
        poll_wait_ms(true, MS(100) - Duration::from_nanos(1), None),
        1
    );
}

#[test]
fn closed_go_to_leaves_no_periodic_wake() {
    use crate::tui::{actions, input::Key, keymap::Map, wire::echo_wire};
    let (mut wire, reader) = echo_wire();
    let mut model = tui::render::frame_tests::model();
    actions::act(&mut model, "pathBar", &mut wire).unwrap();
    assert!(model.jump.running(), "the first open reads recent history");
    actions::key(&mut model, &Key::named("Escape", ""), &Map::load(), &mut wire).unwrap();
    assert!(!model.jump.running() && !model.completer.running());
    assert_eq!(
        model_wait(&model, &tui::graphics::Graphics::new(), Instant::now()),
        -1
    );
    tui::wire::finish(wire, reader);
}

#[test]
fn negotiation_and_first_paint_can_cut_an_infinite_wait() {
    use tui::capabilities::{Negotiation, QUERY_TIME};
    let start = Instant::now();
    let negotiation = Negotiation::begin(tui::tmux::Transport::Direct, (1, 2), true, start);
    assert_eq!(negotiation.wait_ms(start + QUERY_TIME - MS(1), -1), 1);
    assert_eq!(negotiation.wait_ms(start + QUERY_TIME, -1), 0);

    let mut model = tui::render::frame_tests::model();
    model.rows.clear();
    let hold = tui::hold::Hold::new();
    let end = start + MS(tui::hold::FIRST_PAINT_MS);
    assert!(hold.hold(&model, end - MS(1), start));
    let mut wait = Wait::new(-1, end - MS(1));
    wait.at(hold.deadline(start));
    assert_eq!(wait.ms, 1);
    assert!(!hold.hold(&model, end, start));
}

#[test]
fn status_error_scrollbar_and_folder_size_deadlines_are_finite() {
    let mut model = tui::render::frame_tests::model();
    let graphics = tui::graphics::Graphics::new();
    let now = Instant::now();
    model.say("message".into());
    model.message_at = now - MS(3980);
    assert_eq!(model_wait(&model, &graphics, now), 20);

    model.menu_action = "taildrop".into();
    assert_eq!(model_wait(&model, &graphics, now), -1);
    model.fail("error".into());
    model.error_at = now - MS(7970);
    assert_eq!(model_wait(&model, &graphics, now), 30);
    model.expire_message(now + MS(30));
    assert_eq!(model_wait(&model, &graphics, now + MS(30)), -1);

    model.total = 100;
    model.scrolled_at = Some(now - MS(670));
    assert_eq!(model_wait(&model, &graphics, now), 30);
    model.scrolled_at = None;
    model.folder_sizes.clear();
    let (mut wire, reader) = tui::wire::echo_wire();
    model.request_sizes(&mut wire, now).unwrap();
    let request = wire.events.recv_timeout(MS(1000)).unwrap().unwrap();
    assert_eq!(tui::wire::text(&request, "c"), "fsinfo");
    assert_eq!(model_wait(&model, &graphics, now + MS(119)), 1);
    model.request_sizes(&mut wire, now + MS(120)).unwrap();
    let request = wire.events.recv_timeout(MS(1000)).unwrap().unwrap();
    assert_eq!(tui::wire::text(&request, "c"), "dirsize");
    assert_eq!(model_wait(&model, &graphics, now + MS(120)), -1);
    tui::wire::finish(wire, reader);
}

#[test]
fn children_completion_and_preview_workers_bound_the_wait_only_while_active() {
    use tui::{capabilities::Protocol, graphics::Graphics, media::Player};
    let mut model = tui::render::frame_tests::model();
    let mut graphics = Graphics::new();
    let now = Instant::now();
    let poll = |model: &tui::model::Model, graphics: &Graphics| model_wait(model, graphics, now);

    let child = std::process::Command::new("true").spawn().unwrap();
    model.launches.push(("probe".into(), child));
    assert_eq!(poll(&model, &graphics), 100);
    let (_, mut launch) = model.launches.pop().unwrap();
    assert!(launch.wait().unwrap().success());
    assert_eq!(poll(&model, &graphics), -1);

    model.completion = model.completer.request("wake", &model.path, None);
    assert_eq!(poll(&model, &graphics), 100);
    model.completer = tui::completion::Completion::new(&crate::jsondoc::Json::Null);
    assert_eq!(poll(&model, &graphics), -1);

    let player = Player::resting(
        &model.path,
        Protocol::None,
        false,
        (0, 0, 0, 0),
        (130, 31),
        (0, 0),
    );
    model.player = Some(player);
    assert_eq!(poll(&model, &graphics), -1);
    model.player.as_mut().unwrap().force_starting_for_test();
    assert_eq!(poll(&model, &graphics), 100);
    model.player = None;

    let fixture = crate::backend::testdir::TestDir::new("tui-wait-preview");
    let pdf = fixture.join("missing.pdf");
    model.pdf = Some(tui::pdf::Pdf::new(
        pdf.clone(),
        Protocol::None,
        10,
        10,
        (0, 0),
        "",
        false,
    ));
    assert_eq!(poll(&model, &graphics), 100);
    model.pdf = None;

    graphics.protocol = Protocol::Kitty;
    graphics.request(pdf, 10, 10, (100, 100));
    assert_eq!(poll(&model, &graphics), 100);
    graphics.clear();
    assert_eq!(poll(&model, &graphics), -1);
}

#[test]
fn config_events_wake_poll_for_replacements_and_symlink_targets() {
    use std::{fs, os::unix::fs::symlink, thread};
    let fixture = crate::backend::testdir::TestDir::new("tui-wait-config");
    for directory in ["config", "state", "themes/a", "themes/b"] {
        fixture.dir(directory);
    }
    let language = fixture.file("config/language", "en");
    let settings = fixture.file("state/ui.json", "{}");
    let theme_a = fixture.file("themes/a/colors.toml", "background='#111111'");
    let theme_b = fixture.file("themes/b/colors.toml", "background='#222222'");
    let theme = fixture.join("theme");
    symlink(theme_a.parent().unwrap(), &theme).unwrap();
    let new_theme = fixture.join("next-theme");
    symlink(theme_b.parent().unwrap(), &new_theme).unwrap();

    let paths = vec![
        language.clone(),
        settings.clone(),
        theme.join("colors.toml"),
    ];
    let mut watch = tui::config_watch::Watch::default();
    watch.arm(&paths);
    assert!(watch.deadline().is_none());
    let expect_wake = |watch: &mut tui::config_watch::Watch, edit: &mut (dyn FnMut() + Send)| {
        thread::scope(|scope| {
            let (run, go) = std::sync::mpsc::channel();
            scope.spawn(move || {
                go.recv().unwrap();
                thread::sleep(MS(20));
                edit();
            });
            run.send(()).unwrap();
            let until = Instant::now() + MS(1000);
            loop {
                let left = until.saturating_duration_since(Instant::now());
                assert!(!left.is_zero(), "no relevant inotify event arrived");
                assert_ne!(
                    tui::terminal::wait_fds([watch.fd()], super::millis(left)).unwrap(),
                    0
                );
                if watch.changed(&paths) {
                    break;
                }
            }
        });
        assert!(watch.deadline().is_none());
    };
    expect_wake(&mut watch, &mut || fs::write(&language, "fr").unwrap());
    let replacement = fixture.file("state/new.json", "{\"hidden\":true}");
    expect_wake(&mut watch, &mut || {
        fs::rename(&replacement, &settings).unwrap()
    });
    expect_wake(&mut watch, &mut || fs::rename(&new_theme, &theme).unwrap());
    expect_wake(&mut watch, &mut || {
        fs::write(&theme_b, "background='#333333'").unwrap()
    });
}

#[test]
fn refused_watch_keeps_a_retry_deadline() {
    use std::{ffi::OsString, os::unix::ffi::OsStringExt, path::PathBuf};
    let mut watch = tui::config_watch::Watch::default();
    let impossible = PathBuf::from(OsString::from_vec(b"/missing\0file".to_vec()));
    watch.arm(&[impossible]);
    assert_eq!(watch.fd(), -1);
    let now = Instant::now();
    let mut wait = Wait::new(-1, now);
    wait.at(watch.deadline());
    assert!((1..=500).contains(&wait.ms));
}

#[test]
fn a_taildrop_send_keeps_the_poll_budget_until_reaped() {
    let mut model = tui::render::frame_tests::model();
    let graphics = tui::graphics::Graphics::new();
    let peer = tui::taildrop::Peer {
        id: "peer".into(),
        label: "Device".into(),
        address: "100.64.0.1".into(),
    };
    model
        .taildrop
        .send_with("/usr/bin/true", &peer, &["/unused".into()])
        .unwrap();
    assert_eq!(model_wait(&model, &graphics, Instant::now()), 100);
    let until = Instant::now() + Duration::from_secs(1);
    while model.taildrop.loading() {
        assert!(Instant::now() < until);
        model.taildrop.poll();
        std::thread::sleep(MS(1));
    }
    assert!(model.taildrop.take_sent().is_some());
    assert_eq!(model_wait(&model, &graphics, Instant::now()), -1);
}
