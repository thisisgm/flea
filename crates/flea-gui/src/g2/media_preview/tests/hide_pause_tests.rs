//! Hidden-video picture gating: turn off off-screen video decoding, release the inhibitor, keep playback and audio intact.
use super::fake::{picture, Fake, Script};
use crate::g2::media_preview::ink::MediaInk;
use crate::g2::media_preview::player::{hide::UNPAINTED_LIMIT, Inhibit, MediaPlayer, Subject};
use crate::g2::media_preview::surface::{column_view, look_view, Caches, Facts, QuickLook};
use crate::g2::media_preview::view::Picture;
use crate::list::bench::bench_typeface;
use flea::i18n::I18n;
use flea::ui_logic_media_preview::frame::{Command, Event};
use flea::ui_logic_media_preview::player::Status;
use flea::ui_logic_media_preview::session::Remote;
use gpui::{
    div, prelude::*, px, AppContext, Context, Entity, RenderImage, TestAppContext,
    VisualTestContext, Window,
};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

type Awake = Rc<RefCell<Vec<bool>>>;

fn subject(name: &str, video: bool) -> Subject {
    Subject {
        path: PathBuf::from(format!("/m/{name}")),
        video,
        box_w: 902,
        box_h: 547,
        autoplay: true,
    }
}

fn new_player(
    cx: &mut TestAppContext,
    script: &Rc<Script>,
    video: bool,
) -> (Entity<MediaPlayer>, Awake) {
    let awake: Awake = Rc::default();
    let seen = awake.clone();
    let inhibit: Inhibit = Rc::new(move |on, _| seen.borrow_mut().push(on));
    let backend = Rc::new(Fake(script.clone()));
    let player = cx.new(|cx| {
        let mut player = MediaPlayer::new(backend, Some(inhibit), cx);
        player.mpris_program = "/nonexistent/flea-mpris".into();
        player.open(
            subject(if video { "clip.mp4" } else { "tone.ogg" }, video),
            cx,
        );
        player
    });
    script.sender().event(Event::Loaded {
        video,
        duration_ms: 60_000,
    });
    script.sender().event(Event::Playing);
    cx.run_until_parked();
    script.take_commands();
    (player, awake)
}

struct ToggleHost {
    player: Entity<MediaPlayer>,
    visible: Rc<Cell<bool>>,
    caches: Caches,
    catalog: I18n,
}

impl Render for ToggleHost {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let card = div().w(px(902.)).h(px(574.));
        if !self.visible.get() {
            return card;
        }
        let theme = cx
            .try_global::<crate::palette::Theme>()
            .copied()
            .unwrap_or_default();
        let ink = MediaInk::solid(&window.text_style(), theme);
        let known = Facts::default();
        let quick = QuickLook {
            poster: None,
            player: &self.player,
            known: &known,
            catalog: &self.catalog,
            ink,
            typeface: bench_typeface(),
            caches: &self.caches,
            strip_shown: true,
            touched: None,
            frame_click: true,
        };
        card.child(quick.build(cx))
    }
}

struct Mounted<'a> {
    script: Rc<Script>,
    player: Entity<MediaPlayer>,
    awake: Awake,
    visible: Rc<Cell<bool>>,
    first: Arc<RenderImage>,
    vcx: &'a mut VisualTestContext,
}

fn mount(cx: &mut TestAppContext) -> Mounted<'_> {
    let script = Rc::new(Script::default());
    let (player, awake) = new_player(cx, &script, true);
    let first = picture(1);
    script.sender().frame(first.clone());
    cx.run_until_parked();
    let visible = Rc::new(Cell::new(true));
    let host = ToggleHost {
        player: player.clone(),
        visible: visible.clone(),
        caches: Caches::default(),
        catalog: crate::test_catalogs::english(),
    };
    let (_, vcx) = cx.add_window_view(|_, _| host);
    vcx.run_until_parked();
    assert!(vcx.update(|w, _| w.has_image_atlas_entry(&first)));
    Mounted {
        script,
        player,
        awake,
        visible,
        first,
        vcx,
    }
}

fn feed_unpainted(
    script: &Script,
    vcx: &mut VisualTestContext,
    count: u32,
    start: u8,
) -> Arc<RenderImage> {
    let mut last = picture(start);
    for i in 0..count {
        last = picture(start.wrapping_add(i as u8));
        script.sender().frame(last.clone());
        vcx.run_until_parked();
    }
    last
}

