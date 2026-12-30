//! Quick Look's IPC clock follows its own player and returns the column clock's absent sentinel otherwise.
use super::preview_tests::{close, draw};
use super::quick_look_body_tests::{mounted, open_kind};
use crate::window::u07_tests::read;
use flea::ui_logic_media_preview::frame::Event;
use gpui::TestAppContext;

fn clock(cx: &mut TestAppContext, name: &str, video: bool) {
    let (shell, mut cx, _requests, script) = mounted(cx);
    open_kind(&shell, &mut cx, name);
    for event in [
        Event::Loaded {
            video,
            duration_ms: 20_000,
        },
        Event::Playing,
        Event::Position(1_000),
    ] {
        assert!(script.feeds.borrow()[0].event(event));
    }
    draw(&mut cx);
    assert_eq!(read(&shell, &mut cx, "previewPosition", &[]), "1000");
    assert!(script.feeds.borrow()[0].event(Event::Position(1_750)));
    draw(&mut cx);
    assert_eq!(
        read(&shell, &mut cx, "previewPosition", &[]),
        "1750",
        "IPC sees the advancing Quick Look player clock in milliseconds"
    );
    cx.simulate_keystrokes("escape");
    draw(&mut cx);
    assert_eq!(
        read(&shell, &mut cx, "previewPosition", &[]),
        "-1",
        "a closed card has no clock"
    );
    open_kind(&shell, &mut cx, "notes.txt");
    assert_eq!(read(&shell, &mut cx, "previewOpen", &[]), "true");
    assert_eq!(read(&shell, &mut cx, "previewKind", &[]), "text");
    assert_eq!(
        read(&shell, &mut cx, "previewPosition", &[]),
        "-1",
        "a document has no media clock"
    );
    close(&shell, &mut cx);
}

#[gpui::test]
fn audio_preview_position_reads_the_advancing_quick_look_clock(cx: &mut TestAppContext) {
    clock(cx, "song.ogg", false);
}

#[gpui::test]
fn video_preview_position_reads_the_advancing_quick_look_clock(cx: &mut TestAppContext) {
    clock(cx, "clip.mp4", true);
}

#[gpui::test]
fn gh364_down_starts_a_fresh_autoplay_video_and_accepts_its_picture_and_clock(
    cx: &mut TestAppContext,
) {
    use super::{
        preview_tests::{body, file},
        test_shell::{land, set_cursor},
    };
    use crate::g2::quick_look_overlay::{doc::View, Body};
    use flea::ui_logic_media_preview::player::Status;

    use std::sync::Arc;

    let (shell, mut cx, _requests, script) = mounted(cx);
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            assert!(shell
                .step(0, crate::window::navigate::Step::Refresh(None), window, cx)
                .unwrap());
        });
    });
    land(
        &shell,
        &mut cx,
        "/files",
        vec![file("a.mp4", "video-mp4"), file("b.mp4", "video-mp4")],
        2,
    );
    set_cursor(&shell, &mut cx, 0);
    cx.simulate_keystrokes("space");
    draw(&mut cx);

    let mut previous = None;
    for (index, name) in ["a.mp4", "b.mp4", "a.mp4", "b.mp4"].into_iter().enumerate() {
        if index > 0 {
            cx.simulate_keystrokes(if index % 2 == 1 { "down" } else { "up" });
            draw(&mut cx);
        }
        let Some(Body::Doc(doc)) = body(&shell, &mut cx) else {
            panic!("video document for {name} at step {index}")
        };
        assert_eq!(doc.path, format!("/files/{name}"));
        let View::Media(media) = doc.view else {
            panic!("video player")
        };
        let id = media.player.entity_id();
        assert_ne!(
            previous,
            Some(id),
            "following a clip creates its own player"
        );
        previous = Some(id);
        media.player.read_with(&cx, |player, _| {
            let subject = player.subject.as_ref().unwrap();
            assert_eq!(subject.path, std::path::Path::new("/files").join(name));
            assert!(subject.autoplay && subject.video);
            assert_eq!(player.status(), Status::Loading);
        });
        assert_eq!(script.feeds.borrow().len(), index + 1);
        let feed = script.feeds.borrow()[index].clone();
        assert!(feed.event(Event::Loaded {
            video: true,
            duration_ms: 20_000
        }));
        assert!(feed.event(Event::Playing));
        assert!(feed.event(Event::Position(1_000 + index as i64)));
        let buffer = image::RgbaImage::from_raw(2, 2, vec![index as u8; 16]).unwrap();
        let picture = Arc::new(crate::image_frame::still(buffer));
        let picture_id = picture.id;
        feed.frame(picture);
        draw(&mut cx);
        assert_eq!(
            read(&shell, &mut cx, "previewPosition", &[]),
            (1_000 + index).to_string()
        );
        media.player.read_with(&cx, |player, _| {
            assert_eq!(player.status(), Status::Playing);
            assert_eq!(
                player.frame.as_ref().map(|frame| frame.id),
                Some(picture_id)
            );
        });
    }
    close(&shell, &mut cx);
}

