use super::*;

#[test]
fn rotated_preview_fits_the_upright_aspect_before_sizing_the_render_buffer() {
    for degrees in [0, 90, 180, 270] {
        let mut state = State::new(false);
        state.clip = (1920, 1440);
        state.box_size = (800, 600);
        state.rotation = rotation::Rotation::from_degrees(degrees);
        state.update_size();
        let portrait = degrees == 90 || degrees == 270;
        assert_eq!(state.size, if portrait { (450, 600) } else { (800, 600) });
        assert_eq!(
            state.rotation.dimensions(state.size),
            if portrait { (600, 450) } else { (800, 600) }
        );
        state.box_size = (300, 900);
        state.update_size();
        assert_eq!(state.size, if portrait { (300, 400) } else { (300, 224) });
    }
}

#[test]
fn rotated_frame_wire_limits_apply_to_the_upright_picture() {
    let mut state = State::new(false);
    state.clip = (MAX_SIDE, MAX_SIDE / 2);
    state.box_size = (u32::MAX, u32::MAX);
    for degrees in [0, 90, 180, 270] {
        state.rotation = rotation::Rotation::from_degrees(degrees);
        state.update_size();
        let portrait = degrees == 90 || degrees == 270;
        assert_eq!(state.size.1 > state.size.0, portrait, "rotation {degrees}");
        let record = flea::ui_logic_media_preview::frame::Record::Frame {
            width: state.size.0,
            height: state.size.1,
        };
        assert_eq!(
            flea::ui_logic_media_preview::frame::parse_header(
                &flea::ui_logic_media_preview::frame::header(record)
            ),
            Ok(record)
        );
    }
}

#[test]
fn rotation_metadata_after_the_clip_size_refits_the_upright_picture() {
    let mut state = State::new(false);
    state.clip = (1920, 1440);
    state.box_size = (800, 600);
    state.update_size();
    assert_eq!(state.size, (800, 600));
    state.rotate(-90);
    assert_eq!(state.rotation, rotation::Rotation::Counterclockwise);
    assert_eq!(state.size, (450, 600));
    state.rotate(180);
    assert_eq!(state.size, (800, 600));
}

#[test]
fn upd_metadata_before_file_loaded_is_kept_and_later_changes_are_reported() {
    let mut state = State::new(false);
    assert_eq!(state.metadata(DURATION, 3_000), None);
    assert_eq!(state.metadata(VIDEO, 1), None);
    state.loaded = true;
    assert_eq!(
        state.facts(),
        Event::Loaded {
            video: true,
            duration_ms: 3_000
        }
    );
    assert_eq!(state.metadata(DURATION, 3_000), None);
    assert_eq!(
        state.metadata(DURATION, 4_000),
        Some(Event::Loaded {
            video: true,
            duration_ms: 4_000
        })
    );
    assert_eq!(
        state.metadata(VIDEO, 0),
        Some(Event::Loaded {
            video: false,
            duration_ms: 4_000
        })
    );
}

#[test]
fn upd_metadata_after_file_loaded_updates_video_and_audio_without_polling() {
    let mut state = State::new(false);
    state.loaded = true;
    assert_eq!(state.metadata(VIDEO, 0), None);
    assert_eq!(
        state.metadata(DURATION, 2_000),
        Some(Event::Loaded {
            video: false,
            duration_ms: 2_000
        })
    );
    assert_eq!(
        state.metadata(VIDEO, 2),
        Some(Event::Loaded {
            video: true,
            duration_ms: 2_000
        })
    );
}

#[test]
fn pv3_under_the_tone_map_a_half_reported_size_never_reaches_a_frame() {
    let mut state = State::new(false);
    state.clip = (3840, 2160);
    state.box_size = (1974, 1110);
    state.tonemap.source = flea::ui_logic_media_preview::tonemap::Source {
        hdr: true,
        width: 3840,
        height: 2160,
        rotated: false,
        peak_nits: 0,
    };
    state.tonemap.set_rate(29.97);
    state.update_size();
    assert_eq!(state.size, (1972, 1110));
    assert!(state.tonemap.update(1974, 1110).is_some());
    state.update_size();
    assert_eq!(state.size, (1480, 832));
    // mpv reports the filtered width before the height: the frame keeps the mapped size.
    state.clip = (1480, 2160);
    state.update_size();
    assert_eq!(state.size, (1480, 832));
    state.clip = (1480, 832);
    state.update_size();
    assert_eq!(state.size, (1480, 832));
}

