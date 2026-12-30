//! Issue #523: preview.nameBar optionally draws Quick Look's header bar over pictures, video and audio.
use super::super::gh_preview_proof_tests::opened_at;
use super::super::preview_tests::{answer, body, close, draw, file, press, sent, token};
use super::super::quick_look_body_tests::{mounted, open_kind};
use super::super::test_shell::{land, set_cursor};
use crate::{
    g2::quick_look_overlay::{doc::View, Body, Hit},
    window::u07_tests::read,
};
use flea::{
    jsondoc,
    ui_logic_doc_preview::archive,
    ui_logic_media_preview::frame::{Command, Event},
};
use gpui::{px, TestAppContext};

fn picture_dir(tag: &str, linked: bool) -> std::path::PathBuf {
    let parent = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../.superpowers/quick-look-name-bar");
    std::fs::create_dir_all(&parent).unwrap();
    let output = std::process::Command::new("mktemp")
        .arg("-d")
        .arg(parent.join(format!("{tag}.XXXXXXXX")))
        .output()
        .unwrap();
    assert!(output.status.success());
    let root = std::path::PathBuf::from(String::from_utf8(output.stdout).unwrap().trim())
        .canonicalize()
        .unwrap();
    std::fs::write(root.join(".flea-test-sandbox"), "Quick Look nameBar").unwrap();
    let target = if linked { "photo.png" } else { "shot.png" };
    image::RgbaImage::from_pixel(1600, 1200, image::Rgba([40, 120, 200, 255]))
        .save(root.join(target))
        .unwrap();
    if linked {
        std::os::unix::fs::symlink("photo.png", root.join("shot.png")).unwrap();
    }
    root
}

