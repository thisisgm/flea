//! Regression tests for `lift_on_ground` mixed lifted-vs-resting swatch distinctness and stock stability.
use super::tagtheme::*;

const FOCUSED_TAG_CONTRAST: f64 = 3.05;
const ROW_FOCUS: f64 = 0.08;

fn focused_pair(colors_toml: &str) -> ([String; 7], [String; 7], String) {
    let theme = crate::theme::Theme::resolve(colors_toml, "", "", None, "");
    let bg = theme.colors.background.hex();
    let surface = theme.colors.surface.hex();
    let tags = tag_theme_filled(
        |key| theme.palette.get(key).map(|color| color.hex()),
        &bg,
        &surface,
    );
    let focused_ground = theme
        .colors
        .surface
        .mix(theme.colors.foreground, ROW_FOCUS)
        .quantized()
        .hex();
    let lifted = lift_on_ground(&tags.menu_colors, &focused_ground, FOCUSED_TAG_CONTRAST);
    (tags.menu_colors, lifted, focused_ground)
}

fn assert_all_distinct_and_contrasting(
    resting: &[String; 7],
    lifted: &[String; 7],
    ground: &str,
    label: &str,
) {
    let under = parse(ground).unwrap();
    for at in 0..7 {
        let cr = ratio_of(parse(&lifted[at]).unwrap(), under);
        assert!(
            cr >= FOCUSED_TAG_CONTRAST,
            "{label} slot {at} ({}) on {ground}: contrast {cr:.3} < {FOCUSED_TAG_CONTRAST}",
            lifted[at]
        );
        for other in 0..7 {
            if other == at {
                continue;
            }
            let apart_rest = oklab_distance(&lifted[at], &resting[other]);
            assert!(
                apart_rest >= DISTINCT_OKLAB,
                "{label} lifted {at} ({}) vs resting {other} ({}): {apart_rest:.6} < {DISTINCT_OKLAB}",
                lifted[at],
                resting[other]
            );
            let apart_lift = oklab_distance(&lifted[at], &lifted[other]);
            assert!(
                apart_lift >= DISTINCT_OKLAB,
                "{label} lifted {at} ({}) vs lifted {other} ({}): {apart_lift:.6} < {DISTINCT_OKLAB}",
                lifted[at],
                lifted[other]
            );
        }
    }
}

#[test]
fn lifted_focused_swatches_stay_distinct_from_other_resting_swatches_and_keep_stock_themes() {
    // Custom theme where lifted Purple collided with resting Gray at 0.034007.
    let custom = "background = '#000000'\nforeground = '#f0f0f0'\nmagenta = '#635183'";
    let (resting, lifted, ground) = focused_pair(custom);
    assert_all_distinct_and_contrasting(&resting, &lifted, &ground, "custom");

    // Slot 0 (Red) collision against a resting neighbor also separates cleanly.
    let mut red_clash = CANONICAL.map(String::from);
    red_clash[0] = "#994433".into();
    red_clash[1] = ensure_ratio("#994433", "#131313", FOCUSED_TAG_CONTRAST);
    let lifted_red = lift_on_ground(&red_clash, "#131313", FOCUSED_TAG_CONTRAST);
    assert!(
        ratio_of(parse(&lifted_red[0]).unwrap(), parse("#131313").unwrap()) >= FOCUSED_TAG_CONTRAST
    );
    assert!(
        oklab_distance(&lifted_red[0], &red_clash[1]) >= DISTINCT_OKLAB,
        "lifted Red {} must separate from resting Orange {}",
        lifted_red[0],
        red_clash[1]
    );

    // Every stock theme stays >= 3.05 and distinct; Catppuccin Latte and Tokyo Night Yellow stay pinned.
    let fixture =
        crate::jsondoc::parse(include_str!("../../tests/fixtures/theme-palettes.json")).unwrap();
    let palettes = fixture.get("palettes").unwrap().as_object().unwrap();
    for (name, palette) in palettes {
        let (resting, lifted, ground) = focused_pair(palette.as_str().unwrap());
        assert_all_distinct_and_contrasting(&resting, &lifted, &ground, name);
        if name == "catppuccin-latte" {
            let gpui_lifted = lift_on_ground(&resting, "#d5d7dc", FOCUSED_TAG_CONTRAST);
            let expected = ensure_ratio(&resting[2], "#d5d7dc", FOCUSED_TAG_CONTRAST);
            assert_eq!(gpui_lifted[2], expected);
            let cr = ratio_of(parse(&gpui_lifted[2]).unwrap(), parse("#d5d7dc").unwrap());
            assert!(cr >= FOCUSED_TAG_CONTRAST, "latte yellow contrast {cr:.3}");
        } else if name == "tokyo-night" {
            let gpui_lifted = lift_on_ground(&resting, "#20212b", FOCUSED_TAG_CONTRAST);
            assert_eq!(gpui_lifted[2], "#e0af68");
            let cr = ratio_of(parse(&gpui_lifted[2]).unwrap(), parse("#20212b").unwrap());
            assert!((cr - 7.993).abs() < 0.01, "tokyo yellow contrast {cr:.3}");
        }
    }
}

