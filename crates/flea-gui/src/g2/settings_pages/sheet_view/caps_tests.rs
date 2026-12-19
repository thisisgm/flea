//! Legend sizes: text size 14 draws the board's sizes, and a larger text size scales every size and floor with it.
//! Cap geometry: one gap between neighbours at every unit, and ISO Enter's two pieces joined as one key.
use super::{join_areas, legend_sizes, row_top, span, CAP_GAP};
use flea::keys::physical::Part;

fn near(got: (f32, f32), want: (f32, f32)) -> bool {
    (got.0 - want.0).abs() < 1e-3 && (got.1 - want.1).abs() < 1e-3
}

#[test]
fn text_size_14_keeps_the_boards_legends() {
    // A letter at a third of the unit, a name at a quarter floored at 7, a shifted legend at a fifth floored at 9.
    assert!(near(legend_sizes("A", 1., 40., 1.), (12., 9.)));
    assert!(near(legend_sizes("A", 1., 28., 1.), (8.4, 9.)));
    assert!(near(legend_sizes("TAB", 1.5, 40., 1.), (9.6, 9.)));
    // The smallest unit squeezes a long name to its floor.
    assert!(near(legend_sizes("CAPS", 1.75, 28., 1.), (7., 9.)));
}

#[test]
fn iso_enters_pieces_share_one_right_edge_at_every_unit() {
    // A unit that is no multiple of four put the foot's quarter-unit edges on half pixels, a 1px jog at the join.
    let caps = flea::keys::physical::caps(true);
    let piece = |part| caps.iter().find(|cap| cap.part == part).unwrap();
    let (top, foot) = (piece(Part::EnterTop), piece(Part::EnterFoot));
    for unit in 28..=56 {
        let unit = unit as f32;
        let (top_left, top_w) = span(top.x, top.w, unit);
        let (foot_left, foot_w) = span(foot.x, foot.w, unit);
        assert_eq!(top_left + top_w, foot_left + foot_w, "unit {unit}");
        assert!(foot_left > top_left, "a step at unit {unit}");
    }
}

#[test]
fn caps_keep_one_gap_between_neighbours_at_every_unit() {
    let caps = flea::keys::physical::caps(true);
    for unit in 28..=56 {
        let unit = unit as f32;
        for cap in &caps {
            let (left, wide) = span(cap.x, cap.w, unit);
            let next = caps
                .iter()
                .find(|next| next.row == cap.row && (next.x - (cap.x + cap.w)).abs() < 1e-3);
            if let Some(next) = next {
                let (next_left, _) = span(next.x, next.w, unit);
                assert_eq!(
                    next_left - (left + wide),
                    CAP_GAP,
                    "{} at unit {unit}",
                    cap.id
                );
            }
        }
    }
}

#[test]
fn iso_enters_join_bridges_the_row_gap_inside_the_step_line() {
    // The top piece is a whole cap of its row, so its bottom edge, the step line, lies a gap above the foot's row.
    let caps = flea::keys::physical::caps(true);
    let foot = caps.iter().find(|cap| cap.part == Part::EnterFoot).unwrap();
    for unit in [28., 38., 39., 40., 56.] {
        for width in [1., 1.5] {
            let ((nx, ny, nw, nh), (ax, ay, aw, ah)) = join_areas(foot, unit, width);
            let (left, wide) = span(foot.x, foot.w, unit);
            let step = row_top(foot.row - 1, unit) + unit - CAP_GAP;
            let foot_top = row_top(foot.row, unit);
            assert_eq!(foot_top - step, CAP_GAP, "unit {unit}");
            // The neck carries the foot's sides from within the step line into the foot, so no edge pokes past either.
            assert_eq!((nx, nw), (left, wide), "unit {unit}");
            assert!(ny >= step - width && ny < step, "neck top at unit {unit}");
            assert!(ny + nh > foot_top, "neck foot at unit {unit}");
            // The patch covers the top's bottom edge between the foot's sides, and only there.
            assert_eq!((ax, aw), (left + width, wide - 2. * width), "unit {unit}");
            assert!(ay < step - width && ay + ah > step, "patch at unit {unit}");
        }
    }
}