/// One settle and one 2 s window presenting a quarter of a 29.97 fps clip's frames with every CPU busy.
fn starve(state: &mut State, look: &mut flea::ui_logic_media_preview::tonemap_pace::Look) {
    for (wall, frames) in [(0, 0), (1000, 8), (2000, 15)] {
        look.wall_ms += wall;
        look.position_ms += wall as i64;
        look.presented += frames;
        look.cpu_ms += wall * u64::from(state.cpus);
        filter::judge(state, *look);
    }
}

#[test]
fn pv3_a_map_at_its_floor_steps_again_once_the_box_grows() {
    let mut state = State::new(false);
    state.box_size = (752, 424);
    state.tonemap.source = flea::ui_logic_media_preview::tonemap::Source {
        hdr: true,
        width: 3840,
        height: 2160,
        rotated: false,
        peak_nits: 0,
    };
    state.tonemap.set_rate(29.97);
    let mut look = flea::ui_logic_media_preview::tonemap_pace::Look::default();
    assert!(state.tonemap.update(752, 424).is_some());
    starve(&mut state, &mut look);
    assert_eq!(state.tonemap.level(), 1, "the pane steps to its floor");
    starve(&mut state, &mut look);
    assert_eq!((state.floor_logged, state.tonemap.level()), (Some(1), 1));
    // Quick Look's box: the start cap holds level 1 there, and the starved map keeps stepping.
    state.box_size = (1974, 1110);
    assert!(state.tonemap.update(1974, 1110).is_some());
    assert_eq!(state.tonemap.size(), Some((1480, 832)));
    starve(&mut state, &mut look);
    assert_eq!(state.tonemap.level(), 2);
}

#[test]
fn idle_helper_blocks_without_polling_unless_hdr_tonemap_is_playing() {
    assert_eq!(wait_timeout(false, false, Duration::ZERO), None);
    assert_eq!(wait_timeout(false, true, Duration::ZERO), None);
    assert_eq!(wait_timeout(true, false, Duration::ZERO), None);
    assert_eq!(
        wait_timeout(true, true, Duration::from_millis(500)),
        Some(STALL - Duration::from_millis(500))
    );
    assert_eq!(
        wait_timeout(true, true, STALL + Duration::from_millis(10)),
        Some(Duration::ZERO)
    );
}

struct StreamPipe {
    chunks: std::sync::mpsc::Receiver<Vec<u8>>,
    pending: std::io::Cursor<Vec<u8>>,
}

impl std::io::Read for StreamPipe {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let pos = self.pending.position() as usize;
        if pos >= self.pending.get_ref().len() {
            let Ok(next) = self.chunks.recv() else {
                return Ok(0);
            };
            self.pending = std::io::Cursor::new(next);
        }
        std::io::Read::read(&mut self.pending, buf)
    }
}

#[test]
fn command_reader_wakes_the_helper_on_every_command_and_on_eof() {
    let (write_tx, write_rx) = std::sync::mpsc::channel::<Vec<u8>>();
    let (send, rx) = std::sync::mpsc::sync_channel(8);
    let (wake, notified) = std::sync::mpsc::sync_channel(1);
    let reader = std::io::BufReader::new(StreamPipe {
        chunks: write_rx,
        pending: std::io::Cursor::new(Vec::new()),
    });
    let thread = std::thread::spawn(move || super::super::read_commands(reader, &send, &wake));

    // Each command must wake the helper while the stream stays open (before EOF).
    let timeout = Duration::from_secs(2);
    write_tx.send(b"play\n".to_vec()).unwrap();
    assert_eq!(notified.recv_timeout(timeout), Ok(()));
    assert_eq!(rx.try_recv(), Ok(Command::Play));

    write_tx.send(b"pause\n".to_vec()).unwrap();
    assert_eq!(notified.recv_timeout(timeout), Ok(()));
    assert_eq!(rx.try_recv(), Ok(Command::Pause));

    // Closing the stream (EOF) must wake the helper and queue Quit independently.
    drop(write_tx);
    assert_eq!(notified.recv_timeout(timeout), Ok(()));
    assert_eq!(rx.try_recv(), Ok(Command::Quit));
    thread.join().unwrap();
}