#[test]
fn exhausted_custom_theme_resolves_lifted_and_resting_collisions() {
    // Partial custom theme where fixed seeds and canonical retry exhaust on Gray.
    let custom = "\
background = '#b4b4b4'
foreground = '#000000'
red = '#000000'
orange = '#505050'
blue = '#4c5378'
dark_foreground = '#606060'
";
    let (resting, lifted, ground) = focused_pair(custom);
    assert_eq!(ground, "#a6a6a6");
    assert_all_distinct_and_contrasting(&resting, &lifted, &ground, "exhausted custom");

    // Chromatic slot (Red) where every fixed red seed + canonical red collides with resting peers.
    let mid = "#a6a6a6";
    let resting_red_exhaust = [
        ensure_ratio("#c40020", mid, FOCUSED_TAG_CONTRAST),
        ensure_ratio("#ff2a4b", mid, FOCUSED_TAG_CONTRAST),
        ensure_ratio("#c40020", mid, FOCUSED_TAG_CONTRAST),
        ensure_ratio("#ff7a8a", mid, FOCUSED_TAG_CONTRAST),
        ensure_ratio(CANONICAL[0], mid, FOCUSED_TAG_CONTRAST),
        ensure_ratio(CANONICAL[3], mid, FOCUSED_TAG_CONTRAST),
        ensure_ratio(CANONICAL[4], mid, FOCUSED_TAG_CONTRAST),
    ];
    let lifted_red_exhaust = lift_on_ground(&resting_red_exhaust, mid, FOCUSED_TAG_CONTRAST);
    assert_all_distinct_and_contrasting(
        &resting_red_exhaust,
        &lifted_red_exhaust,
        mid,
        "exhausted chromatic",
    );
}

#[test]
fn exhausted_chromatic_fallback_prefers_tag_hue_window() {
    let custom = "\
background = '#b4b4b4'
foreground = '#000000'
orange = '#a61f0a'
magenta = '#7e425b'
";
    let (resting, lifted, ground) = focused_pair(custom);
    assert_eq!(ground, "#a6a6a6");
    assert_all_distinct_and_contrasting(&resting, &lifted, &ground, "red hue fallback");
    let red_rgb = parse(&lifted[0]).unwrap();
    assert!(
        !is_grey(red_rgb),
        "focused Red {} must stay chromatic",
        lifted[0]
    );
    let red_hue = hue(red_rgb);
    assert_eq!(
        outside(red_hue, HUE_WINDOWS[0]),
        0.0,
        "focused Red {} (hue {red_hue:.1}) must stay inside Red window {:?}",
        lifted[0],
        HUE_WINDOWS[0]
    );
}

