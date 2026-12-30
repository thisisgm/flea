use super::*;
use crate::{g2::doc_preview::markdown::style::hex, palette::Theme, presentation::Fonts};
use flea::{
    desktop_theme::{self, Desktop, PortalAppearance},
    jsondoc::{self, Json},
    ui_logic_doc_preview::contrast,
};

fn desktop(light: bool) -> Theme {
    let palette = desktop_theme::resolve(
        None,
        false,
        &Desktop::default(),
        Some(PortalAppearance {
            scheme: if light { 2 } else { 1 },
            ..Default::default()
        }),
    );
    Theme::from_desktop_palette(&palette, false).0
}

fn stock(slug: &str) -> Theme {
    let fixture = jsondoc::parse(include_str!(
        "../../../../../tests/fixtures/theme-palettes.json"
    ))
    .unwrap();
    Theme::from_text(
        fixture
            .get("palettes")
            .unwrap()
            .get(slug)
            .unwrap()
            .as_str()
            .unwrap(),
    )
}

struct MountedFont {
    shell: Entity<Shell>,
    cx: VisualTestContext,
    font: Entity<FontView>,
    request: Json,
    quick_requests: Option<crate::window::dispatch::preview_tests::Lines>,
}

fn open_font(
    cx: &mut TestAppContext,
    is_column: bool,
    theme: Theme,
    base: u32,
    body: u32,
) -> MountedFont {
    let (shell, mut cx, mut quick_requests) = if is_column {
        let (shell, cx) = open(cx, "/files");
        (shell, cx, None)
    } else {
        let (shell, cx, requests) = opened(cx);
        (shell, cx, Some(requests))
    };
    cx.scheduler().allow_parking();
    cx.update(|_, cx| {
        cx.set_global(theme);
        cx.set_global(Fonts::from_sources(
            &format!("[font]\nbase-size={base}"),
            "",
            "monospace".into(),
        ));
        shell.update(cx, |shell, cx| {
            shell.launch.settings.data = jsondoc::parse(&format!(
                r#"{{"display":{{"textSize":{{"mode":{body}}}}}}}"#
            ))
            .unwrap();
            shell.sync_font_settings(cx);
        });
    });
    land(&shell, &mut cx, "/files", vec![font_row("Inter.ttf")], 1);
    let (font, requested) = if let Some(requests) = &mut quick_requests {
        cx.simulate_keystrokes("space");
        draw(&mut cx);
        let requested = drain_look(requests)
            .into_iter()
            .find(|doc| doc.get("c").and_then(Json::as_str) == Some("fontlook"))
            .unwrap();
        (quick_font(&shell, &cx), requested)
    } else {
        let lines = local(&shell, &mut cx, "/files");
        let requested = jsondoc::parse(ask(&lines, "fontlook")).unwrap();
        meta(&shell, &mut cx, &lines, "");
        (column(&shell, &cx), requested)
    };
    MountedFont {
        shell,
        cx,
        font,
        request: requested,
        quick_requests,
    }
}

#[gpui::test]
fn font_r2_wire_uses_one_scaled_size_on_both_desktops_and_surfaces(cx: &mut TestAppContext) {
    for is_column in [false, true] {
        for (theme, base) in [(stock("tokyo-night"), 14), (desktop(false), 12)] {
            let mut sizes = Vec::new();
            for body in [12, 14, 20] {
                let MountedFont {
                    shell,
                    mut cx,
                    request,
                    quick_requests: _requests,
                    ..
                } = open_font(cx, is_column, theme, base, body);
                assert!(
                    request.get("codeSize").is_none(),
                    "code must use the medium specimen size"
                );
                let medium = request.get("sizes").unwrap().as_array().unwrap()[1]
                    .as_f64()
                    .unwrap();
                let scale = cx.update(|window, _| window.scale_factor());
                assert_eq!(
                    medium,
                    f64::from(scale) * (15. * f64::from(body) / 14.).round()
                );
                sizes.push(medium);
                close(&shell, &mut cx);
            }
            assert!(sizes.windows(2).all(|pair| pair[0] < pair[1]));
        }
    }
}

#[gpui::test]
fn font_r2_metadata_and_syntax_clear_the_floors_on_both_grounds(cx: &mut TestAppContext) {
    let mut failures = Vec::new();
    for theme in [
        desktop(true),
        desktop(false),
        stock("tokyo-night"),
        stock("catppuccin-latte"),
    ] {
        for is_column in [false, true] {
            let MountedFont {
                shell,
                mut cx,
                font,
                request,
                quick_requests: _requests,
            } = open_font(cx, is_column, theme, 14, 14);
            let bg = request.get("bg").unwrap().as_str().unwrap();
            assert_eq!(
                bg,
                hex(if is_column {
                    theme.background
                } else {
                    theme.surface
                })
            );
            for ink in request
                .get("inks")
                .unwrap()
                .as_array()
                .unwrap()
                .iter()
                .chain(request.get("fg"))
            {
                let ink = ink.as_str().unwrap();
                let ratio = contrast::ratio(ink, bg);
                if ratio < 4.55 {
                    failures.push(format!("syntax {ink} on {bg}: {ratio}"));
                }
            }
            let muted = cx.read(|cx| hex(font.read(cx).theme.muted));
            let ratio = contrast::ratio(&muted, bg);
            if ratio < 5.55 {
                failures.push(format!("metadata {muted} on {bg}: {ratio}"));
            }
            close(&shell, &mut cx);
        }
    }
    assert!(failures.is_empty(), "{failures:?}");
}

