use super::Theme;
use flea::ui_logic_rail_places::tagtheme::{
    ensure_ratio, hue, is_grey, oklab_distance, outside, ratio_of, CANONICAL, DISTINCT_OKLAB,
    FAR_FROM_NAME, HUE_WINDOWS, MIN_RATIO, ROLES,
};
use gpui::{Hsla, Rgba};

// Every frozen stock palette plus the two fixture themes, so no installed Omarchy changes the inputs.
fn palettes() -> Vec<(String, String)> {
    let doc = flea::jsondoc::parse(include_str!(
        "../../../../tests/fixtures/theme-palettes.json"
    ))
    .expect("frozen palettes");
    let mut out: Vec<(String, String)> = doc
        .get("palettes")
        .and_then(|p| p.as_object())
        .expect("palettes object")
        .iter()
        .map(|(name, text)| {
            (
                name.clone(),
                text.as_str().expect("palette text").to_owned(),
            )
        })
        .collect();
    assert!(out.len() >= 23, "stock palette coverage shrank");
    out.push((
        "sunset".into(),
        include_str!("../../../../tests/fixtures/sunset/colors.toml").into(),
    ));
    out.push((
        "cool-dawn".into(),
        include_str!("../../../../tests/fixtures/cool-dawn/colors.toml").into(),
    ));
    out
}

fn rgb(color: Hsla) -> [f64; 3] {
    let c: Rgba = color.into();
    [c.r, c.g, c.b].map(|v| f64::from((v.clamp(0., 1.) * 255.).round()) / 255.)
}

fn hex(color: Hsla) -> String {
    flea::ui_logic_rail_places::tagtheme::hex_of(rgb(color))
}

fn role(text: &str, key: &str) -> Option<String> {
    flea::colours::entries(text)
        .into_iter()
        .rev()
        .find(|(name, _)| *name == key)
        .map(|(_, hex)| hex.to_ascii_lowercase())
}

#[test]
fn every_stock_tag_draws_near_its_names_hue_at_three_to_one() {
    for (name, text) in palettes() {
        let theme = Theme::from_text(&text);
        let (ground, plane) = (rgb(theme.background), rgb(theme.surface));
        for (at, key) in ROLES.iter().enumerate() {
            if role(&text, key).is_none() {
                continue;
            }
            for (drawn, under, what) in [
                (theme.tag_listing_inks[at], ground, "listing"),
                (theme.tag_menu_inks[at], plane, "menu"),
            ] {
                let ink = rgb(drawn);
                let held = ratio_of(ink, under) >= MIN_RATIO || ink == [0.0; 3] || ink == [1.0; 3];
                assert!(held, "{name} {key} {what} {} under 3:1", hex(drawn));
                if at < 6 && !is_grey(ink) {
                    let off = outside(hue(ink), HUE_WINDOWS[at]);
                    assert!(
                        off <= FAR_FROM_NAME,
                        "{name} {key} {what} {} sits {off} degrees outside its name's window",
                        hex(drawn)
                    );
                }
            }
        }
    }
}

#[test]
fn hackermans_red_orange_and_yellow_read_as_their_names() {
    let (_, text) = palettes()
        .into_iter()
        .find(|(name, _)| name == "hackerman")
        .expect("hackerman is stock");
    let theme = Theme::from_text(&text);
    for at in 0..3 {
        for ink in [theme.tag_listing_inks[at], theme.tag_menu_inks[at]] {
            assert_eq!(
                outside(hue(rgb(ink)), HUE_WINDOWS[at]),
                0.0,
                "{} draws {}",
                ROLES[at],
                hex(ink)
            );
        }
    }
}

#[test]
fn every_pair_of_stock_tags_stays_distinct_on_both_grounds() {
    for (name, text) in palettes() {
        let theme = Theme::from_text(&text);
        for (inks, what) in [
            (theme.tag_listing_inks, "listing"),
            (theme.tag_menu_inks, "menu"),
        ] {
            let drawn: Vec<(&str, String)> = ROLES
                .iter()
                .enumerate()
                .filter(|(_, key)| role(&text, key).is_some())
                .map(|(at, key)| (*key, hex(inks[at])))
                .collect();
            for (i, (first, a)) in drawn.iter().enumerate() {
                for (second, b) in &drawn[i + 1..] {
                    let apart = oklab_distance(a, b);
                    assert!(
                        apart >= DISTINCT_OKLAB,
                        "{name} {first} {a} and {second} {b} on the {what} ground sit {apart} apart"
                    );
                }
            }
        }
    }
}

