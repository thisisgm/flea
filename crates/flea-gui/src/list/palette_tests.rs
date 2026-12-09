use super::bench::{held, open, real_cx};
use std::rc::Rc;

struct InheritedProbe {
    list: Rc<std::cell::RefCell<super::ListState>>,
}

impl gpui::Render for InheritedProbe {
    fn render(
        &mut self,
        _: &mut gpui::Window,
        _: &mut gpui::Context<Self>,
    ) -> impl gpui::IntoElement {
        use gpui::{ParentElement, Styled};
        let theme = crate::palette::Theme::default();
        gpui::div()
            .size_full()
            .text_color(theme.background)
            .text_bg(theme.foreground)
            .child(super::ListElement::new(
                held(Vec::new()),
                0.,
                0,
                Rc::clone(&self.list),
            ))
    }
}

fn painted_background(
    cx: &mut gpui::TestAppContext,
    window: gpui::AnyWindowHandle,
) -> Option<gpui::Hsla> {
    use gpui::AppContext;
    cx.update_window(window, |_, window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
        let quads = window.painted_quads();
        assert_eq!(
            quads.len(),
            1,
            "an empty list lost its only background quad"
        );
        quads[0].background.as_solid()
    })
    .expect("the probe window is open")
}

#[test]
fn default_root_paints_a_contrasting_canvas() {
    let mut cx = real_cx();
    let window = open(&mut cx, held(Vec::new()), 320., 120.);
    let theme = crate::palette::Theme::default();
    assert_eq!(
        painted_background(&mut cx, window.into()),
        Some(theme.background)
    );
    let palette = super::Palette::inherited(&gpui::TextStyle::default(), theme);
    assert_eq!(
        (palette.background, palette.foreground),
        (theme.background, theme.foreground)
    );
    assert_ne!(theme.background, theme.foreground);
}

#[test]
fn root_uses_the_installed_theme() {
    let mut cx = real_cx();
    let original = crate::palette::Theme::default();
    let theme = crate::palette::Theme {
        background: original.foreground,
        foreground: original.background,
        ..original
    };
    cx.update(|cx| cx.set_global(theme));
    let window = open(&mut cx, held(Vec::new()), 320., 120.);
    assert_eq!(
        painted_background(&mut cx, window.into()),
        Some(theme.background)
    );
    let palette = super::Palette::inherited(&gpui::TextStyle::default(), theme);
    assert_eq!(
        (palette.background, palette.foreground),
        (theme.background, theme.foreground)
    );
}

#[test]
fn inherited_background_keeps_its_text_colour() {
    let mut cx = real_cx();
    let theme = crate::palette::Theme::default();
    let list = Rc::new(std::cell::RefCell::new(super::ListState::new(
        super::bench::bench_typeface(),
    )));
    let window = cx.open_window(gpui::size(gpui::px(320.), gpui::px(120.)), |_, _| {
        InheritedProbe { list }
    });
    assert_eq!(
        painted_background(&mut cx, window.into()),
        Some(theme.foreground)
    );
    let style = gpui::TextStyle {
        color: theme.background,
        background_color: Some(theme.foreground),
        ..Default::default()
    };
    let palette = super::Palette::inherited(&style, crate::palette::Theme::default());
    assert_eq!(
        (palette.background, palette.foreground),
        (theme.foreground, theme.background)
    );
}

#[test]
fn hidden_names_meet_aa_and_remain_quieter_than_primary_text() {
    use crate::{
        palette::{color, hidden_name_ink, Theme},
        row::NameInk,
    };
    use flea::{
        desktop_theme::{self, Desktop, PortalAppearance},
        theme::ratio,
    };

    let portal = |scheme, contrast| {
        let palette = desktop_theme::resolve(
            None,
            false,
            &Desktop::default(),
            Some(PortalAppearance {
                scheme,
                contrast,
                accent: None,
            }),
        );
        Theme::from_desktop_palette(&palette, false).0
    };
    let tokyo = Theme::from_text(
        "background='#1a1b26'\ndark_background='#13141c'\nforeground='#a9b1d6'\nmuted='#414868'",
    );
    let latte = Theme::from_text(
        "background='#eff1f5'\ndark_background='#e3e4e8'\nforeground='#4c4f69'\nmuted='#acb0be'",
    );
    let light = desktop_theme::SCHEME_LIGHT;
    let high = desktop_theme::CONTRAST_HIGH;
    for (name, theme) in [
        ("Tokyo Night", tokyo),
        ("Catppuccin Latte", latte),
        ("Portal Stock Light", portal(light, 0)),
        ("High Contrast light", portal(light, high)),
        (
            "High Contrast dark",
            portal(desktop_theme::SCHEME_DARK, high),
        ),
    ] {
        let palette = super::Palette::inherited(&gpui::TextStyle::default(), theme);
        assert_eq!(palette.name(NameInk::Hidden, true), palette.foreground);
        for (surface, ground, ink) in [
            (
                "listing",
                palette.background,
                palette.name(NameInk::Hidden, false),
            ),
            (
                "card",
                theme.surface,
                hidden_name_ink(theme.muted, theme.surface),
            ),
        ] {
            let (ground, ink) = (color(ground).quantized(), color(ink).quantized());
            let hidden = ratio(ink, ground);
            let primary = ratio(color(palette.foreground).quantized(), ground);
            let original = ratio(
                color(theme.muted).alpha(0.65).over(ground).quantized(),
                ground,
            );
            println!("{name} {surface}: {} on {} = {hidden:.6}:1, primary {primary:.6}:1, original {original:.6}:1", ink.hex(), ground.hex());
            assert!(
                hidden >= 4.5 && hidden < primary,
                "{name} {surface}: {hidden} vs {primary}"
            );
        }
    }
}

#[test]
fn the_list_palette_shades_hidden_links_and_executables() {
    use crate::{
        palette::{hidden_name_ink, Theme},
        row::{name_ink, NameInk},
    };
    use flea::protocol::RowFacts;

    let palette = super::Palette::inherited(&gpui::TextStyle::default(), Theme::default());
    let quiet = hidden_name_ink(palette.muted, palette.background);
    for (mode, role) in [
        (0o120777, NameInk::Symlink),
        (0o100755, NameInk::Executable),
    ] {
        let mut row = RowFacts {
            name: "visible".into(),
            mode,
            real_modes: true,
            ..RowFacts::default()
        };
        assert_eq!(name_ink(&row), role);
        row.rule_hidden = true;
        assert_eq!(palette.name(name_ink(&row), false), quiet);
        assert_eq!(palette.name(name_ink(&row), true), palette.foreground);
    }
}
