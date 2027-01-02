use super::*;
use crate::g2::quick_look_overlay::{PluginPage, RasterRefusal};
use gpui::{px, size};
use std::path::Path;
use std::sync::Arc;

fn text_page(title: &str) -> String {
    let line = "A line long enough to wrap in a narrow text preview. ".repeat(24);
    let text = jsondoc::render_compact(&Json::Str(format!(
        "{title}\n{}",
        (line + "\n").repeat(199)
    )));
    format!(r#"{{"op":"preview","text":{text},"pages":2}}"#)
}

fn scroll_y(rig: &mut Rig) -> f64 {
    rig.code()
        .read_with(&rig.cx, |code, _| code.observed_scroll_y())
}

#[gpui::test]
fn quick_look_plugin_pages_scroll_before_turning(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, "text");
    let ask = rig.ask(0, "/files/a.torrent");
    rig.answer(&ask, &text_page("First"));
    assert_eq!(scroll_y(&mut rig), 0.);
    rig.key("pagedown");
    assert!(scroll_y(&mut rig) > 0.);
    assert!(preview_asks(&mut rig.lines).is_empty());
    for _ in 0..20 {
        let before = scroll_y(&mut rig);
        rig.key("pagedown");
        if scroll_y(&mut rig) == before {
            break;
        }
        assert!(preview_asks(&mut rig.lines).is_empty());
    }
    let ask = rig.ask(1, "/files/a.torrent");
    rig.answer(&ask, &text_page("Second"));
    assert_eq!(scroll_y(&mut rig), 0.);
    rig.key("ctrl-d");
    let down = scroll_y(&mut rig);
    assert!(down > 0.);
    rig.key("shift-f->F");
    assert!(scroll_y(&mut rig) > down);
    rig.key("ctrl-u");
    assert_eq!(scroll_y(&mut rig), down);
    rig.key("shift-b->B");
    assert_eq!(scroll_y(&mut rig), 0.);
    rig.key("pagedown");
    assert!(scroll_y(&mut rig) > 0.);
    assert!(preview_asks(&mut rig.lines).is_empty());
    let code = rig.code();
    let before = code.read_with(&rig.cx, |code, _| code.wrap);
    rig.key("w");
    assert_ne!(code.read_with(&rig.cx, |code, _| code.wrap), before);
}