fn check_switch(cx: &mut TestAppContext, is_column: bool) {
    let dark = desktop(false);
    let light = desktop(true);
    let MountedFont {
        shell,
        mut cx,
        font,
        mut quick_requests,
        ..
    } = open_font(cx, is_column, dark, 12, 14);
    let fixture = InkedSheet::new();
    let send_sheet = |cx: &mut VisualTestContext, theme: Theme| {
        let id = cx.read(|cx| font.read(cx).page.pending);
        assert_ne!(id, 0);
        let ink = gpui::Rgba::from(theme.foreground);
        let bgra = [ink.b, ink.g, ink.r].map(|v| (v * 255.).round() as u8);
        let rgba = [bgra[2], bgra[1], bgra[0]];
        image::RgbaImage::from_fn(128, 48, |x, y| {
            let ink = if y < 24 { rgba } else { [90, 128, 174] };
            let alpha = if x == 0 {
                0
            } else if x == 1 {
                133
            } else {
                255
            };
            image::Rgba([ink[0], ink[1], ink[2], alpha])
        })
        .save(fixture.path())
        .unwrap();
        assert!(route(&shell, cx, &fixture.sheet_reply(id)));
        draw(cx);
        assert_eq!(cx.read(|cx| font.read(cx).page.pending), 0);
        bgra
    };
    let painted = |cx: &VisualTestContext| {
        cx.read(|cx| {
            let font = font.read(cx);
            assert!(font.drawn());
            let image = font.painted_last.borrow();
            let image = image
                .as_ref()
                .expect("the mounted preview painted the code row");
            let bytes = image.as_bytes(0).unwrap();
            (image.id, bytes.to_vec())
        })
    };
    send_sheet(&mut cx, dark);
    for theme in [light, dark] {
        let (before, old) = painted(&cx);
        cx.update(|window, cx| {
            cx.set_global(theme);
            shell.update(cx, |shell, cx| shell.restyle_frames(window, cx));
        });
        draw(&mut cx);
        cx.run_until_parked_with_frame();
        let id = cx.read(|cx| font.read(cx).page.pending);
        assert_ne!(
            id, 0,
            "withhold the replacement until after the first paint"
        );
        let asks: Vec<_> = quick_requests.as_mut().map_or_else(
            || {
                drain()
                    .into_iter()
                    .filter_map(|line| jsondoc::parse(&line).ok())
                    .collect()
            },
            drain_look,
        );
        let mut asks = asks
            .iter()
            .filter(|doc| doc.get("c").and_then(Json::as_str) == Some("fontlook"));
        assert_eq!(
            asks.next().unwrap().get("id").and_then(Json::as_f64),
            Some(id as f64)
        );
        assert!(asks.next().is_none());
        let (pending, retinted) = painted(&cx);
        let ground = cx.read(|cx| font.read(cx).theme.surface.clone());
        assert_eq!(retinted.len(), old.len(), "the sheet keeps its dimensions");
        assert_eq!(retinted[3], 0, "no opaque background");
        for (old, &[b, g, r, alpha]) in old
            .as_chunks::<4>()
            .0
            .iter()
            .zip(retinted.as_chunks::<4>().0)
        {
            assert_eq!(old[3], alpha, "coverage survives the restyle");
            if alpha == 255 {
                let ink = format!("#{r:02x}{g:02x}{b:02x}");
                assert!(contrast::ratio(&ink, &ground) >= 4.55, "{ink} on {ground}");
            }
        }
        assert_ne!(pending, before);
        let expected = send_sheet(&mut cx, theme);
        let (settled, bytes) = painted(&cx);
        assert_ne!(settled, pending);
        assert_eq!(bytes[8..11], expected);
        let accent = (24 * 128 + 2) * 4;
        assert_eq!(bytes[accent..accent + 3], [174, 128, 90]);
    }
    close(&shell, &mut cx);
}

#[gpui::test]
fn font_r2_quick_look_retints_on_both_live_polarity_switches(cx: &mut TestAppContext) {
    check_switch(cx, false);
}

#[gpui::test]
fn font_r2_columns_retints_on_both_live_polarity_switches(cx: &mut TestAppContext) {
    check_switch(cx, true);
}

#[path = "font_raster_swap_tests.rs"]
mod raster_swap;
