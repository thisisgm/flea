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

fn en_case(base: u32, width: f32) -> AirDropCase<'static> {
    AirDropCase {
        theme: "tokyo-night",
        locale: "en",
        base,
        width,
        enabled: true,
        rtl: false,
    }
}

fn shaped_w(
    window: &gpui::Window,
    pane: &PluginsPane,
    text: &str,
    size: gpui::Pixels,
) -> gpui::Pixels {
    let run = gpui::TextRun {
        len: text.len(),
        font: pane.input_typeface.font.clone(),
        ..Default::default()
    };
    window
        .text_system()
        .layout_line(text, size, &[run], None)
        .width
}

fn assert_folder_fit(
    app: &mut TestAppContext,
    tag: &str,
    base: u32,
    pane_w: f32,
    folder: &str,
    leaf: &str,
    stacked: bool,
) {
    let (pane, _, mut cx) = open_airdrop(
        app,
        en_case(base, pane_w),
        Page {
            folder: folder.into(),
            ..ready()
        },
    );
    cx.update(|window, cx| {
        let pane = pane.read(cx);
        let row_h = crate::g2::settings_pages::geometry::Scale::at(&pane.input_typeface)
            .row
            .max(crate::controls::HIT_MIN);
        let idx = pane
            .page()
            .rows()
            .iter()
            .position(|r| r.id() == FOLDER_ID)
            .expect("folder row");
        let row_box = pane.probe.bounds(&format!("row:{FOLDER_ID}")).unwrap();
        let label_box = pane
            .probe
            .bounds(&format!("action-label:{idx}"))
            .expect("label bounds");
        let val_box = pane
            .probe
            .bounds(&format!("value:{idx}"))
            .expect("value bounds");
        if stacked {
            assert!(
                row_box.size.height > px(row_h),
                "{tag} folder ({leaf}) must stack instead of eliding ({row_box:?})"
            );
        } else {
            assert!(
                (row_box.size.height - px(row_h)).abs() <= px(0.5),
                "wide {tag} folder must stay single-line: {row_box:?}"
            );
        }
        let label_w = shaped_w(
            window,
            pane,
            "Save received files to",
            pane.input_typeface.body,
        );
        let leaf_size = if stacked {
            pane.input_typeface.caption
        } else {
            pane.input_typeface.body
        };
        let leaf_w = shaped_w(window, pane, leaf, leaf_size);
        assert!(
            label_box.size.width >= label_w,
            "{tag} label clipped: {:?} < {label_w:?}",
            label_box.size.width
        );
        assert!(
            val_box.size.width >= leaf_w,
            "{tag} leaf {leaf:?} clipped: {:?} < {leaf_w:?}",
            val_box.size.width
        );
    });
    cx.update(|window, _| window.remove_window());
}

#[test]
fn airdrop_intermediate_widths_fit_fact_and_action_without_elision() {
    let mut app = app_with_mono();

    // 576x720 text 20 -> pane 318px: "Shown as" + 12-char "cbfe480fef01" must stack without elision.
    let (pane, _, mut cx) = open_airdrop(
        &mut app,
        en_case(20, 318.),
        Page {
            shown_as: "cbfe480fef01".into(),
            ..ready()
        },
    );
    cx.update(|window, cx| {
        let pane = pane.read(cx);
        let idx = pane
            .page()
            .rows()
            .iter()
            .position(|r| matches!(r, Row::Fact { value, .. } if value == "cbfe480fef01"))
            .expect("Shown as fact row");
        let val_box = pane.probe.bounds(&format!("value:{idx}")).unwrap();
        let shaped = shaped_w(window, pane, "cbfe480fef01", pane.input_typeface.caption);
        assert!(val_box.size.width >= shaped, "576px Shown as clipped");
    });
    cx.update(|window, _| window.remove_window());

    // 688 ("in") plus 756/768/782 (34-char leaf) at text 20 stack without eliding label or leaf.
    let leaf = "abcdefghijklmnopqrstuvwxyz12345678";
    let folder = format!("/mnt/nas/{leaf}");
    for (tag, pane_w, path, shown) in [
        ("688/20", 430., "/mnt/nas/in", "in"),
        ("756/20", 498., folder.as_str(), leaf),
        ("768/20", 510., folder.as_str(), leaf),
        ("782/20", 524., folder.as_str(), leaf),
    ] {
        assert_folder_fit(&mut app, tag, 20, pane_w, path, shown, true);
    }

    // Wide controls (920x720 text 20 short folder AND 1280x800 text 14) stay single-line without elision.
    for (tag, base, pane_w, path, shown) in [
        ("920/20", 20, 662., "/mnt/nas/in", "in"),
        ("1280/14", 14, 588., "/home/u/Downloads", "Downloads"),
    ] {
        assert_folder_fit(&mut app, tag, base, pane_w, path, shown, false);
    }
}

fn narrow_case<'a>(theme: &'a str, locale: &'a str, enabled: bool) -> AirDropCase<'a> {
    AirDropCase {
        theme,
        locale,
        base: 20,
        width: 302.,
        enabled,
        rtl: false,
    }
}

fn has_switch(r: &Row) -> bool {
    matches!(
        r,
        Row::Group {
            switch: Some(_),
            ..
        }
    )
}

