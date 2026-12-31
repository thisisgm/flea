//! Narrow, intermediate-width, master-switch, ACCESS-wrap, and driven RTL tests for AirDrop settings.
use super::super::mark::metrics as m;
use super::super::page::{Key, PluginsPage};
use super::super::page_tests::{builtins, english, go, listing, Recorder};
use super::super::seam::Tokens;
use super::super::view::PluginsPane;
use crate::{list::bench, window::window_controls::tests::drive::catalog};
use flea::ui_logic_plugin_settings::airdrop::{Page, FOLDER_ID};
use flea::ui_logic_plugin_settings::builtin::AIRDROP;
use flea::ui_logic_plugin_settings::pages::Row;
use flea::ui_logic_send_share::airdrop::{Adapter, Readiness};
use gpui::{px, size, Entity, TestAppContext, VisualTestContext};
use std::{borrow::Cow, rc::Rc};

pub(super) fn ready() -> Page {
    Page {
        receiving: false,
        audience: "everyone",
        folder: "/home/u/Downloads".into(),
        shown_as: "minipc".into(),
        adapter: Adapter {
            readiness: Readiness::Ready,
            card: "Intel AX210".into(),
        },
    }
}

pub(super) fn app_with_mono() -> TestAppContext {
    let app = bench::real_cx();
    app.update(|cx| {
        cx.text_system()
            .add_fonts(vec![Cow::Borrowed(
                include_bytes!("../../../tests/fonts/JetBrainsMono-Regular.ttf").as_slice(),
            )])
            .unwrap();
    });
    app
}

pub(super) struct AirDropCase<'a> {
    pub(super) theme: &'a str,
    pub(super) locale: &'a str,
    pub(super) base: u32,
    pub(super) width: f32,
    pub(super) enabled: bool,
    pub(super) rtl: bool,
}

pub(super) fn open_airdrop(
    app: &mut TestAppContext,
    cfg: AirDropCase<'_>,
    state: Page,
) -> (Entity<PluginsPane>, Rc<Recorder>, VisualTestContext) {
    let fixture = flea::jsondoc::parse(include_str!(
        "../../../../../tests/fixtures/theme-palettes.json"
    ))
    .unwrap();
    let palettes = fixture.get("palettes").unwrap();
    let theme =
        crate::palette::Theme::from_text(palettes.get(cfg.theme).unwrap().as_str().unwrap());
    app.update(|cx| cx.set_global(theme));
    let cat = match cfg.locale {
        "pseudo" => catalog("pseudo"),
        "en" => english(),
        code => crate::row::fit_tests::catalog(code),
    };
    let wire = Rc::new(Recorder::default());
    let mut plugins = builtins("{}");
    plugins
        .iter_mut()
        .find(|p| p.manifest.id == AIRDROP)
        .unwrap()
        .enabled = cfg.enabled;
    let mut p = PluginsPage::new(cat.clone());
    p.receive(&listing(1, plugins));
    go(&mut p, &wire, AIRDROP);
    p.key(Key::Enter, wire.as_ref());
    p.set_airdrop(state);
    let sent = wire.clone();
    let (pane, mut cx) = app.add_window_view(move |window, cx| {
        window.activate_window();
        window.set_layout_mirrored(cfg.rtl);
        let palette = crate::list::Palette::inherited(&window.text_style(), theme);
        let mut pane = PluginsPane::new(cat, sent, Tokens::interim(&palette), 0., cx);
        pane.page = p;
        pane.input_typeface = bench::bench_typeface().at_base(cfg.base);
        pane.pane_width = Some(cfg.width);
        pane.focus_handle().clone().focus(window, cx);
        pane
    });
    cx.simulate_resize(size(px(cfg.width), px(720.)));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx));
    cx.run_until_parked();
    (pane, wire, cx)
}