#[gpui::test]
fn quick_look_plugin_pages_coalesces_twenty_turns(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, "text");
    let ask = rig.ask(0, "/files/a.torrent");
    rig.answer(&ask, r#"{"op":"preview","text":"First","pages":30}"#);
    rig.key("pagedown");
    let ask = rig.ask(1, "/files/a.torrent");
    for _ in 1..20 {
        rig.key("pagedown");
    }
    let pending = rig
        .cx
        .update(|_, cx| crate::g2::plugins::service(cx).read(cx).pending_count());
    assert_eq!(pending, 1, "page requests share the host's bounded queue");
    assert!(preview_asks(&mut rig.lines).is_empty());
    rig.cx.update(|_, cx| {
        let request = jsondoc::parse(r#"{"op":"action","action":"test"}"#).unwrap();
        assert!(
            crate::g2::plugins::service(cx)
                .update(cx, |host, cx| {
                    host.request("example.other", request, cx)
                })
                .is_some(),
            "unrelated plugin can still submit work"
        );
    });
    rig.answer(&ask, r#"{"op":"preview","text":"Second","pages":30}"#);
    rig.assert_text("First");
    let latest = rig.ask(20, "/files/a.torrent");
    rig.answer(&latest, r#"{"op":"preview","text":"Page 21","pages":30}"#);
    rig.assert_text("Page 21");
    assert!(!preview_notice(&mut rig).contains("Preview action failed"));
}

fn preview_notice(rig: &mut Rig) -> String {
    rig.shell.update(&mut rig.cx, |shell, cx| {
        let catalog = shell.locale.catalog.clone();
        shell.status_messages(cx, |messages, _| messages.notice_text(&catalog))
    })
}

fn png_reply(path: &Path, pages: u32) -> String {
    let path = jsondoc::render_compact(&Json::Str(path.to_str().unwrap().to_owned()));
    format!(r#"{{"op":"preview","png":{path},"width":120,"height":240,"pages":{pages}}}"#)
}

fn png_fixture(path: &Path) {
    image::RgbaImage::from_pixel(120, 240, image::Rgba([42, 99, 144, 255]))
        .save(path)
        .unwrap();
}

fn pixels(rig: &Rig) -> Option<Arc<gpui::RenderImage>> {
    rig.shell.read_with(&rig.cx, |shell, cx| {
        shell
            .quick_look
            .as_ref()
            .unwrap()
            .view
            .read(cx)
            .svg_raster()
    })
}

#[gpui::test]
fn quick_look_plugin_pages_keeps_good_raster_on_refusal(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, "png");
    let fixture = crate::dirwake::tests::scratch("plugin-pages-refusal");
    let first = fixture.path().join("first.png");
    let bad = fixture.path().join("bad.png");
    png_fixture(&first);
    std::fs::write(&bad, b"unreadable PNG").unwrap();
    let ask = rig.ask(0, "/files/a.torrent");
    rig.answer(&ask, &png_reply(&first, 3));
    let first_pixels = pixels(&rig).unwrap();
    rig.key("tab");
    rig.assert_focus(Hit::Strip(1));
    rig.key("enter");
    let ask = rig.ask(1, "/files/a.torrent");
    rig.answer(&ask, &png_reply(&bad, 3));
    assert!(pixels(&rig).is_some_and(|after| Arc::ptr_eq(&first_pixels, &after)));
    rig.assert_focus(Hit::Strip(1));
    assert_eq!(counter(&rig).as_deref(), Some("1 / 3"));
    assert!(preview_notice(&mut rig).contains("Preview action failed"));
    rig.key("tab");
    rig.assert_focus(Hit::Close);
}

#[gpui::test]
fn quick_look_plugin_pages_compact_png_fits_large_type(cx: &mut TestAppContext) {
    let fixture = crate::dirwake::tests::scratch("plugin-pages-compact");
    let first = fixture.path().join("first.png");
    png_fixture(&first);
    for width in [560., 1280.] {
        for rtl in [false, true] {
            let mut rig = Rig::new(cx, "png");
            rig.cx.simulate_resize(size(px(width), px(800.)));
            if rtl {
                super::super::super::rtl_mirror_tests::arabic(&rig.shell, &mut rig.cx);
            }
            rig.cx.update(|window, cx| {
                rig.shell.update(cx, |shell, cx| {
                    let patch = jsondoc::parse(r#"{"display":{"textSize":{"mode":20}}}"#).unwrap();
                    let data = flea::uistate::patched(&shell.launch.settings.data, &patch).unwrap();
                    shell.apply_settings(data, window, cx);
                });
            });
            let ask = rig.ask(0, "/files/a.torrent");
            rig.answer(&ask, &png_reply(&first, 10_000));
            assert_controls_fit(&mut rig, false);
            update_look(&mut rig, |look, cx| {
                let mut subject = look.subject().unwrap().clone();
                // The layout case jumps straight to the last page with the same PNG.
                subject.body = Body::Image {
                    path: first.clone(),
                    w: 120.,
                    h: 240.,
                };
                look.open_with_plugin_page(
                    subject,
                    true,
                    Some(PluginPage {
                        index: 9_999,
                        total: 10_000,
                        picture: Some(Arc::new(std::fs::File::open(&first).unwrap())),
                    }),
                    cx,
                );
            });
            assert_controls_fit(&mut rig, true);
            super::super::super::preview_tests::close(&rig.shell, &mut rig.cx);
        }
    }
}

fn assert_controls_fit(rig: &mut Rig, last: bool) {
    let bar = rig.cx.debug_bounds("pv1-bar").expect("painted header");
    let controls = if last {
        [
            "pv1-strip-0",
            "pv1-disabled-pv1-mark:chevron-right",
            "pv1-close",
        ]
    } else {
        [
            "pv1-disabled-pv1-mark:chevron-left",
            "pv1-strip-1",
            "pv1-close",
        ]
    };
    for control in controls {
        let bounds = rig
            .cx
            .debug_bounds(control)
            .unwrap_or_else(|| panic!("{control}"));
        assert!(bounds.size.width >= px(24.) && bounds.size.height >= px(24.));
        assert!(
            bounds.left() >= bar.left() && bounds.right() <= bar.right(),
            "{control}: {bounds:?} exceeds {bar:?}"
        );
        assert!(bounds.top() >= bar.top() && bounds.bottom() <= bar.bottom());
    }
}

fn counter(rig: &Rig) -> Option<String> {
    rig.shell.read_with(&rig.cx, |shell, cx| {
        shell.quick_look.as_ref()?.view.read(cx).plugin_counter()
    })
}

fn update_look(
    rig: &mut Rig,
    f: impl FnOnce(
        &mut crate::g2::quick_look_overlay::QuickLook,
        &mut gpui::Context<crate::g2::quick_look_overlay::QuickLook>,
    ),
) {
    rig.cx.update(|_, cx| {
        let view = rig.shell.read(cx).quick_look.as_ref().unwrap().view.clone();
        view.update(cx, f);
    });
    draw(&mut rig.cx);
}

#[gpui::test]
fn quick_look_plugin_pages_reverses_to_the_displayed_page(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, "text");
    let first = rig.ask(0, "/files/a.torrent");
    rig.answer(&first, r#"{"op":"preview","text":"First","pages":3}"#);
    rig.key("right");
    let next = rig.ask(1, "/files/a.torrent");
    rig.key("left");
    rig.answer(&next, r#"{"op":"preview","text":"Second","pages":3}"#);
    rig.assert_text("First");
    assert!(preview_asks(&mut rig.lines).is_empty());
    rig.key("right");
    rig.ask(1, "/files/a.torrent");
}

#[gpui::test]
fn quick_look_plugin_pages_coalesces_during_png_decode(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, "png");
    let fixture = crate::dirwake::tests::scratch("plugin-pages-held-png");
    let png = fixture.path().join("held.png");
    png_fixture(&png);
    let first = rig.ask(0, "/files/a.torrent");
    rig.answer(&first, &png_reply(&png, 3));
    let first_pixels = pixels(&rig).unwrap();
    update_look(&mut rig, |look, _| look.hold_plugin_raster());
    rig.key("pagedown");
    let pending = rig.ask(1, "/files/a.torrent");
    rig.answer(&pending, &png_reply(&png, 3));
    assert!(pixels(&rig).is_some_and(|after| Arc::ptr_eq(&first_pixels, &after)));
    rig.key("pagedown");
    assert!(preview_asks(&mut rig.lines).is_empty());
    update_look(&mut rig, |look, _| {
        look.deliver_plugin_raster(Err(RasterRefusal::Unreadable))
    });
    let final_page = rig.ask(2, "/files/a.torrent");
    rig.answer(&final_page, &png_reply(&png, 3));
    update_look(&mut rig, |look, _| {
        look.deliver_plugin_raster(Ok(first_pixels))
    });
    assert!(rig.cx.debug_bounds("pv1-strip-0").is_some());
    assert!(rig.cx.debug_bounds("pv1-strip-1").is_none());
}

#[gpui::test]
fn quick_look_plugin_pages_first_png_refusal_walks_visible_actions(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, "png");
    let fixture = crate::dirwake::tests::scratch("plugin-pages-first-refusal");
    let png = fixture.path().join("first.png");
    png_fixture(&png);
    update_look(&mut rig, |look, _| look.hold_plugin_raster());
    let first = rig.ask(0, "/files/a.torrent");
    rig.answer(&first, &png_reply(&png, 3));
    update_look(&mut rig, |look, _| {
        look.deliver_plugin_raster(Err(RasterRefusal::Unreadable))
    });
    assert!(rig.cx.debug_bounds("pv1-counter").is_none());
    rig.key("tab");
    rig.assert_focus(Hit::OpenWith);
    rig.key("tab");
    rig.assert_focus(Hit::Close);
    rig.key("enter");
    assert!(body(&rig.shell, &mut rig.cx).is_none());
}

#[gpui::test]
fn quick_look_plugin_pages_png_keeps_fit_and_backdrop_shortcuts(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx, "png");
    let fixture = crate::dirwake::tests::scratch("plugin-pages-png-keys");
    let png = fixture.path().join("keys.png");
    png_fixture(&png);
    let first = rig.ask(0, "/files/a.torrent");
    rig.answer(&first, &png_reply(&png, 3));
    let fit = rig.cx.debug_bounds("pv1-picture").unwrap();
    rig.key("shift-=->+");
    assert_ne!(rig.cx.debug_bounds("pv1-picture"), Some(fit));
    rig.key("0");
    assert_eq!(rig.cx.debug_bounds("pv1-picture"), Some(fit));
    let backdrop = |rig: &Rig| {
        rig.shell.read_with(&rig.cx, |shell, cx| {
            shell
                .quick_look
                .as_ref()
                .unwrap()
                .view
                .read(cx)
                .backdrop_mode()
        })
    };
    let before = backdrop(&rig);
    rig.key("b");
    assert_ne!(backdrop(&rig), before);
}

#[path = "quick_look_plugin_page_chrome_tests.rs"]
mod header_and_notice;