#[test]
fn a_larger_text_size_scales_the_legends_and_their_floors() {
    // Text size 20's caption is 17: the unit grows to 56, and every legend with it.
    let scale = 17. / 12.;
    let (letter, shifted) = legend_sizes("A", 1., 56., scale);
    assert!((letter - 16.8).abs() < 1e-3, "a letter at {letter}");
    assert!(
        (shifted - 9. * scale).abs() < 1e-3,
        "a shifted legend at {shifted}"
    );
    // The smallest unit at that text size keeps its floors in step: never the 7 and 9 of text size 14.
    let (name, shifted) = legend_sizes("CAPS", 1.75, 40., scale);
    assert!((name - 7. * scale).abs() < 1e-3, "a name at {name}");
    assert!(
        (shifted - 9. * scale).abs() < 1e-3,
        "a shifted legend at {shifted}"
    );
}

#[test]
fn active_custom_bound_and_recessed_caps_clear_the_theme_floors() {
    use super::{color, inks, Ink, Look};
    use crate::g2::settings_pages::sheet_keyboard_mounted_tests::opened;
    use flea::theme::ratio;
    let fixture = flea::jsondoc::parse(include_str!(
        "../../../../../../tests/fixtures/theme-palettes.json"
    ))
    .unwrap();
    let sheet = opened(1100., 700.);
    for (name, text) in fixture.get("palettes").unwrap().as_object().unwrap() {
        let theme = crate::palette::Theme::from_text(text.as_str().unwrap());
        let ink = sheet.view.read_with(&sheet.cx, |view, _| {
            view.sheet_ink(Ink::inherited(&Default::default(), theme))
        });
        let surface = color(ink.surface).quantized();
        assert!(
            ratio(color(ink.foreground).quantized(), surface) >= 7.,
            "{name} primary"
        );
        assert!(
            ratio(color(ink.muted).quantized(), surface) >= 5.5,
            "{name} caption"
        );
        let tray = color(super::tray(&ink)).quantized();
        if matches!(name.as_str(), "tokyo-night" | "catppuccin-latte") {
            let bound = inks(Look::Bound, &ink);
            let faint = inks(Look::Faint, &ink);
            let high = color(bound.text).quantized();
            let low = color(faint.text).quantized();
            assert!(ratio(high, low) >= 3., "{name} legend hierarchy");
            assert!(ratio(high, color(bound.fill).quantized()) >= 7.1);
            assert!((3.3..=3.8).contains(&ratio(low, tray)));
            assert!(color(bound.fill).luminance() > tray.luminance());
            assert!((2.8..=3.4).contains(&ratio(color(bound.edge).quantized(), tray)));
            assert!((1.35..=1.5).contains(&ratio(color(faint.edge).quantized(), tray)));
        }
        for (look, floor) in [
            (Look::Lit, 4.6),
            (Look::Bound, 7.),
            (Look::Custom, 7.),
            (Look::Faint, 3.3),
        ] {
            let paint = inks(look, &ink);
            let fill = color(paint.fill).quantized();
            let text = color(paint.text).quantized();
            let edge = color(paint.edge).quantized();
            let edge_floor = if look == Look::Faint { 1.35 } else { 1.8 };
            assert!(ratio(edge, tray) >= edge_floor, "{name} {look:?} edge");
            assert!(
                ratio(text, fill) >= floor,
                "{name} {look:?} label {}",
                ratio(text, fill)
            );
            if look == Look::Lit {
                assert!(ratio(fill, surface) >= 3., "{name} accent");
                assert!(
                    fill.luminance() > 0. || surface.luminance() > 0.5,
                    "{name} black focus"
                );
            }
        }
    }
}
