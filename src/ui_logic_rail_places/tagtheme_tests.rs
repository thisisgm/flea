// The swatch theme: ported from ui/js/Contrast.js tagTheme with the 0.4.0 fallback triggers (README Tags).
use super::tagtheme::*;

fn palette<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
    move |role| {
        pairs
            .iter()
            .find(|(name, _)| *name == role)
            .map(|(_, hex)| (*hex).to_owned())
    }
}

const DISTINCT: [(&str, &str); 7] = [
    ("red", "#e06c75"),
    ("orange", "#d19a66"),
    ("yellow", "#e5c07b"),
    ("green", "#98c379"),
    ("blue", "#61afef"),
    ("magenta", "#c678dd"),
    ("dark_foreground", "#5c6370"),
];

#[test]
fn a_distinct_palette_draws_swatches_lifted_to_three_to_one() {
    let theme = tag_theme(palette(&DISTINCT), "#282c34", "#21252b");
    assert!(!theme.fallback, "seven distinct colours keep the swatch");
    for (at, hex) in theme.colors.iter().enumerate() {
        assert!(
            ratio_of(parse(hex).unwrap(), parse("#282c34").unwrap()) >= MIN_RATIO,
            "listing colour {at} reaches 3:1: {hex}"
        );
        assert!(
            ratio_of(
                parse(&theme.menu_colors[at]).unwrap(),
                parse("#21252b").unwrap()
            ) >= MIN_RATIO,
            "menu colour {at} reaches 3:1"
        );
    }
    assert_eq!(
        theme.colors[0], "#e06c75",
        "a colour already at 3:1 is kept as given"
    );
}

#[test]
fn the_fallback_stands_only_for_missing_shared_or_grey_colours() {
    let mut missing = DISTINCT.to_vec();
    missing.retain(|(role, _)| *role != "orange");
    let theme = tag_theme(palette(&missing), "#282c34", "#21252b");
    assert!(theme.fallback, "a tag with no colour falls back to digits");
    assert_eq!(theme.colors[1], "", "and its swatch colour stays empty");
    let mut shared = DISTINCT;
    shared[4] = ("blue", "#98C379");
    assert!(
        tag_theme(palette(&shared), "#282c34", "#21252b").fallback,
        "two tags sharing one exact colour fall back, case aside"
    );
    let mut grey = DISTINCT;
    grey[0] = ("red", "#7f7a7a");
    assert!(
        tag_theme(palette(&grey), "#282c34", "#21252b").fallback,
        "a colour tag that is a grey falls back"
    );
    let mut off_hue = DISTINCT;
    off_hue[4] = ("blue", "#4f9a8a");
    assert!(
        !tag_theme(palette(&off_hue), "#282c34", "#21252b").fallback,
        "a hue outside its name's window no longer trips the fallback"
    );
    let mut gray_tag = DISTINCT;
    gray_tag[6] = ("dark_foreground", "#808080");
    assert!(
        !tag_theme(palette(&gray_tag), "#282c34", "#21252b").fallback,
        "the Gray tag may be grey"
    );
    let mut bad = DISTINCT;
    bad[2] = ("yellow", "nope");
    assert!(
        tag_theme(palette(&bad), "#282c34", "#21252b").fallback,
        "an unreadable colour is no colour"
    );
}

#[test]
fn ensure_ratio_walks_toward_the_far_end_and_steps_past_rounding() {
    let dark = "#1d1f21";
    let lifted = ensure_ratio("#303030", dark, 3.0);
    assert!(
        ratio_of(parse(&lifted).unwrap(), parse(dark).unwrap()) >= 3.0,
        "a dim colour lifts on a dark ground: {lifted}"
    );
    let light = "#fafafa";
    let darkened = ensure_ratio("#f0e0a0", light, 3.0);
    assert!(
        ratio_of(parse(&darkened).unwrap(), parse(light).unwrap()) >= 3.0,
        "a pale colour darkens on a light ground: {darkened}"
    );
    assert_eq!(ensure_ratio("#ffffff", "#000000", 3.0), "#ffffff");
    assert_eq!(
        hex_of([1.2, -0.1, 0.5]),
        "#ff0080",
        "channels clamp before they round"
    );
    assert!(is_grey([0.5, 0.5, 0.52]) && !is_grey([0.9, 0.3, 0.3]) && is_grey([0.0, 0.0, 0.0]));
    assert_eq!(
        parse("ff112233"),
        parse("#112233"),
        "an eight-digit colour drops its alpha"
    );
}