// EY-435: an open Quick Look video reads previewMediaLoaded true, and previewPosition proves a seek key moved the clock.
#[gpui::test]
fn ey435_quick_look_media_loaded_and_seek_keys_move_the_position(cx: &mut TestAppContext) {
    use flea::ui_logic_preview_core::keys::SEEK_MS;
    let (shell, mut cx, _requests, script) = mounted(cx);
    open_kind(&shell, &mut cx, "clip.mp4");
    for event in [
        Event::Loaded {
            video: true,
            duration_ms: 20_000,
        },
        Event::Playing,
        Event::Position(1_000),
    ] {
        assert!(script.feeds.borrow()[0].event(event));
    }
    draw(&mut cx);
    assert_eq!(read(&shell, &mut cx, "previewMediaLoaded", &[]), "true");
    let before: i64 = read(&shell, &mut cx, "previewPosition", &[])
        .parse()
        .unwrap();
    cx.simulate_keystrokes("right");
    draw(&mut cx);
    let forward: i64 = read(&shell, &mut cx, "previewPosition", &[])
        .parse()
        .unwrap();
    assert_eq!(forward, before + SEEK_MS, "seekForward");
    cx.simulate_keystrokes("left");
    draw(&mut cx);
    let back: i64 = read(&shell, &mut cx, "previewPosition", &[])
        .parse()
        .unwrap();
    assert_eq!(back, before, "seekBack");
    open_kind(&shell, &mut cx, "notes.txt");
    assert_eq!(read(&shell, &mut cx, "previewMediaLoaded", &[]), "false");
    close(&shell, &mut cx);
}

#[gpui::test]
fn quick_look_tab_reveals_volume_and_arrows_adjust_only_while_focused(cx: &mut TestAppContext) {
    use super::preview_tests::body;
    use crate::g2::{
        media_preview::sound::MediaSound,
        quick_look_overlay::{doc::View, Body},
    };
    use std::{cell::RefCell, rc::Rc, time::Duration};

    let (shell, mut cx, _requests, script) = mounted(cx);
    let saved = Rc::new(RefCell::new(Vec::new()));
    let record = saved.clone();
    cx.update(|_, cx| {
        MediaSound::install(
            95,
            Some(Rc::new(move |level, _| record.borrow_mut().push(level))),
            cx,
        );
    });
    open_kind(&shell, &mut cx, "clip.mp4");
    for event in [
        Event::Loaded {
            video: true,
            duration_ms: 20_000,
        },
        Event::Playing,
        Event::Position(1_000),
    ] {
        assert!(script.feeds.borrow()[0].event(event));
    }
    script.frame();
    draw(&mut cx);
    let visible = |cx: &mut gpui::VisualTestContext| {
        read(&shell, cx, "previewStrip", &[]).starts_with(r#"{"visible":true,"#)
    };
    cx.advance_clock(Duration::from_secs(5));
    draw(&mut cx);
    assert!(!visible(&mut cx));
    cx.simulate_keystrokes("tab");
    draw(&mut cx);
    assert!(visible(&mut cx));
    cx.advance_clock(Duration::from_secs(5));
    draw(&mut cx);
    assert!(
        visible(&mut cx),
        "focus keeps a playing video's strip visible"
    );
    cx.simulate_keystrokes("right up down left");
    draw(&mut cx);
    assert_eq!(read(&shell, &mut cx, "previewPosition", &[]), "1000");
    assert_eq!(&*saved.borrow(), &[100, 95, 90]);
    let Some(Body::Doc(doc)) = body(&shell, &mut cx) else {
        panic!("video")
    };
    let View::Media(media) = doc.view else {
        panic!("media player")
    };
    let adjust = media
        .caches
        .strip
        .borrow()
        .volume
        .as_ref()
        .unwrap()
        .adjust
        .clone();
    cx.update(|_, cx| adjust(5, cx));
    draw(&mut cx);
    assert_eq!(cx.read(|cx| MediaSound::get(cx).volume()), 95);
    cx.simulate_keystrokes("shift-tab right");
    draw(&mut cx);
    assert_eq!(read(&shell, &mut cx, "previewPosition", &[]), "6000");
    cx.advance_clock(Duration::from_secs(5));
    draw(&mut cx);
    assert!(!visible(&mut cx));
    cx.update(|_, cx| adjust(-5, cx));
    cx.simulate_keystrokes("shift-tab");
    draw(&mut cx);
    assert!(visible(&mut cx));
    cx.simulate_keystrokes("escape");
    draw(&mut cx);
    cx.update(|_, cx| adjust(-5, cx));
    assert_eq!(
        &*saved.borrow(),
        &[100, 95, 90, 95],
        "hidden and closed controls retire"
    );
    close(&shell, &mut cx);
}
