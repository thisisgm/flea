use super::*;

fn i18n() -> crate::i18n::I18n {
    crate::i18n::test_catalogs::english()
}

fn resting() -> Player {
    Player::resting(Path::new("/nonexistent/clip.mp4"), Protocol::Kitty, true, (40, 30, 81, 3), (160, 50), (800, 600))
}

#[test]
fn a_resting_player_waits_for_the_probe_then_draws_the_controls_mpv_would() {
    let mut player = resting();
    assert!(player.at_rest());
    assert_eq!(player.line(60, true, &i18n()), "Loading media…");
    player.probe(10_000);
    let line = player.line(60, true, &i18n());
    assert!(line.starts_with("[Play ]  ●"), "{line}");
    assert!(line.ends_with("0:00 / 0:10"), "{line}");
    player.probe(99_000);
    assert!(player.line(60, true, &i18n()).ends_with("0:00 / 0:10"), "a second probe never moves the length");
}

#[test]
fn a_seek_asked_at_rest_stays_inside_the_clip() {
    assert_eq!(rest_target(0.0, 10.0, -5), 0.0);
    assert_eq!(rest_target(8.0, 10.0, 5), 10.0);
    assert_eq!(rest_target(2.0, 0.0, 5), 7.0);
}

#[test]
fn play_at_rest_that_cannot_start_mpv_leaves_the_controls_as_they_were() {
    let mut player = resting();
    player.probe(10_000);
    assert!(player.toggle().is_err(), "the test file does not exist, so mpv never starts");
    assert!(player.at_rest() && player.paused && player.resume.is_none());
    assert!(player.line(60, true, &i18n()).starts_with("[Play ]"), "{}", player.line(60, true, &i18n()));
    assert!(player.seek(5).is_err() && player.position == 0.0);
}

#[test]
fn a_seek_or_toggle_before_mpv_connects_waits_in_resume() {
    let mut player = resting();
    player.probe(10_000);
    player.force_starting_for_test();
    player.toggle().unwrap();
    assert!(!player.paused && player.resume == Some((0.0, false)));
    player.seek(5).unwrap();
    assert_eq!(player.resume, Some((5.0, false)));
    player.toggle().unwrap();
    assert_eq!(player.resume, Some((5.0, true)));
    assert!(player.line(60, true, &i18n()).starts_with("[Play ]"), "{}", player.line(60, true, &i18n()));
}

#[test]
fn only_the_file_that_was_playing_resumes_at_its_place() {
    let playback = (PathBuf::from("/m/a.mp4"), 42.0, true);
    assert_eq!(resume_for(Some(&playback), Path::new("/m/a.mp4")), Some((42.0, true)));
    assert_eq!(resume_for(Some(&playback), Path::new("/m/b.mp4")), None);
    assert_eq!(resume_for(None, Path::new("/m/a.mp4")), None);
}

// At rest the controls keep their cells and lose their brackets and diamond, so nothing moves when focus enters.
#[test]
fn brackets_and_the_diamond_draw_only_while_the_preview_holds_the_keyboard() {
    let mut player = resting();
    player.probe(10_000);
    let rest = player.line(60, false, &i18n());
    assert!(rest.starts_with(" Play    ●"), "{rest}");
    assert!(!rest.contains('[') && !rest.contains('◆'), "{rest}");
    assert_eq!(crate::tui::cells::text_width(&rest), crate::tui::cells::text_width(&player.line(60, true, &i18n())));
    player.control = 1;
    let seek = player.line(60, true, &i18n());
    assert!(seek.starts_with(" Play    ◆") && !seek.contains('['), "{seek}");
    let runs = player.runs(60, true, &i18n());
    assert_eq!(runs.iter().map(|run| run.0).collect::<Vec<_>>(), [Ink::Foreground, Ink::Frame, Ink::Foreground, Ink::Frame, Ink::Muted]);
}