#[test]
fn every_lift_holds_three_to_one_after_rounding_on_any_ground() {
    let grounds = [
        "#000000", "#101010", "#1e1e2e", "#2e3440", "#7f7f7f", "#d8dee9", "#eff1f5", "#ffffff",
    ];
    for ground in grounds {
        for (_, hex) in DISTINCT {
            let out = ensure_ratio(hex, ground, 3.0);
            let got = ratio_of(parse(&out).unwrap(), parse(ground).unwrap());
            assert!(
                got >= 3.0 || out == "#000000" || out == "#ffffff",
                "{hex} on {ground} gave {out} at {got}"
            );
        }
    }
}

#[test]
fn the_bench_palette_draws_the_tag_marks_and_tags_menu_board_colours() {
    let bench = [
        ("red", "#d65a4f"),
        ("orange", "#e19763"),
        ("yellow", "#dc9c36"),
        ("green", "#79ab55"),
        ("blue", "#509467"),
        ("magenta", "#8f7351"),
        ("dark_foreground", "#907e64"),
    ];
    let theme = tag_theme(palette(&bench), "#1c120d", "#150d0a");
    // Gray's #907e64 looks like Purple's #8f7351, so Gray draws its canonical colour; the other six are the board's.
    let board = [
        "#d65a4f", "#e19763", "#dc9c36", "#79ab55", "#509467", "#8f7351", "#576089",
    ];
    let menu = [
        "#d65a4f", "#e19763", "#dc9c36", "#79ab55", "#509467", "#8f7351", "#565f89",
    ];
    assert!(
        !theme.fallback,
        "the bench keeps swatches although Purple sits close to Gray"
    );
    assert_eq!(
        theme.colors,
        board.map(String::from),
        "--tag-* on the listing ground"
    );
    assert_eq!(
        theme.menu_colors,
        menu.map(String::from),
        "--tagm-* on the menu surface"
    );
}

#[test]
fn a_colour_far_from_its_tags_name_draws_the_canonical_colour() {
    // Omarchy's stock hackerman: red, orange and yellow are all greens.
    let hackerman = [
        ("red", "#50f872"),
        ("orange", "#50f7a3"),
        ("yellow", "#50f7d4"),
        ("green", "#4fe88f"),
        ("blue", "#829dd4"),
        ("magenta", "#86a7df"),
        ("dark_foreground", "#6a6e95"),
    ];
    let theme = tag_theme(palette(&hackerman), "#0b0c16", "#080910");
    // Purple's #86a7df is a hue near its name but looks like Blue's #829dd4, so it draws its canonical colour too.
    let want = [
        "#f7768e", "#eb927b", "#e0af68", "#4fe88f", "#829dd4", "#ad8ee6", "#6a6e95",
    ];
    assert_eq!(theme.colors, want.map(String::from), "listing");
    assert_eq!(theme.menu_colors, want.map(String::from), "menu");
    assert!(
        !theme.fallback,
        "a canonical colour is not the digit fallback"
    );
    for (at, hex) in theme.colors.iter().take(3).enumerate() {
        let rgb = parse(hex).unwrap();
        assert_eq!(
            outside(hue(rgb), HUE_WINDOWS[at]),
            0.0,
            "{at} {hex} sits in its name's window"
        );
    }
}

#[test]
fn a_hue_near_its_name_and_a_grey_keep_the_themes_colour() {
    // Purple a blue and Blue a teal stay, as do greys, which name no other colour.
    assert_eq!(named(5, "#86a7df"), "#86a7df");
    assert_eq!(named(4, "#509467"), "#509467");
    assert_eq!(named(0, "#565d60"), "#565d60");
    assert_eq!(named(6, "#50f872"), "#50f872", "the Gray tag has no window");
    assert_eq!(named(4, "#e68e0d"), "#7aa2f7", "an orange Blue is far");
    assert_eq!(named(0, "nope"), "nope");
}

