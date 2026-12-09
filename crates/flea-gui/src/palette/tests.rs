use super::*;

fn fixture_ink(value: u32) -> Hsla {
    gpui::rgb(value).into()
}

#[test]
fn accent_precedes_color4_and_frames_keep_the_oracles_contrast() {
    for text in [
        "background='#101315'\naccent='#e5a55b'\ncolor4='#123456'",
        "background='#eff1f5'\naccent='#1e66f5'\ncolor4='#123456'",
    ] {
        let theme = Theme::from_text(text);
        let raw = colours::entries(text)
            .into_iter()
            .find(|(key, _)| *key == "accent")
            .unwrap()
            .1;
        assert_eq!(crate::ipc::rows::colour(theme.accent), raw);
        let rgb = |color| {
            flea::ui_logic_rail_places::tagtheme::parse(&crate::ipc::rows::colour(color)).unwrap()
        };
        assert!(
            flea::ui_logic_rail_places::tagtheme::ratio_of(
                rgb(theme.accent_frame),
                rgb(theme.background)
            ) >= 3.
        );
    }
    let legacy = Theme::from_text("color4='#123456'");
    assert_eq!(crate::ipc::rows::colour(legacy.accent), "#123456");
}

#[test]
fn palette_uses_oem_precedence_and_existing_fallbacks() {
    let theme = Theme::from_text(
        "color0='#cacccc'\ncolor7='#101315'\nbackground='#101315'\nforeground='#cacccc'",
    );
    let fallback = Theme::default();
    assert_eq!(theme.background, fallback.background);
    assert_eq!(theme.foreground, fallback.foreground);
    assert_eq!(theme.accent, fallback.accent);
    assert_eq!(theme.accent_frame, fallback.accent_frame);
    assert_eq!(theme.surface, fixture_ink(0x101315));
    assert_eq!(fallback.surface, fixture_ink(0x181825));
    assert_eq!(Theme::from_text("background='invalid'"), Theme::default());
    let reversed = Theme::from_text("color0='#cacccc'\ncolor7='#101315'");
    assert_eq!(reversed.background, theme.foreground);
    assert_eq!(reversed.foreground, theme.background);
    assert_eq!(reversed.surface, fallback.surface);
}

#[test]
fn identical_quotes_hex_width_and_precedence() {
    let width: Hsla = fixture_ink(0x112233);
    assert_eq!(
        Theme::from_text("background=\"#112233ff\"").background,
        width
    );
    let last: Hsla = fixture_ink(0x445566);
    assert_eq!(
        Theme::from_text("background='#112233'\nbackground='#445566'").background,
        last
    );
    assert_eq!(
        Theme::from_text("foreground=#12345").foreground,
        Theme::default().foreground
    );
}

#[test]
fn inherited_roles_resolve_once_per_ground_and_ink() {
    let (ground, ink): (Hsla, Hsla) = (fixture_ink(0x202020), fixture_ink(0xe0e0e0));
    let start = INHERITED_RESOLVES.get();
    let red: Hsla = fixture_ink(0xbf616a);
    let first = Roles::for_inherited(ground, ink, red);
    assert_eq!(Roles::for_inherited(ground, ink, red), first);
    assert_eq!(INHERITED_RESOLVES.get(), start + 1);
    Roles::for_inherited(fixture_ink(0xf0f0f0), ink, red);
    assert_eq!(INHERITED_RESOLVES.get(), start + 2);
}

// Sample input: the stock catppuccin and tokyo-night colors.toml background, surface, foreground and red lines.
const STOCK: [&str; 2] = [
    "background = \"#1e1e2e\"\ndark_background = \"#161622\"\nforeground = \"#cdd6f4\"\nred = \"#f38ba8\"",
    "background = \"#1a1b26\"\ndark_background = \"#13141c\"\nforeground = \"#a9b1d6\"\nred = \"#f7768e\"",
];

#[test]
fn an_inherited_ground_lifts_the_themes_own_red() {
    let hue = |colour: Hsla| colour.h;
    let mut errors = Vec::new();
    for text in STOCK {
        let theme = Theme::from_text(text);
        // The printer menu's ground: the card surface under the theme's ink.
        let style = gpui::TextStyle {
            color: theme.foreground,
            background_color: Some(theme.surface),
            ..Default::default()
        };
        let error = crate::list::Palette::inherited(&style, theme).error;
        // Lifting mixes toward black or white, which keeps the hue up to 8-bit rounding.
        assert!(
            (hue(error) - hue(theme.urgent)).abs() < 0.005,
            "{text}: {error:?} is not {:?}",
            theme.urgent
        );
        errors.push(error);
    }
    assert_ne!(
        errors[0], errors[1],
        "two stock reds must give two inherited reds"
    );
}