fn wait_for_raster(shell: &gpui::Entity<crate::state::Shell>, cx: &mut gpui::VisualTestContext) {
    let start = std::time::Instant::now();
    loop {
        draw(cx);
        if shell.read_with(cx, |shell, cx| {
            shell
                .quick_look
                .as_ref()
                .and_then(|host| host.view.read(cx).svg_raster())
                .is_some()
        }) {
            return;
        }
        assert!(
            start.elapsed() < std::time::Duration::from_secs(30),
            "picture decodes"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

#[gpui::test]
fn plain_picture_draws_bar_and_fits_below_it_when_name_bar_enabled(cx: &mut TestAppContext) {
    let root = picture_dir("plain", false);
    let (shell, mut cx, mut requests) = opened_at(cx, &root);
    shell.update(&mut cx, |shell, _| {
        shell.launch.settings.data = jsondoc::parse(r#"{"preview":{"nameBar":true}}"#).unwrap();
    });
    land(
        &shell,
        &mut cx,
        &root.to_string_lossy(),
        vec![file("shot.png", "image-x-generic")],
        1,
    );
    set_cursor(&shell, &mut cx, 0);
    press(&mut cx, "space");
    let asks = sent(&mut requests, "meta");
    assert_eq!(asks.len(), 1);
    answer(
        &shell,
        &mut cx,
        format!(
            r#"{{"t":"meta","row":0,"token":{},"w":1600,"h":1200,"orient":1,"target":""}}"#,
            token(&asks[0])
        ),
    );
    wait_for_raster(&shell, &mut cx);
    assert!(matches!(body(&shell, &mut cx), Some(Body::Image { .. })));
    let card = cx.debug_bounds("pv1-card").expect("image card draws");
    let bar = cx.debug_bounds("pv1-bar").expect("name bar draws");
    let picture = cx.debug_bounds("pv1-picture").expect("picture draws");
    assert!(cx.debug_bounds("pv1-close").is_some(), "close slot draws");
    assert_eq!(bar.origin.y, card.origin.y + px(1.));
    assert_eq!(bar.size.height, px(30.));
    assert_eq!(bar.size.width, picture.size.width);
    assert_eq!(picture.origin.x, card.origin.x + px(1.));
    assert_eq!(picture.origin.y, bar.origin.y + bar.size.height);
    assert_eq!(card.size.width - px(2.), picture.size.width);
    assert_eq!(
        card.size.height - px(2.),
        picture.size.height + bar.size.height
    );
    assert_eq!(picture.size.width, px(723.));
    // Tab focuses Close and Enter closes Quick Look.
    cx.simulate_keystrokes("tab");
    draw(&mut cx);
    assert_eq!(
        shell.read_with(&cx, |shell, cx| {
            shell.quick_look.as_ref().unwrap().view.read(cx).focused()
        }),
        Some(Hit::Close)
    );
    cx.simulate_keystrokes("enter");
    draw(&mut cx);
    assert_eq!(read(&shell, &mut cx, "previewOpen", &[]), "false");
    close(&shell, &mut cx);
}

#[gpui::test]
fn symlinked_picture_keeps_its_single_link_bar_when_name_bar_enabled(cx: &mut TestAppContext) {
    let root = picture_dir("link", true);
    let (shell, mut cx, mut requests) = opened_at(cx, &root);
    shell.update(&mut cx, |shell, _| {
        shell.launch.settings.data = jsondoc::parse(r#"{"preview":{"nameBar":true}}"#).unwrap();
    });
    let mut row = file("shot.png", "image-x-generic");
    row.mode = 0o120777;
    row.link = Some("photo.png".into());
    land(&shell, &mut cx, &root.to_string_lossy(), vec![row], 1);
    set_cursor(&shell, &mut cx, 0);
    press(&mut cx, "space");
    let asks = sent(&mut requests, "meta");
    assert_eq!(asks.len(), 1);
    answer(
        &shell,
        &mut cx,
        format!(
            r#"{{"t":"meta","row":0,"token":{},"w":1600,"h":1200,"orient":1,"target":"photo.png"}}"#,
            token(&asks[0])
        ),
    );
    wait_for_raster(&shell, &mut cx);
    assert!(
        matches!(body(&shell, &mut cx), Some(Body::Link { target, .. }) if target == "→ photo.png")
    );
    let card = cx.debug_bounds("pv1-card").expect("image card draws");
    let bar = cx.debug_bounds("pv1-bar").expect("link bar draws");
    let picture = cx.debug_bounds("pv1-picture").expect("picture draws");
    assert!(cx.debug_bounds("pv1-bar-mark:flea-mark:symlink").is_some());
    assert_eq!(bar.origin.y, card.origin.y + px(1.));
    assert_eq!(bar.size.height, px(30.));
    assert_eq!(bar.size.width, picture.size.width);
    assert_eq!(picture.origin.x, card.origin.x + px(1.));
    assert_eq!(picture.origin.y, bar.origin.y + bar.size.height);
    assert_eq!(card.size.width - px(2.), picture.size.width);
    assert_eq!(
        card.size.height - px(2.),
        picture.size.height + bar.size.height
    );
    assert_eq!(picture.size.width, px(723.));
    close(&shell, &mut cx);
}

#[gpui::test]
fn toggling_name_bar_live_updates_picture_and_clears_close_focus(cx: &mut TestAppContext) {
    let root = picture_dir("live", false);
    let (shell, mut cx, mut requests) = opened_at(cx, &root);
    shell.update(&mut cx, |shell, _| {
        shell.launch.settings.data = jsondoc::parse(r#"{"preview":{"nameBar":true}}"#).unwrap();
    });
    land(
        &shell,
        &mut cx,
        &root.to_string_lossy(),
        vec![file("shot.png", "image-x-generic")],
        1,
    );
    set_cursor(&shell, &mut cx, 0);
    press(&mut cx, "space");
    let asks = sent(&mut requests, "meta");
    answer(
        &shell,
        &mut cx,
        format!(
            r#"{{"t":"meta","row":0,"token":{},"w":1600,"h":1200,"orient":1,"target":""}}"#,
            token(&asks[0])
        ),
    );
    wait_for_raster(&shell, &mut cx);
    cx.simulate_keystrokes("tab");
    draw(&mut cx);
    assert_eq!(
        shell.read_with(&cx, |shell, cx| {
            shell.quick_look.as_ref().unwrap().view.read(cx).focused()
        }),
        Some(Hit::Close)
    );
    let off = jsondoc::parse(r#"{"preview":{"nameBar":false}}"#).unwrap();
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.apply_settings(off.clone(), window, cx)
        });
    });
    wait_for_raster(&shell, &mut cx);
    assert!(cx.debug_bounds("pv1-bar").is_none(), "bar leaves live");
    let card = cx.debug_bounds("pv1-card").expect("image card draws");
    let picture = cx.debug_bounds("pv1-picture").expect("picture draws");
    assert_eq!(picture.origin.y, card.origin.y);
    assert_eq!(picture.size.height, card.size.height);
    assert_eq!(
        shell.read_with(&cx, |shell, cx| {
            shell.quick_look.as_ref().unwrap().view.read(cx).focused()
        }),
        None
    );
    close(&shell, &mut cx);
}

fn check_media(cx: &mut TestAppContext, name: &str, kind: &str, enabled: bool) -> (f32, u32, f32) {
    let (shell, mut cx, _requests, script) = mounted(cx);
    shell.update(&mut cx, |shell, _| {
        shell.launch.settings.data =
            jsondoc::parse(&format!(r#"{{"preview":{{"nameBar":{enabled}}}}}"#)).unwrap();
    });
    land(
        &shell,
        &mut cx,
        "/files",
        vec![file(name, &format!("{kind}-generic"))],
        2,
    );
    set_cursor(&shell, &mut cx, 0);
    cx.simulate_keystrokes("space");
    draw(&mut cx);
    assert!(script.feeds.borrow()[0].event(Event::Loaded {
        video: kind == "video",
        duration_ms: 20_000,
    }));
    if kind == "video" {
        script.frame();
    }
    draw(&mut cx);
    let card = cx.debug_bounds("pv1-card").expect("media card draws");
    let media = cx.debug_bounds("pv1-media").expect("media surface draws");
    let resized_h = script
        .commands
        .borrow()
        .iter()
        .rev()
        .find_map(|command| match command {
            Command::Resize(_, h) => Some(*h),
            _ => None,
        })
        .unwrap_or_else(|| script.starts.borrow()[0].box_h);
    if enabled {
        let bar = cx.debug_bounds("pv1-bar").expect("media name bar draws");
        assert!(cx.debug_bounds("pv1-close").is_some(), "close slot draws");
        assert_eq!(bar.origin.y, card.origin.y + px(1.));
        assert_eq!(bar.size.height, px(30.));
        assert_eq!(media.origin.y, bar.origin.y + bar.size.height);
        assert_eq!(
            media.size.height,
            card.size.height - px(2.) - bar.size.height
        );
        // Tab walks Close -> Volume -> None; Shift+Tab walks Volume -> Close -> None.
        let focus = |cx: &mut gpui::VisualTestContext| {
            shell.read_with(cx, |shell, cx| {
                shell.quick_look.as_ref().unwrap().view.read(cx).focused()
            })
        };
        cx.simulate_keystrokes("tab");
        draw(&mut cx);
        assert_eq!(focus(&mut cx), Some(Hit::Close));
        cx.simulate_keystrokes("tab");
        draw(&mut cx);
        assert_eq!(focus(&mut cx), Some(Hit::Volume));
        cx.simulate_keystrokes("tab");
        draw(&mut cx);
        assert_eq!(focus(&mut cx), None);
        cx.simulate_keystrokes("shift-tab");
        draw(&mut cx);
        assert_eq!(focus(&mut cx), Some(Hit::Volume));
        cx.simulate_keystrokes("shift-tab");
        draw(&mut cx);
        assert_eq!(focus(&mut cx), Some(Hit::Close));
        cx.simulate_keystrokes("enter");
        draw(&mut cx);
        assert_eq!(read(&shell, &mut cx, "previewOpen", &[]), "false");
    } else {
        assert!(cx.debug_bounds("pv1-bar").is_none());
        assert_eq!(media.origin.y, card.origin.y + px(1.));
        assert_eq!(media.size.height, card.size.height - px(2.));
    }
    let scale = cx.update(|window, _| window.scale_factor());
    close(&shell, &mut cx);
    (f32::from(media.size.height), resized_h, scale)
}

#[gpui::test]
fn video_and_audio_size_cleanly_below_name_bar_when_enabled(cx: &mut TestAppContext) {
    for (name, kind) in [("clip.mp4", "video"), ("song.mp3", "audio")] {
        let (off_h, off_px, scale) = check_media(cx, name, kind, false);
        let (on_h, on_px, _) = check_media(cx, name, kind, true);
        assert_eq!(off_h - on_h, 30., "{name} media body shrinks by bar height");
        assert_eq!(
            off_px - on_px,
            (30. * scale).round() as u32,
            "{name} player pixel box shrinks by bar height times device scale"
        );
    }
}

#[gpui::test]
fn archive_keeps_its_own_heading_with_no_bar_when_name_bar_enabled(cx: &mut TestAppContext) {
    let (shell, mut cx, _requests, _script) = mounted(cx);
    shell.update(&mut cx, |shell, _| {
        shell.launch.settings.data = jsondoc::parse(r#"{"preview":{"nameBar":true}}"#).unwrap();
    });
    open_kind(&shell, &mut cx, "pack.zip");
    let Some(Body::Doc(doc)) = body(&shell, &mut cx) else {
        panic!("archive mounted")
    };
    let View::Archive(view) = doc.view else {
        panic!("archive view")
    };
    let meta = archive::Meta {
        entries: 1,
        unpacked: 12,
        failed: false,
        names: vec![("readme.txt".into(), false)],
    };
    cx.update(|_, cx| {
        view.update(cx, |view, cx| {
            assert!(view.answered("/files/pack.zip", meta.clone(), cx))
        })
    });
    draw(&mut cx);
    assert!(
        cx.debug_bounds("pv1-bar").is_none(),
        "archives keep their own name heading even with preview.nameBar on"
    );
    close(&shell, &mut cx);
}

#[gpui::test]
fn floating_video_with_known_source_tightens_card_around_video_under_name_bar(
    cx: &mut TestAppContext,
) {
    let (shell, mut cx, _requests, script) = mounted(cx);
    shell.update(&mut cx, |shell, _| {
        shell.launch.settings.data = jsondoc::parse(r#"{"preview":{"nameBar":true}}"#).unwrap();
    });
    land(
        &shell,
        &mut cx,
        "/files",
        vec![file("clip.mp4", "video-generic")],
        2,
    );
    set_cursor(&shell, &mut cx, 0);
    cx.simulate_keystrokes("space");
    draw(&mut cx);
    assert!(script.feeds.borrow()[0].event(Event::Loaded {
        video: true,
        duration_ms: 20_000,
    }));
    assert!(script.feeds.borrow()[0].event(Event::Source {
        width: 1200,
        height: 900,
    }));
    script.frame();
    draw(&mut cx);
    let card = cx.debug_bounds("pv1-card").expect("video card draws");
    let bar = cx.debug_bounds("pv1-bar").expect("video name bar draws");
    let media = cx.debug_bounds("pv1-media").expect("video surface draws");
    assert_eq!(bar.origin.y, card.origin.y + px(1.));
    assert_eq!(bar.size.width, media.size.width);
    assert_eq!(card.size.width - px(2.), media.size.width);
    let strip = f32::from(px(crate::g2::media_preview::ink::size::STRIP));
    let video_h = f32::from(media.size.height) - strip;
    assert_eq!(
        f32::from(media.size.width),
        (video_h * 1200. / 900.).round(),
        "4:3 video card narrows to fitted video width with zero pillarbox strips"
    );
    close(&shell, &mut cx);
}