#[test]
fn a_tag_that_looks_like_an_earlier_one_draws_its_canonical_colour() {
    let (bg, surface) = ("#282c34", "#21252b");
    let mut alike = DISTINCT;
    alike[5] = ("magenta", "#e06c75");
    alike[6] = ("dark_foreground", "#62afee");
    let theme = tag_theme(palette(&alike), bg, surface);
    assert_eq!(
        theme.colors[0], "#e06c75",
        "the earlier tag keeps its colour"
    );
    assert_eq!(
        theme.colors[4], "#61afef",
        "the earlier tag keeps its colour"
    );
    assert_eq!(
        theme.colors[5], "#ad8ee6",
        "Purple shares Red's exact colour"
    );
    assert_eq!(
        theme.colors[6],
        ensure_ratio("#565f89", bg, MIN_RATIO),
        "Gray is one step from Blue"
    );
    assert_eq!(
        theme.menu_colors[6],
        ensure_ratio("#565f89", surface, MIN_RATIO)
    );
    assert!(
        theme.fallback,
        "an exact shared colour still reports the fallback"
    );
    assert!(oklab_distance("#62afee", "#61afef") < DISTINCT_OKLAB);
    assert!(oklab_distance("#e06c75", "#d19a66") > DISTINCT_OKLAB);
    assert_eq!(
        oklab_distance("", "#61afef"),
        f64::INFINITY,
        "an empty slot is like nothing"
    );
}

#[test]
fn a_tag_alike_only_on_the_menu_ground_draws_its_canonical_colour_on_both() {
    let (bg, surface) = ("#282c34", "#fafafa");
    let mut alike = DISTINCT;
    alike[3] = ("green", "#00ff00");
    alike[6] = ("dark_foreground", "#00dd00");
    assert!(oklab_distance("#00ff00", "#00dd00") > DISTINCT_OKLAB);
    assert_eq!(
        ensure_ratio("#00ff00", surface, MIN_RATIO),
        ensure_ratio("#00dd00", surface, MIN_RATIO),
        "both darken to one ink on the light menu"
    );
    let theme = tag_theme(palette(&alike), bg, surface);
    assert_eq!(
        theme.colors[3], "#00ff00",
        "the earlier tag keeps its colour"
    );
    assert_eq!(theme.colors[6], ensure_ratio(CANONICAL[6], bg, MIN_RATIO));
    assert_eq!(
        theme.menu_colors[6],
        ensure_ratio(CANONICAL[6], surface, MIN_RATIO)
    );
}

#[test]
fn a_canonical_colour_that_matches_an_earlier_tag_sends_that_tag_to_its_own() {
    let (bg, surface) = ("#282c34", "#21252b");
    let mut alike = DISTINCT;
    alike[4] = ("blue", "#a990e8");
    alike[5] = ("magenta", "#a88fe5");
    assert!(oklab_distance("#a990e8", CANONICAL[5]) < DISTINCT_OKLAB);
    let theme = tag_theme(palette(&alike), bg, surface);
    assert_eq!(
        theme.colors[4], CANONICAL[4],
        "Blue gives way to Purple's canonical colour"
    );
    assert_eq!(theme.colors[5], CANONICAL[5]);
    assert!(oklab_distance(&theme.colors[4], &theme.colors[5]) >= DISTINCT_OKLAB);
}

#[test]
fn the_canonical_colours_stay_distinct_on_dark_and_light_grounds() {
    let grounds = [
        "#000000", "#101010", "#1e1e2e", "#2e3440", "#d8dee9", "#eff1f5", "#ffffff",
    ];
    for ground in grounds {
        let lifted = CANONICAL.map(|hex| ensure_ratio(hex, ground, MIN_RATIO));
        for a in 0..CANONICAL.len() {
            for b in a + 1..CANONICAL.len() {
                let apart = oklab_distance(&lifted[a], &lifted[b]);
                assert!(
                    apart >= DISTINCT_OKLAB,
                    "{} and {} on {ground} sit {apart} apart",
                    lifted[a],
                    lifted[b]
                );
            }
        }
    }
}