#[test]
fn picture_off_disables_track_with_audio_and_ignores_stale_vid_zero() {
    let mut state = State::new(true);
    state.loaded = true;
    state.audio_track = 1;
    assert_eq!(
        state.video_event(2),
        Some(Event::Loaded {
            video: true,
            duration_ms: 0
        })
    );
    assert_eq!(state.picture_cmd(false, false), Some(("vid", "no".into())));
    assert!(!state.picture_active());
    assert_eq!(
        state.video_event(0),
        None,
        "vid=no from Picture(false) never flips video off"
    );
    assert_eq!(state.picture_cmd(true, false), Some(("vid", "2".into())));
    assert!(state.picture_active());
    assert_eq!(state.picture_cmd(false, false), Some(("vid", "no".into())));
    assert_eq!(state.picture_cmd(true, false), Some(("vid", "2".into())));
    assert_eq!(state.video_event(0), None);
    assert!(state.video);
}

#[test]
fn picture_off_holds_silent_video_without_paused_and_user_pause_wins() {
    let mut state = State::new(true);
    state.loaded = true;
    state.video = true;
    state.transport.loaded();
    assert_eq!(
        state.picture_cmd(false, false),
        Some(("pause", "yes".into()))
    );
    assert_eq!(state.pause_event(true), None, "hold emits no Paused");
    assert_eq!(
        state.seek_done(true, false, false),
        Some(Event::Playing),
        "seek during hold stays Playing"
    );
    assert_eq!(state.picture_cmd(true, false), Some(("pause", "no".into())));
    assert_eq!(
        state.pause_event(true),
        None,
        "stale pause=true during unhold ignored"
    );
    assert_eq!(
        state.pause_event(false),
        None,
        "matching unhold emits no duplicate Playing"
    );
    assert_eq!(state.picture, PictureState::On);

    assert_eq!(
        state.picture_cmd(false, false),
        Some(("pause", "yes".into()))
    );
    assert_eq!(state.user_pause(true), Some(Event::Paused));
    assert_eq!(
        state.picture_cmd(true, false),
        None,
        "user pause wins over picture_on"
    );
}

#[test]
fn short_audio_end_while_hidden_restores_video_and_holds_until_draw() {
    let mut state = State::new(true);
    state.loaded = true;
    state.audio_track = 1;
    state.duration_ms = 40_000;
    state.video_event(2);
    state.transport.loaded();
    assert_eq!(state.picture_cmd(false, false), Some(("vid", "no".into())));
    assert_eq!(state.eof_event(true), None);
    assert_eq!(state.short_end_hold(3_000, true), Some("2".into()));
    assert_eq!(state.picture, PictureState::Held);
    assert_eq!(
        state.eof_event(true),
        None,
        "stale eof while held is ignored"
    );
    assert_eq!(
        state.pause_event(true),
        None,
        "keep-open pause while held is ignored"
    );
    assert_eq!(state.seek_done(true, false, false), Some(Event::Playing));
    assert_eq!(state.picture_cmd(true, false), Some(("pause", "no".into())));
    assert_eq!(state.pause_event(false), None);
    assert_eq!(state.picture, PictureState::On);

    // User pause during that held state wins over picture_on.
    assert_eq!(state.picture_cmd(false, false), Some(("vid", "no".into())));
    assert_eq!(state.short_end_hold(10_000, true), Some("2".into()));
    assert_eq!(state.user_pause(true), Some(Event::Paused));
    assert_eq!(state.picture_cmd(true, false), None);
}

#[test]
fn true_end_or_user_pause_while_hidden_does_not_hold() {
    let mut state = State::new(true);
    state.loaded = true;
    state.audio_track = 1;
    state.duration_ms = 5_000;
    state.video_event(1);
    state.transport.loaded();
    assert_eq!(state.picture_cmd(false, false), Some(("vid", "no".into())));
    assert_eq!(state.eof_event(true), None);
    assert_eq!(state.short_end_hold(4_800, true), None);
    assert_eq!(state.pause_event(true), Some(Event::Ended));

    // User pause after decoder EOF but before audible end must emit Paused, not hold.
    let mut paused_state = State::new(true);
    paused_state.loaded = true;
    paused_state.audio_track = 1;
    paused_state.duration_ms = 40_000;
    paused_state.video_event(1);
    paused_state.transport.loaded();
    assert_eq!(
        paused_state.picture_cmd(false, false),
        Some(("vid", "no".into()))
    );
    assert_eq!(paused_state.eof_event(true), None);
    assert_eq!(paused_state.user_pause(false), None);
    assert_eq!(paused_state.short_end_hold(2_800, true), None);
    assert_eq!(paused_state.pause_event(true), Some(Event::Paused));
}
