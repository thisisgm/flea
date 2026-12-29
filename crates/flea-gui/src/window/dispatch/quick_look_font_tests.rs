//! Font specimens use the live text-size ratio and share Quick Look's card ground.
use super::preview_tests::{body, close, draw, file, opened, sent};
use super::test_shell::{land, set_cursor};
use crate::{
    g2::{
        doc_preview::markdown::style::hex,
        quick_look_overlay::{doc::View, Body, Look},
    },
    palette::Theme,
    presentation::Fonts,
};
use flea::jsondoc::{self, Json};
use gpui::{TestAppContext, VisualTestContext};
use std::{cell::Cell, rc::Rc};

#[gpui::test]
fn quick_look_font_samples_follow_the_live_oem_base_and_pinned_text_size(cx: &mut TestAppContext) {
    let (shell, cx, mut requests) = opened(cx);
    land(
        &shell,
        cx,
        "/files",
        vec![file("Inter.ttf", "font-x-generic")],
        1,
    );
    set_cursor(&shell, cx, 0);
    for (base, pinned, logical) in [
        (12, None, [22, 15, 12]),
        (14, None, [22, 15, 12]),
        (16, None, [22, 15, 12]),
        (12, Some(14), [26, 18, 14]),
        (14, Some(12), [19, 13, 10]),
        (16, Some(14), [19, 13, 11]),
        (0, Some(14), [22, 15, 12]),
    ] {
        cx.update(|window, cx| {
            let mut fonts = Fonts::from_sources(
                &format!("[font]\nbase-size={base}\nbody=18"),
                "",
                "monospace".into(),
            );
            fonts.base = base;
            fonts.omarchy = base != 0;
            cx.set_global(fonts);
            shell.update(cx, |shell, cx| {
                shell.launch.settings.data = pinned.map_or(Json::Null, |size| {
                    jsondoc::parse(&format!(
                        r#"{{"display":{{"textSize":{{"mode":{size}}}}}}}"#
                    ))
                    .unwrap()
                });
                shell.sync_font_settings(cx);
                assert!(shell.open_quick_look(0, window, cx));
            });
        });
        draw(cx);
        let asks = sent(&mut requests, "fontlook");
        assert_eq!(asks.len(), 1);
        let scale = cx.update(|window, _| f64::from(window.scale_factor()));
        let points = match base {
            12 => Some(9.),
            14 => Some(11.),
            16 => Some(12.),
            _ => None,
        };
        assert_eq!(
            asks[0].get("codeSize").and_then(Json::as_f64),
            points.map(|pt| (pt * 96. / 72. * scale).round()),
            "terminal size follows Omarchy regardless of Flea's pinned size"
        );
        let expected: Vec<Json> = logical
            .map(|px| Json::Num(format!("{:.0}", (f64::from(px) * scale).round())))
            .into();
        assert_eq!(
            asks[0].get("sizes").and_then(Json::as_array),
            Some(expected.as_slice()),
            "base {base}, pinned {pinned:?}: sample sizes round before device scaling"
        );
        cx.simulate_keystrokes("escape");
        draw(cx);
    }
    close(&shell, cx);
}