#[test]
fn a_mid_tone_partial_palette_keeps_all_filled_tags_distinct() {
    let theme = crate::theme::Theme::resolve(
        "background = '#aabbcc'\nforeground = '#101010'",
        "",
        "",
        None,
        "",
    );
    let (bg, surface) = (theme.colors.background.hex(), theme.colors.surface.hex());
    let tags = tag_theme_filled(
        |key| theme.palette.get(key).map(|color| color.hex()),
        &bg,
        &surface,
    );
    for (inks, ground) in [(tags.colors, bg), (tags.menu_colors, surface)] {
        let under = parse(&ground).unwrap();
        for (at, ink) in inks.iter().enumerate() {
            assert!(
                ratio_of(parse(ink).unwrap(), under) >= MIN_RATIO,
                "{ink} on {ground}"
            );
            for other in &inks[..at] {
                assert!(
                    oklab_distance(ink, other) >= DISTINCT_OKLAB,
                    "{ink} and {other} on {ground}"
                );
            }
        }
    }
}

#[test]
fn the_filled_palette_keeps_every_pair_distinct_on_all_grayscale_grounds() {
    let grounds = (0..=255u8)
        .map(|level| format!("#{level:02x}{level:02x}{level:02x}"))
        .chain(["#aabbcc".to_owned()]);
    for ground in grounds {
        let tags = tag_theme_filled(|_| None, &ground, &ground);
        let under = parse(&ground).unwrap();
        let lifted = CANONICAL.map(|hex| ensure_ratio(hex, &ground, MIN_RATIO));
        let already_distinct = lifted.iter().enumerate().all(|(at, ink)| {
            lifted[..at]
                .iter()
                .all(|other| oklab_distance(ink, other) >= DISTINCT_OKLAB)
        });
        for (inks, plane) in [(tags.colors, "listing"), (tags.menu_colors, "menu")] {
            if already_distinct {
                assert_eq!(inks, lifted, "{plane} on {ground}");
            }
            for (at, ink) in inks.iter().enumerate() {
                let ratio = ratio_of(parse(ink).unwrap(), under);
                assert!(ratio >= MIN_RATIO, "{plane} {ink} on {ground}: {ratio}");
                for other in &inks[..at] {
                    let apart = oklab_distance(ink, other);
                    assert!(
                        apart >= DISTINCT_OKLAB,
                        "{plane} {ink} and {other} on {ground}: {apart}"
                    );
                }
            }
        }
    }
}

#[test]
fn the_post_settle_repair_leaves_the_other_ground_alone() {
    let light = CANONICAL.map(|hex| ensure_ratio(hex, "#ffffff", MIN_RATIO));
    let mid = tag_theme_filled(|_| None, "#777777", "#777777");
    let listing = tag_theme_filled(|_| None, "#777777", "#ffffff");
    let menu = tag_theme_filled(|_| None, "#ffffff", "#777777");
    assert_eq!(listing.colors, mid.colors);
    assert_eq!(listing.menu_colors, light);
    assert_eq!(menu.colors, light);
    assert_eq!(menu.menu_colors, mid.menu_colors);
}

#[test]
fn hue_windows_wrap_past_red() {
    assert_eq!(hue([1.0, 0.0, 0.0]), 0.0);
    assert!((hue([1.0, 0.0, 0.5]) - 330.0).abs() < 1e-9);
    assert!((hue([0.0, 0.0, 1.0]) - 240.0).abs() < 1e-9);
    assert_eq!(outside(350.0, (335.0, 12.0)), 0.0);
    assert_eq!(outside(5.0, (335.0, 12.0)), 0.0);
    assert_eq!(outside(132.0, (335.0, 12.0)), 120.0);
    assert_eq!(outside(330.0, (335.0, 12.0)), 5.0);
    assert_eq!(outside(33.0, (250.0, 335.0)), 58.0);
}