#[test]
fn all_stock_themes_keep_exact_resting_and_focused_swatches() {
    // Exact R5/R6 resting and focused swatches for all 23 stock themes.
    const EXPECTED: [(&str, &str, &str, &str); 23] = [
        ("catppuccin", "#252533", "#f38ba8,#f6b6ab,#f9e2af,#a6e3a1,#89b4fa,#f5c2e7,#6c7086", "#f38ba8,#f6b6ab,#f9e2af,#a6e3a1,#89b4fa,#f5c2e7,#6c7086"),
        ("catppuccin-latte", "#d7d8de", "#d20f39,#d84e2b,#b67418,#3b9427,#1e66f5,#c061a7,#7f828f", "#d20f39,#d34c2a,#a86b15,#378a24,#1e66f5,#b25a9b,#757884"),
        ("ethereal", "#181822", "#ed5b5a,#eb8b54,#e9bb4f,#92a593,#7d82d9,#c89dc1,#6d7db6", "#ed5b5a,#eb8b54,#e9bb4f,#92a593,#7d82d9,#c89dc1,#6d7db6"),
        ("everforest", "#2f3436", "#e67e80,#e09d7f,#dbbc7f,#a7c080,#7fbbb3,#d699b6,#697176", "#e67e80,#e09d7f,#dbbc7f,#a7c080,#7fbbb3,#d699b6,#777e82"),
        ("flexoki-light", "#e0ddd3", "#d14d41,#cb742a,#aa8410,#7f9135,#205ea6,#ce5d97,#878580", "#d14d41,#b76926,#99770e,#72832f,#205ea6,#c1578d,#7e7c78"),
        ("gruvbox", "#2d2b28", "#ea6962,#e1875c,#d8a657,#a9b665,#7daea3,#d3869b,#7c6f64", "#ea6962,#e1875c,#d8a657,#a9b665,#7daea3,#d3869b,#7f7368"),
        ("hackerman", "#191c23", "#f7768e,#eb927b,#e0af68,#4fe88f,#829dd4,#ad8ee6,#6a6e95", "#f7768e,#eb927b,#e0af68,#4fe88f,#829dd4,#ad8ee6,#6a6e95"),
        ("jade-horse", "#202f29", "#d88d91,#d2ab8d,#c5cc91,#8bcbb1,#96b7d0,#b7a1c8,#91ad9f", "#d88d91,#d2ab8d,#c5cc91,#8bcbb1,#96b7d0,#b7a1c8,#91ad9f"),
        ("kanagawa", "#27262a", "#c34043,#c17158,#c0a36e,#76946a,#7e9cd8,#957fb8,#727169", "#c44447,#c17158,#c0a36e,#76946a,#7e9cd8,#957fb8,#727169"),
        ("last-horizon", "#1c1c1c", "#c38b7b,#eb927b,#e0af68,#87a9b0,#7aa2f7,#c4d8e2,#635a5d", "#c38b7b,#eb927b,#e0af68,#87a9b0,#7aa2f7,#c4d8e2,#6e6669"),
        ("lumon", "#202b31", "#f7768e,#eb927b,#e0af68,#5e95bc,#6fb8e3,#8bc9eb,#4d86b0", "#f7768e,#eb927b,#e0af68,#5e95bc,#6fb8e3,#8bc9eb,#4d86b0"),
        ("lupine", "#dcdcdc", "#c900c4,#bc7562,#a6824d,#4a2fd0,#3264eb,#8a4ad7,#757575", "#c900c4,#ac6b5a,#977646,#4a2fd0,#3264eb,#8a4ad7,#757575"),
        ("matte-black", "#1b1b1b", "#d35f5f,#c63d3d,#b91c1c,#ffc107,#7aa2f7,#ad8ee6,#5f5f5f", "#d35f5f,#c63d3d,#ffdb00,#ffc107,#7aa2f7,#ad8ee6,#686868"),
        ("miasma", "#272725", "#736350,#8d6242,#b36d43,#5f875f,#7aa2f7,#ad8ee6,#5a638c", "#7e6f5e,#ff6600,#b36d43,#5f875f,#7aa2f7,#ad8ee6,#676f95"),
        ("nord", "#31363f", "#bf616a,#d5967a,#ebcb8b,#a3be8c,#81a1c1,#b48ead,#677181", "#c0646d,#d5967a,#ebcb8b,#a3be8c,#81a1c1,#b48ead,#78818f"),
        ("retro-82", "#16222d", "#f85525,#faa968,#e97b3c,#028391,#3f8f8a,#ad8ee6,#565f89", "#f85525,#faa968,#e97b3c,#028391,#3f8f8a,#ad8ee6,#616a91"),
        ("ristretto", "#312a2a", "#fd6883,#fb9a77,#f9cc6c,#adda78,#7aa2f7,#a8a9eb,#72696a", "#fd6883,#fb9a77,#f9cc6c,#adda78,#7aa2f7,#a8a9eb,#7c7374"),
        ("rose-pine", "#e1dbd9", "#b4637a,#ba734e,#b37827,#286983,#538e99,#907aa9,#878393", "#b4637a,#ad6b48,#a77024,#286983,#4d848f,#8873a0,#7d7988"),
        ("solitude", "#1b1d1f", "#596063,#eb927b,#d9dbdc,#9fa5a9,#798186,#ad8ee6,#565f89", "#646a6d,#eb927b,#d9dbdc,#9fa5a9,#798186,#ad8ee6,#5f6790"),
        ("starship", "#28282a", "#ff5f4a,#eb927b,#ffc27a,#ff9f0a,#8fb8de,#ff8fa3,#98989d", "#ff5f4a,#eb927b,#ffc27a,#ff9f0a,#8fb8de,#ff8fa3,#98989d"),
        ("tokyo-night", "#1f212b", "#f7768e,#eb927b,#e0af68,#9ece6a,#7aa2f7,#ad8ee6,#57608a", "#f7768e,#eb927b,#e0af68,#9ece6a,#7aa2f7,#ad8ee6,#636b92"),
        ("vantablack", "#1d1d1d", "#a4a4a4,#b9b9b9,#cecece,#9ece6a,#8d8d8d,#ad8ee6,#5d5d5d", "#a4a4a4,#b9b9b9,#cecece,#9ece6a,#8d8d8d,#ad8ee6,#696969"),
        ("white", "#e1e1e1", "#2a2a2a,#c57a67,#4a4a4a,#3a3a3a,#1a1a1a,#9c80d0,#8e8e8e", "#2a2a2a,#b16e5d,#4a4a4a,#3a3a3a,#1a1a1a,#8b72b9,#7f7f7f"),
    ];
    let fixture =
        crate::jsondoc::parse(include_str!("../../tests/fixtures/theme-palettes.json")).unwrap();
    let palettes = fixture.get("palettes").unwrap().as_object().unwrap();
    assert_eq!(palettes.len(), EXPECTED.len());
    for (name, exp_ground, exp_rest, exp_lift) in EXPECTED {
        let palette = palettes
            .iter()
            .find_map(|(k, v)| (k == name).then_some(v.as_str().unwrap()))
            .unwrap_or_else(|| panic!("missing stock theme {name}"));
        let (resting, lifted, ground) = focused_pair(palette);
        assert_eq!(ground, exp_ground, "{name} focused ground");
        assert_eq!(resting.join(","), exp_rest, "{name} resting swatches");
        assert_eq!(lifted.join(","), exp_lift, "{name} focused swatches");
    }
}