#[gpui::test]
fn quick_look_font_resizes_and_resets_without_remounting(cx: &mut TestAppContext) {
    let (shell, cx, mut requests) = opened(cx);
    let set_text_size = |cx: &mut VisualTestContext, size| {
        let patch = jsondoc::parse(&format!(
            r#"{{"display":{{"textSize":{{"mode":{size}}}}}}}"#
        ))
        .unwrap();
        cx.update(|window, cx| {
            shell.update(cx, |shell, cx| {
                let data = flea::uistate::patched(&shell.launch.settings.data, &patch).unwrap();
                shell.apply_settings(data, window, cx);
            });
        });
    };
    cx.update(|_, cx| {
        cx.set_global(Fonts::from_sources(
            "[font]\nbase-size=12",
            "",
            "monospace".into(),
        ));
        shell.update(cx, |shell, cx| shell.sync_font_settings(cx));
    });
    land(
        &shell,
        cx,
        "/files",
        vec![file("Inter.ttf", "font-x-generic")],
        1,
    );
    set_cursor(&shell, cx, 0);
    cx.update(|window, cx| {
        shell.update(
            cx,
            |shell, cx| assert!(shell.open_quick_look(0, window, cx)),
        );
    });
    draw(cx);
    let initial_asks = sent(&mut requests, "fontlook");
    assert_eq!(initial_asks.len(), 1);
    let mounted = |cx: &mut _| match body(&shell, cx) {
        Some(Body::Doc(doc)) => match doc.view {
            View::Font(font) => font,
            _ => panic!("font view mounted"),
        },
        _ => panic!("font document mounted"),
    };
    let font = mounted(cx);
    let (original_caption, muted) = cx.read(|cx| {
        let font = font.read(cx);
        (font.metrics.caption, font.theme.muted)
    });
    let notifications = Rc::new(Cell::new(0));
    let _watch = cx.update(|_, cx| {
        let notifications = notifications.clone();
        cx.observe(&font, move |_, _| {
            notifications.set(notifications.get() + 1)
        })
    });
    for (size, logical) in [
        (16, Some([29, 20, 16])),
        (16, None),
        (12, Some([22, 15, 12])),
    ] {
        let before = notifications.get();
        set_text_size(cx, size);
        draw(cx);
        assert_eq!(mounted(cx).entity_id(), font.entity_id());
        cx.read(|cx| {
            let font = font.read(cx);
            assert_eq!(font.theme.size_ratio, f64::from(size) / 12.);
            assert_eq!(font.theme.muted, muted);
            if size == 16 {
                assert!(font.metrics.caption > original_caption);
            } else {
                assert_eq!(font.metrics.caption, original_caption);
            }
        });
        let asks = sent(&mut requests, "fontlook");
        if let Some(logical) = logical {
            assert_eq!(asks.len(), 1);
            let scale = cx.update(|window, _| f64::from(window.scale_factor()));
            let expected = logical.map(|px| Json::Num(format!("{:.0}", f64::from(px) * scale)));
            assert_eq!(
                asks[0].get("sizes").and_then(Json::as_array),
                Some(expected.as_slice())
            );
            for key in ["fg", "bg"] {
                assert_eq!(asks[0].get(key), initial_asks[0].get(key));
            }
        } else {
            assert!(asks.is_empty());
            assert_eq!(notifications.get(), before);
        }
    }
    close(&shell, cx);
}

#[gpui::test]
fn quick_look_font_samples_have_no_background_plate_on_the_card(cx: &mut TestAppContext) {
    let (shell, cx, mut requests) = opened(cx);
    let theme = Theme::default();
    assert_ne!(
        theme.surface, theme.background,
        "distinct grounds expose a plate"
    );
    cx.update(|_, cx| cx.set_global(theme));
    land(
        &shell,
        cx,
        "/files",
        vec![
            file("Inter.ttf", "font-x-generic"),
            file("Inter.otf", "font-x-generic"),
        ],
        1,
    );
    for index in 0..2 {
        set_cursor(&shell, cx, index);
        cx.simulate_keystrokes("space");
        draw(cx);
        let asks = sent(&mut requests, "fontlook");
        assert_eq!(asks.len(), 1);
        let ground = cx.update(|window, _| Look::of_text(&window.text_style(), theme).surface);
        let ground = hex(ground);
        assert_eq!(
            asks[0].get("bg").and_then(Json::as_str),
            Some(ground.as_str()),
            "rasterized samples must carry the same ground as their card"
        );
        let Some(Body::Doc(doc)) = body(&shell, cx) else {
            panic!("font document mounted")
        };
        let View::Font(font) = doc.view else {
            panic!("font view mounted")
        };
        assert_eq!(cx.read(|cx| font.read(cx).theme.surface.clone()), ground);
        cx.simulate_keystrokes("escape");
        draw(cx);
    }
    close(&shell, cx);
}