// A palette whose slots sit near their names keeps its tag colours; sunset's Gray looks like its Purple, so it alone draws the canonical one.
#[test]
fn tokyo_night_and_sunset_keep_their_own_tag_colours() {
    for (name, text) in palettes()
        .into_iter()
        .filter(|(name, _)| name == "tokyo-night" || name == "sunset")
    {
        let theme = Theme::from_text(&text);
        let (ground, plane) = (hex(theme.background), hex(theme.surface));
        for (at, key) in ROLES.iter().enumerate() {
            let own = if name == "sunset" && *key == "dark_foreground" {
                CANONICAL[at].to_owned()
            } else {
                role(&text, key).expect("every tag role is set")
            };
            assert_eq!(
                hex(theme.tag_listing_inks[at]),
                ensure_ratio(&own, &ground, MIN_RATIO),
                "{name} {key}"
            );
            assert_eq!(
                hex(theme.tag_menu_inks[at]),
                ensure_ratio(&own, &plane, MIN_RATIO),
                "{name} {key} menu"
            );
        }
    }
}

#[test]
fn partial_desktop_palette_keeps_seven_distinct_contrasting_tag_swatches() {
    let theme = Theme::from_text(
        "background = '#202326'\nforeground = '#fcfcfc'\naccent = '#3daee9'\n\
         dark_background = '#1b1e20'\nred = '#eb927b'\nmuted = '#a9aaab'\n",
    );
    for (inks, ground) in [
        (theme.tag_listing_inks, theme.background),
        (theme.tag_menu_inks, theme.surface),
    ] {
        for (at, ink) in inks.into_iter().enumerate() {
            assert_ne!(hex(ink), hex(theme.foreground), "{}", ROLES[at]);
            assert!(
                ratio_of(rgb(ink), rgb(ground)) >= MIN_RATIO,
                "{}",
                ROLES[at]
            );
            for previous in &inks[..at] {
                assert!(
                    oklab_distance(&hex(ink), &hex(*previous)) >= DISTINCT_OKLAB,
                    "{} {} matches {}",
                    ROLES[at],
                    hex(ink),
                    hex(*previous)
                );
            }
            assert_eq!(
                hex(ink),
                ensure_ratio(CANONICAL[at], &hex(ground), MIN_RATIO)
            );
        }
    }
}

#[test]
fn mid_tone_partial_palette_keeps_seven_distinct_contrasting_tag_swatches() {
    for background in ["#aabbcc", "#777777", "#808080"] {
        let text = format!("background = '{background}'\nforeground = '#101010'");
        assert_mid_tone_tag_swatches(&Theme::from_text(&text));
    }
}

#[test]
fn exhausted_tag_swatches_retry_both_mid_tone_grounds() {
    let theme =
        Theme::from_text("background = '#959595'\nforeground = '#101010'\ngreen = '#bbcc00'");
    assert_mid_tone_tag_swatches(&theme);
}

#[test]
fn exhausted_listing_tag_swatches_preserve_the_valid_menu_plane() {
    let theme = Theme::from_text(
        "background = '#959595'\nforeground = '#101010'\ngreen = '#bbcc00'\n\
         dark_background = '#1e1e2e'",
    );
    assert_mid_tone_tag_swatches(&theme);
    let green = ROLES.iter().position(|role| *role == "green").unwrap();
    assert_eq!(hex(theme.tag_menu_inks[green]), "#bbcc00");
}

fn assert_mid_tone_tag_swatches(theme: &Theme) {
    for (inks, ground) in [
        (theme.tag_listing_inks, theme.background),
        (theme.tag_menu_inks, theme.surface),
    ] {
        let drawn = inks.map(hex);
        for (at, ink) in inks.into_iter().enumerate() {
            assert!(
                ratio_of(rgb(ink), rgb(ground)) >= MIN_RATIO,
                "{} on {}",
                ROLES[at],
                hex(ground)
            );
            for (earlier, other) in drawn[..at].iter().enumerate() {
                assert!(
                    oklab_distance(&drawn[at], other) >= DISTINCT_OKLAB,
                    "{} {} matches {} {other} on {}",
                    ROLES[at],
                    drawn[at],
                    ROLES[earlier],
                    hex(ground)
                );
            }
        }
    }
}