#[gpui::test]
fn hidden_video_stops_picture_releases_inhibitor_and_restores_on_draw(cx: &mut TestAppContext) {
    let Mounted {
        script,
        player,
        awake,
        visible,
        first,
        vcx,
    } = mount(cx);
    assert_eq!(*awake.borrow(), [true]);

    visible.set(false);
    vcx.update(|window, _| window.refresh());
    vcx.run_until_parked();

    let _ = feed_unpainted(&script, vcx, UNPAINTED_LIMIT - 1, 10);
    assert!(
        script.take_commands().is_empty(),
        "must not stop picture before the unpainted frame limit"
    );
    assert_eq!(*awake.borrow(), [true]);

    let last = feed_unpainted(&script, vcx, 1, 100);
    assert_eq!(script.take_commands(), [Command::Picture(false)]);
    assert_eq!(*awake.borrow(), [true, false], "inhibitor released on hide");
    assert!(
        !vcx.update(|w, _| w.has_image_atlas_entry(&first)),
        "atlas entry released while hidden"
    );
    assert_eq!(
        player.read_with(vcx, |p, _| p.frame.as_ref().map(|f| f.id)),
        Some(last.id),
        "held picture stays in memory until the first new frame lands"
    );
    assert_eq!(player.read_with(vcx, |p, _| p.status()), Status::Playing);

    // Seek while hidden keeps the inhibitor off while the picture is off.
    script.sender().event(Event::Seeked(25_000));
    vcx.run_until_parked();
    assert_eq!(*awake.borrow(), [true, false]);

    let catalog = crate::test_catalogs::english();
    let (pic, strip, col) = player.read_with(vcx, |p, cx| {
        let (pic, strip) = look_view(p, &Facts::default(), &catalog, cx);
        let col = column_view(Some(p), 60_000, cx);
        (pic, strip, col)
    });
    assert!(strip.playing && col.playing);
    assert!(matches!(
        pic,
        Picture::Video {
            frame: Some(_),
            poster: false
        }
    ));

    visible.set(true);
    vcx.update(|window, _| window.refresh());
    vcx.run_until_parked();
    assert_eq!(script.take_commands(), [Command::Picture(true)]);
    assert_eq!(
        *awake.borrow(),
        [true, false, true],
        "inhibitor re-acquired on return while still playing"
    );
    assert!(
        vcx.update(|w, _| w.has_image_atlas_entry(&last)),
        "held frame re-uploaded on first return paint"
    );
}

#[gpui::test]
fn visible_video_with_slow_paints_below_limit_never_stops_picture(cx: &mut TestAppContext) {
    let Mounted {
        script,
        awake,
        visible,
        vcx,
        ..
    } = mount(cx);
    for round in 0..5_u8 {
        visible.set(false);
        let _ = feed_unpainted(&script, vcx, UNPAINTED_LIMIT - 1, round * 40 + 2);
        visible.set(true);
        vcx.update(|window, _| window.refresh());
        vcx.run_until_parked();
    }
    assert!(script.take_commands().is_empty());
    assert_eq!(*awake.borrow(), [true]);
}

#[gpui::test]
fn audio_only_never_sends_picture_command_when_hidden(cx: &mut TestAppContext) {
    let script = Rc::new(Script::default());
    let (player, awake) = new_player(cx, &script, false);
    for i in 0..(UNPAINTED_LIMIT * 2) {
        script.sender().event(Event::Position(i64::from(i) * 100));
        cx.run_until_parked();
    }
    assert!(script.take_commands().is_empty());
    assert_eq!(player.read_with(cx, |p, _| p.status()), Status::Playing);
    assert!(awake.borrow().is_empty());
}

#[gpui::test]
fn user_pause_or_end_while_hidden_stays_paused_and_keeps_inhibitor_off(cx: &mut TestAppContext) {
    // 1. User pause while hidden via PlayPause sends Command::Pause; returning restores picture only, never Play.
    let Mounted {
        script,
        player,
        awake,
        visible,
        vcx,
        ..
    } = mount(cx);
    visible.set(false);
    vcx.update(|window, _| window.refresh());
    vcx.run_until_parked();
    let _ = feed_unpainted(&script, vcx, UNPAINTED_LIMIT, 10);
    assert_eq!(script.take_commands(), [Command::Picture(false)]);

    player.update(vcx, |p, cx| p.remote(Remote::PlayPause, cx));
    assert_eq!(script.take_commands(), [Command::Pause]);
    script.sender().event(Event::Paused);
    vcx.run_until_parked();

    visible.set(true);
    vcx.update(|window, _| window.refresh());
    vcx.run_until_parked();
    assert_eq!(script.take_commands(), [Command::Picture(true)]);
    assert_eq!(player.read_with(vcx, |p, _| p.status()), Status::Paused);
    assert_eq!(
        *awake.borrow(),
        [true, false],
        "paused video does not re-acquire inhibitor on return"
    );

    // 2. Ending while hidden stays ended and keeps inhibitor off on return.
    player.update(vcx, |p, cx| p.toggle(cx));
    script.take_commands();
    script.sender().event(Event::Playing);
    vcx.run_until_parked();
    visible.set(false);
    vcx.update(|window, _| window.refresh());
    vcx.run_until_parked();
    let _ = feed_unpainted(&script, vcx, UNPAINTED_LIMIT, 60);
    assert_eq!(script.take_commands(), [Command::Picture(false)]);
    script.sender().event(Event::Ended);
    vcx.run_until_parked();

    visible.set(true);
    vcx.update(|window, _| window.refresh());
    vcx.run_until_parked();
    assert_eq!(script.take_commands(), [Command::Picture(true)]);
    assert_eq!(player.read_with(vcx, |p, _| p.status()), Status::Stopped);
    assert_eq!(awake.borrow().last(), Some(&false));

    // 3. Opening a new file while picture is off resets the gate cleanly.
    visible.set(false);
    vcx.update(|window, _| window.refresh());
    vcx.run_until_parked();
    player.update(vcx, |p, cx| p.open(subject("next.mp4", true), cx));
    assert!(!player.read_with(vcx, |p, _| p.picture_off()));
}