#[test]
fn airdrop_intermediate_widths_fit_fact_and_action_without_elision() {
    let mut app = app_with_mono();

    // 576x720 text 20 -> pane 318px: "Shown as" + 12-char "cbfe480fef01" must stack without elision.
    let (pane, _, mut cx) = open_airdrop(
        &mut app,
        AirDropCase {
            theme: "tokyo-night",
            locale: "en",
            base: 20,
            width: 318.,
            enabled: true,
            rtl: false,
        },
        Page {
            shown_as: "cbfe480fef01".into(),
            ..ready()
        },
    );
    cx.update(|window, cx| {
        let pane = pane.read(cx);
        let fact_idx = pane
            .page()
            .rows()
            .iter()
            .position(|r| matches!(r, Row::Fact { value, .. } if value == "cbfe480fef01"))
            .expect("Shown as fact row");
        let val_box = pane
            .probe
            .bounds(&format!("value:{fact_idx}"))
            .expect("stacked Shown as value bounds");
        let run = gpui::TextRun {
            len: "cbfe480fef01".len(),
            font: pane.input_typeface.font.clone(),
            color: Default::default(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let shaped = window
            .text_system()
            .layout_line("cbfe480fef01", pane.input_typeface.caption, &[run], None)
            .width;
        assert!(
            val_box.size.width >= shaped,
            "576px Shown as value clipped: {:?} < {:?}",
            val_box.size.width,
            shaped
        );
    });
    cx.update(|window, _| window.remove_window());

    // 688x720 text 20 -> pane 430px: "Save received files to" + "/mnt/nas/in" ("in") must stack so label fits.
    let (pane, _, mut cx) = open_airdrop(
        &mut app,
        AirDropCase {
            theme: "tokyo-night",
            locale: "en",
            base: 20,
            width: 430.,
            enabled: true,
            rtl: false,
        },
        Page {
            folder: "/mnt/nas/in".into(),
            ..ready()
        },
    );
    cx.update(|window, cx| {
        let pane = pane.read(cx);
        let row_h = crate::g2::settings_pages::geometry::Scale::at(&pane.input_typeface)
            .row
            .max(crate::controls::HIT_MIN);
        let folder_idx = pane
            .page()
            .rows()
            .iter()
            .position(|r| r.id() == FOLDER_ID)
            .expect("AirDrop folder row");
        let folder_row = pane.probe.bounds(&format!("row:{FOLDER_ID}")).unwrap();
        let val_box = pane
            .probe
            .bounds(&format!("value:{folder_idx}"))
            .expect("folder value bounds");
        assert!(
            folder_row.size.height > px(row_h),
            "688px text-20 AirDrop folder should stack when 60% label cap would elide ({folder_row:?})"
        );
        let run = gpui::TextRun {
            len: "Save received files to".len(),
            font: pane.input_typeface.font.clone(),
            color: Default::default(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let label_w = window
            .text_system()
            .layout_line(
                "Save received files to",
                pane.input_typeface.body,
                &[run],
                None,
            )
            .width;
        assert!(
            val_box.size.width >= label_w,
            "688px stacked folder column too narrow for full label: {:?} < {:?}",
            val_box.size.width,
            label_w
        );
    });
    cx.update(|window, _| window.remove_window());

    // Wide 1280x800 text 14 (pane 588px) keeps single-line folder control.
    let (pane, _, mut cx) = open_airdrop(
        &mut app,
        AirDropCase {
            theme: "tokyo-night",
            locale: "en",
            base: 14,
            width: 588.,
            enabled: true,
            rtl: false,
        },
        ready(),
    );
    cx.update(|_, cx| {
        let pane = pane.read(cx);
        let row_h = crate::g2::settings_pages::geometry::Scale::at(&pane.input_typeface)
            .row
            .max(crate::controls::HIT_MIN);
        let folder_row = pane.probe.bounds(&format!("row:{FOLDER_ID}")).unwrap();
        assert!(
            (folder_row.size.height - px(row_h)).abs() <= px(0.5),
            "wide 1280 text-14 folder must remain single-line: {folder_row:?}"
        );
    });
    cx.update(|window, _| window.remove_window());
}

#[test]
fn narrow_560_text20_airdrop_switch_headings_and_access_facts_never_clip() {
    let mut app = app_with_mono();
    for theme_name in ["tokyo-night", "catppuccin-latte"] {
        for enabled in [false, true] {
            let (pane, _, mut cx) = open_airdrop(
                &mut app,
                AirDropCase {
                    theme: theme_name,
                    locale: "pseudo",
                    base: 20,
                    width: 302.,
                    enabled,
                    rtl: false,
                },
                ready(),
            );
            cx.update(|_, cx| {
                let pane = pane.read(cx);
                let scale = crate::g2::settings_pages::geometry::Scale::at(&pane.input_typeface);
                let pad_x = px(scale.of(m::PAD_X));
                let frame = pane.probe.bounds("pane").expect("pane bounds");
                let head_idx = pane
                    .page()
                    .rows()
                    .iter()
                    .position(|r| matches!(r, Row::Group { switch: Some(_), .. }))
                    .expect("AirDrop switch heading");
                let head_id = pane.page().rows()[head_idx].id();
                let title = pane
                    .probe
                    .bounds(&format!("heading:{head_id}"))
                    .expect("heading bounds");
                let track = pane
                    .probe
                    .bounds(&format!("switch:{head_idx}"))
                    .expect("switch track bounds");
                let thumb = pane
                    .probe
                    .bounds(&format!("switch-thumb:{head_idx}"))
                    .expect("switch thumb bounds");
                let expected_w =
                    px((crate::controls::even_px(scale.of(m::BOX)) * 1.6).round());
                assert!(
                    title.size.width > px(40.) && title.right() <= frame.right() - pad_x + px(0.5),
                    "{theme_name} enabled={enabled}: AirDrop title clipped ({title:?} in {frame:?})"
                );
                assert!(
                    (track.size.width - expected_w).abs() <= px(0.5),
                    "{theme_name} enabled={enabled}: switch width clipped ({:?} vs {expected_w:?})",
                    track.size.width
                );
                assert!(
                    track.left() >= frame.left() + pad_x - px(0.5)
                        && track.right() <= frame.right() - pad_x + px(0.5),
                    "{theme_name} enabled={enabled}: switch escapes content bounds ({track:?} in {frame:?})"
                );
                assert!(
                    thumb.left() >= track.left() && thumb.right() <= track.right(),
                    "{theme_name} enabled={enabled}: thumb escapes track ({thumb:?} in {track:?})"
                );
                let on_right = thumb.center().x > track.center().x;
                assert_eq!(
                    on_right, enabled,
                    "{theme_name} enabled={enabled}: thumb side mismatch"
                );
                // Wrapped group heading ("THIS COMPUTER") stays inside content bounds.
                let comp_id = pane
                    .page()
                    .rows()
                    .iter()
                    .find_map(|r| match r {
                        Row::Group {
                            id, switch: None, ..
                        } if id != "plugins.access" => Some(id.as_str()),
                        _ => None,
                    })
                    .expect("This Computer group");
                let comp_head = pane
                    .probe
                    .bounds(&format!("heading:{comp_id}"))
                    .expect("This Computer heading bounds");
                assert!(
                    comp_head.right() <= frame.right() - pad_x + px(0.5)
                        && comp_head.size.height > px(scale.line(18.)),
                    "{theme_name}: pseudo This Computer heading should wrap inside pane ({comp_head:?})"
                );
            });
            cx.update(|window, _| window.remove_window());
        }

        // Empty-value ACCESS facts wrap cleanly in both en and pseudo at 560x720 text 20.
        for locale in ["en", "pseudo"] {
            let (pane, _, mut cx) = open_airdrop(
                &mut app,
                AirDropCase {
                    theme: theme_name,
                    locale,
                    base: 20,
                    width: 302.,
                    enabled: true,
                    rtl: false,
                },
                ready(),
            );
            cx.update(|_, cx| {
                let pane = pane.read(cx);
                let scale = crate::g2::settings_pages::geometry::Scale::at(&pane.input_typeface);
                let pad_x = px(scale.of(m::PAD_X));
                let frame = pane.probe.bounds("pane").expect("pane bounds");
                let access_indices: Vec<usize> = pane
                    .page()
                    .rows()
                    .iter()
                    .enumerate()
                    .filter_map(|(i, r)| match r {
                        Row::Fact { text, value }
                            if value.is_empty() && !text.is_empty() =>
                        {
                            Some(i)
                        }
                        _ => None,
                    })
                    .collect();
                assert!(
                    access_indices.len() >= 3,
                    "{theme_name} {locale}: expected ACCESS facts"
                );
                for idx in access_indices {
                    let col = pane
                        .probe
                        .bounds(&format!("fact-test:{idx}:2"))
                        .expect("wrapped ACCESS text bounds");
                    assert!(
                        col.size.height >= px(scale.line(m::WRAP_LINE) * 1.8),
                        "{theme_name} {locale}: ACCESS fact {idx} did not wrap ({col:?})"
                    );
                    assert!(
                        col.right() <= frame.right() - pad_x + px(0.5),
                        "{theme_name} {locale}: ACCESS fact {idx} overflows pane ({col:?} vs {frame:?})"
                    );
                }
            });
            cx.update(|window, _| window.remove_window());
        }
    }
}