#[test]
fn switch_heading_boundary_reserves_width_for_both_on_and_off_labels() {
    let mut app = app_with_mono();
    let (pane, _, mut cx) = open_airdrop(&mut app, en_case(20, 302.), ready());
    let head_idx = pane.read_with(&cx, |p, _| {
        p.page().rows().iter().position(has_switch).unwrap()
    });
    let mut stacked = [false; 2];
    for (slot, on) in [false, true].into_iter().enumerate() {
        pane.update(&mut cx, |pane, cx| {
            if let Row::Group { label, switch, .. } = &mut pane.page.rows[head_idx] {
                *label = "ABCDEFGHIJKLM".into();
                *switch = Some(on);
            }
            cx.notify();
        });
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx));
        stacked[slot] = pane.read_with(&cx, |p, _| p.stacked_headings.contains(&head_idx));
    }
    assert!(stacked[0], "off boundary at 302px / text 20 must stack");
    assert_eq!(
        stacked[0], stacked[1],
        "toggling switch on/off must not flip stacked_headings ({stacked:?})"
    );
    cx.update(|window, _| window.remove_window());
}

#[test]
fn narrow_560_text20_airdrop_switch_headings_and_access_facts_never_clip() {
    let mut app = app_with_mono();
    for theme in ["tokyo-night", "catppuccin-latte"] {
        for enabled in [false, true] {
            let (pane, _, mut cx) =
                open_airdrop(&mut app, narrow_case(theme, "pseudo", enabled), ready());
            cx.update(|_, cx| {
                let pane = pane.read(cx);
                let scale = crate::g2::settings_pages::geometry::Scale::at(&pane.input_typeface);
                let pad_x = px(scale.of(m::PAD_X));
                let frame = pane.probe.bounds("pane").expect("pane bounds");
                let rows = pane.page().rows();
                let head_idx = rows
                    .iter()
                    .position(has_switch)
                    .expect("AirDrop switch heading");
                let head_id = rows[head_idx].id();
                let title = pane.probe.bounds(&format!("heading:{head_id}")).unwrap();
                let track = pane.probe.bounds(&format!("switch:{head_idx}")).unwrap();
                let thumb = pane
                    .probe
                    .bounds(&format!("switch-thumb:{head_idx}"))
                    .unwrap();
                let expected_w = px((crate::controls::even_px(scale.of(m::BOX)) * 1.6).round());
                assert!(
                    title.size.width > px(40.) && title.right() <= frame.right() - pad_x + px(0.5),
                    "{theme} enabled={enabled}: AirDrop title clipped ({title:?} in {frame:?})"
                );
                assert!(
                    (track.size.width - expected_w).abs() <= px(0.5),
                    "{theme} enabled={enabled}: switch width ({:?} vs {expected_w:?})",
                    track.size.width
                );
                assert!(
                    track.left() >= frame.left() + pad_x - px(0.5)
                        && track.right() <= frame.right() - pad_x + px(0.5),
                    "{theme} enabled={enabled}: switch escapes bounds ({track:?} in {frame:?})"
                );
                assert!(
                    thumb.left() >= track.left() && thumb.right() <= track.right(),
                    "{theme} enabled={enabled}: thumb escapes track ({thumb:?} in {track:?})"
                );
                assert_eq!(thumb.center().x > track.center().x, enabled);
                let comp_id = rows
                    .iter()
                    .find_map(|r| match r {
                        Row::Group {
                            id, switch: None, ..
                        } if id != "plugins.access" => Some(id.as_str()),
                        _ => None,
                    })
                    .expect("This Computer group");
                let comp = pane.probe.bounds(&format!("heading:{comp_id}")).unwrap();
                assert!(
                    comp.right() <= frame.right() - pad_x + px(0.5)
                        && comp.size.height > px(scale.line(18.)),
                    "{theme}: pseudo This Computer heading should wrap ({comp:?})"
                );
            });
            cx.update(|window, _| window.remove_window());
        }

        for locale in ["en", "pseudo"] {
            let (pane, _, mut cx) =
                open_airdrop(&mut app, narrow_case(theme, locale, true), ready());
            cx.update(|_, cx| {
                let pane = pane.read(cx);
                let scale = crate::g2::settings_pages::geometry::Scale::at(&pane.input_typeface);
                let pad_x = px(scale.of(m::PAD_X));
                let frame = pane.probe.bounds("pane").expect("pane bounds");
                let access: Vec<usize> = pane
                    .page()
                    .rows()
                    .iter()
                    .enumerate()
                    .filter_map(|(i, r)| match r {
                        Row::Fact { text, value } if value.is_empty() && !text.is_empty() => {
                            Some(i)
                        }
                        _ => None,
                    })
                    .collect();
                assert!(access.len() >= 3, "{theme} {locale}: expected ACCESS facts");
                for idx in access {
                    let col = pane.probe.bounds(&format!("fact-test:{idx}:2")).unwrap();
                    assert!(
                        col.size.height >= px(scale.line(m::WRAP_LINE) * 1.8)
                            && col.right() <= frame.right() - pad_x + px(0.5),
                        "{theme} {locale}: ACCESS fact {idx} wrap/fit ({col:?} vs {frame:?})"
                    );
                }
            });
            cx.update(|window, _| window.remove_window());
        }
    }
}
