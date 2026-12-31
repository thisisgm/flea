use super::*;

#[gpui::test]
fn quick_look_archive_and_empty_text_draw_compact_cards(cx: &mut TestAppContext) {
    use super::super::super::preview_tests::{answer, body, code_reply};
    use crate::g2::quick_look_overlay::{doc::View, Body};
    use gpui::{px, size};

    let (shell, mut cx, mut requests) = opened(cx);
    cx.simulate_resize(size(px(2560.), px(1440.)));
    let mut empty = file("1", "application-octet-stream");
    empty.kind = flea::ui_logic_preview_core::kinds::UNKNOWN_KIND.into();
    empty.size = 0;
    let mut code = file("empty.rs", "text-x-rust");
    code.size = 0;
    land(
        &shell,
        &mut cx,
        "/files",
        vec![empty, code, file("pair.zip", "application-zip")],
        3,
    );
    for (index, name, state) in [
        (0, "1", flea::ui_logic_preview_core::kinds::State::Text),
        (
            1,
            "empty.rs",
            flea::ui_logic_preview_core::kinds::State::Code,
        ),
    ] {
        set_cursor(&shell, &mut cx, index);
        cx.simulate_keystrokes("space");
        draw(&mut cx);
        let view = shell.read_with(&cx, |shell, _| {
            shell.quick_look.as_ref().unwrap().view.clone()
        });
        view.read_with(&cx, |look, _| {
            let subject = look.subject().unwrap();
            assert_eq!(subject.name, name);
            assert_eq!(subject.state, state);
            assert!(matches!(
                subject.body.doc().map(|doc| &doc.view),
                Some(View::Code(_))
            ));
        });
        for ask in sent(&mut requests, "code") {
            let reply = code_reply(token(&ask), &[], 0);
            answer(&shell, &mut cx, reply);
        }
        cx.advance_clock(std::time::Duration::from_millis(100));
        draw(&mut cx);
        assert_eq!(
            cx.debug_bounds("pv1-card").unwrap().size,
            size(px(440.), px(200.))
        );
        cx.simulate_keystrokes("escape");
        draw(&mut cx);
    }
    set_cursor(&shell, &mut cx, 2);
    cx.simulate_keystrokes("space");
    let Some(Body::Doc(doc)) = body(&shell, &mut cx) else {
        panic!("archive document");
    };
    let View::Archive(archive) = doc.view else {
        panic!("archive view");
    };
    archive.update(&mut cx, |archive, cx| {
        assert!(archive.answered(
            "/files/pair.zip",
            flea::ui_logic_doc_preview::archive::Meta {
                entries: 2,
                unpacked: 20,
                failed: false,
                names: vec![("one.txt".into(), false), ("two.txt".into(), false)],
            },
            cx
        ));
    });
    draw(&mut cx);
    assert_eq!(
        cx.debug_bounds("pv1-card").unwrap().size,
        size(px(440.), px(200.))
    );
    close(&shell, &mut cx);
}

#[gpui::test]
fn quick_look_key_burst_skips_requests_until_the_cursor_settles(cx: &mut TestAppContext) {
    use std::time::Duration;

    let (shell, mut cx, mut requests) = opened(cx);
    let rows = ["a.png", "b.png", "c.png", "d.png"].map(|name| file(name, "image-png"));
    land(&shell, &mut cx, "/files", rows.to_vec(), rows.len());
    set_cursor(&shell, &mut cx, 0);
    cx.simulate_keystrokes("space");
    draw(&mut cx);
    assert_eq!(sent(&mut requests, "meta").len(), 1);
    cx.simulate_keystrokes("down");
    draw(&mut cx);
    assert_eq!(
        sent(&mut requests, "meta").len(),
        1,
        "isolated steps open immediately"
    );
    for index in [2, 3] {
        cx.advance_clock(Duration::from_millis(25));
        cx.simulate_keystrokes("down");
        draw(&mut cx);
        assert!(sent(&mut requests, "meta").is_empty());
        assert_eq!(read(&shell, &mut cx, "cursor", &[]), index.to_string());
    }
    cx.advance_clock(Duration::from_millis(70));
    draw(&mut cx);
    let asks = sent(&mut requests, "meta");
    assert_eq!(asks.len(), 1, "only the settled row requests metadata");
    assert_eq!(
        asks[0].get("row").and_then(flea::jsondoc::Json::as_f64),
        Some(3.)
    );
    close(&shell, &mut cx);
}