// These are real poll/connect branches with owned children and a private in-memory IPC stream.
#[test]
fn tui_preview_media_failures_retain_semantic_words() {
    use crate::tui::preview::words::Text;
    let mut starting=resting(); starting.process=Some(Process::idle());
    starting.started=Instant::now()-Duration::from_secs(4);
    starting.poll();
    assert!(matches!(starting.failure,Some(Text::Key("tui.preview.media_start"))));
    assert!(!starting.error.is_empty());
    let mut unplayable=resting(); unplayable.process=Some(Process::idle());
    let (socket,_peer)=UnixStream::pair().unwrap(); unplayable.socket=Some(socket);
    let (sender,events)=mpsc::channel(); unplayable.events=Some(events);
    sender.send(jsondoc::parse(r#"{"event":"end-file","reason":"error"}"#).unwrap()).unwrap();
    unplayable.poll();
    assert!(matches!(unplayable.failure,Some(Text::Key("media.unplayable"))));
    assert!(!unplayable.error.is_empty());
    let mut stopped=resting(); stopped.process=Some(Process::finished());
    let (socket,_peer)=UnixStream::pair().unwrap(); stopped.socket=Some(socket);
    let (_sender,events)=mpsc::channel(); stopped.events=Some(events);
    stopped.poll();
    assert!(matches!(stopped.failure,Some(Text::Key("tui.preview.media_stopped"))));
    assert!(!stopped.error.is_empty());
}

// What dropped players answered under test, one buffer per test thread.
thread_local! { static WRITTEN: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) }; }
// Held by the relay a test watches, and whether that relay was still running when the delete was answered.
thread_local! { static WATCHED: std::cell::RefCell<Option<(std::sync::Weak<()>, bool)>> = const { std::cell::RefCell::new(None) }; }
pub fn answered(delete: &[u8]) {
    WRITTEN.with(|written| written.borrow_mut().extend_from_slice(delete));
    WATCHED.with(|watched| if let Some((relay, running)) = &mut *watched.borrow_mut() { *running = relay.strong_count() > 0 });
}
pub fn written() -> Vec<u8> {
    WRITTEN.with(|written| std::mem::take(&mut *written.borrow_mut()))
}

// D7: a running mpv's kitty frames have no id and its own quit delete loses the race with the kill, so the dropped player deletes them.
#[test]
fn a_dropped_running_player_deletes_the_frames_mpv_left_in_a_kitty_terminal() {
    let delete = &b"\x1b_Ga=d,d=a,q=2\x1b\\"[..];
    drop(resting());
    assert!(written().is_empty(), "a resting player drew nothing");
    let mut player = resting();
    player.force_starting_for_test();
    let left = player.leave();
    assert_eq!(written(), delete);
    // An mpv nobody has waited for keeps its /proc entry, also after the kill.
    let mpv = PathBuf::from(format!("/proc/{}", left.as_ref().expect("a running player hands its mpv over").id()));
    assert!(mpv.exists(), "leaving waited for mpv, which a silent mount can hold back");
    drop(left);
    assert!(!mpv.exists(), "the handed over mpv was never waited for");
    drop(player);
    assert!(written().is_empty(), "a player already left deleted again");
    let mut player = resting();
    let held = std::sync::Arc::new(());
    WATCHED.with(|watched| *watched.borrow_mut() = Some((std::sync::Arc::downgrade(&held), true)));
    player.process = Some(Process::drawing(move |_| std::sync::Arc::strong_count(&held) > 0));
    drop(player);
    assert_eq!(written(), delete, "the dropped player wrote no delete");
    let running = WATCHED.with(|watched| watched.borrow_mut().take()).map(|(_, running)| running);
    assert_eq!(running, Some(false), "the delete went out while mpv could still draw a frame");
    let mut handing = resting();
    handing.force_starting_for_test();
    handing.process.as_ref().unwrap().poster.store(true, std::sync::atomic::Ordering::Relaxed);
    drop(handing);
    assert!(written().is_empty(), "mpv still behind the poster drew no frame of its own");
    let mut sixel = Player::resting(Path::new("/nonexistent/clip.mp4"), Protocol::Sixel, true, (40, 30, 81, 3), (160, 50), (800, 600));
    sixel.force_starting_for_test();
    drop(sixel);
    assert!(written().is_empty(), "sixel frames are cells the next draw overwrites");
}