#[gpui::test]
fn quick_look_prefetches_the_png_neighbour_and_skips_the_gif_name(cx: &mut TestAppContext) {
    use super::super::super::{
        preview_quality_tests::{wait, Root},
        preview_tests::{answer, opened_at, press},
    };
    use crate::preview_quality::reuse::decodes;

    let root = Root::new();
    let still = root.0.join("still.png");
    let animation = root.0.join("animation.gif");
    image::RgbImage::new(16, 16).save(&still).unwrap();
    // The bytes can decode as a still, so zero decodes exercises the Shell's name filter.
    std::fs::copy(&still, &animation).unwrap();
    let folder = root.0.to_str().unwrap();
    let (shell, mut cx, mut requests) = opened_at(cx, folder);
    land(
        &shell,
        &mut cx,
        folder,
        vec![
            file("still.png", "image-png"),
            file("photo.png", "image-png"),
            file("animation.gif", "image-gif"),
        ],
        3,
    );
    set_cursor(&shell, &mut cx, 1);
    press(&mut cx, "space");
    let asked = token(&sent(&mut requests, "meta")[0]);
    answer(
        &shell,
        &mut cx,
        format!(r#"{{"t":"meta","row":1,"token":{asked},"w":1200,"h":800,"orient":1}}"#),
    );
    // The forward GIF neighbour would be processed before the backward PNG neighbour.
    wait(&mut cx, |_| decodes(&still) > 0);
    assert_eq!(decodes(&animation), 0);
    close(&shell, &mut cx);
}

#[gpui::test]
fn the_cursor_keys_still_move_under_a_mounted_view(cx: &mut TestAppContext) {
    use super::super::super::quick_look_body_tests::{doc_kind, mounted, open_kind};

    let (shell, mut cx, _requests, _) = mounted(cx);
    open_kind(&shell, &mut cx, "notes.txt");
    let at = read(&shell, &mut cx, "cursor", &[]);
    cx.simulate_keystrokes("down");
    draw(&mut cx);
    assert_ne!(
        read(&shell, &mut cx, "cursor", &[]),
        at,
        "the cursor moved under the card"
    );
    assert_eq!(read(&shell, &mut cx, "previewOpen", &[]), "true");
    assert_eq!(
        doc_kind(&shell, &mut cx),
        Some("text"),
        "the card follows onto main.rs"
    );
    assert_eq!(
        shell.read_with(&cx, |shell, cx| shell
            .quick_look
            .as_ref()
            .unwrap()
            .view
            .read(cx)
            .subject()
            .unwrap()
            .name
            .clone()),
        "main.rs"
    );
    close(&shell, &mut cx);
}

#[gpui::test]
fn a_cached_picture_reveals_on_the_second_key_of_a_burst(cx: &mut TestAppContext) {
    use super::super::super::{preview_quality_tests::Root, preview_tests::opened_at};
    use std::sync::Arc;

    let root = Root::new();
    let cached = root.0.join("c.png");
    image::RgbImage::new(16, 16).save(&cached).unwrap();
    let folder = root.0.to_str().unwrap();
    let (shell, mut cx, _requests) = opened_at(cx, folder);
    let rows = ["a.png", "b.png", "c.png"].map(|name| file(name, "image-png"));
    land(&shell, &mut cx, folder, rows.to_vec(), rows.len());
    set_cursor(&shell, &mut cx, 0);
    cx.simulate_keystrokes("space");
    let look = shell.read_with(&cx, |shell, _| {
        shell.quick_look.as_ref().unwrap().view.clone()
    });
    let image = Arc::new(gpui::RenderImage::from_bgra(16, 16, vec![255; 1024]).unwrap());
    look.update(&mut cx, |look, cx| {
        look.seed_picture_cache(&cached, image.clone(), cx)
    });

    cx.simulate_keystrokes("down");
    cx.simulate_keystrokes("down");
    look.read_with(&cx, |look, _| {
        assert_eq!(look.subject().unwrap().name, "c.png");
        assert!(look.is_revealed());
        assert!(Arc::ptr_eq(&look.svg_raster().unwrap(), &image));
    });
    close(&shell, &mut cx);
}

#[path = "quick_look_pdf_cursor_tests.rs"]
mod pdf_cursor;
