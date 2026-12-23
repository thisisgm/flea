//! Legend sizes: text size 14 draws the board's sizes, and a larger text size scales every size and floor with it.
//! Cap geometry: one gap between neighbours at every unit, and ISO Enter's two pieces joined as one key.
use super::legends::{inner_height, legend_size, line_box, stack, BORDER, CLEAR, LIP};
use super::{join_areas, row_top, span, CAP_GAP};
use flea::keys::physical::Part;

#[test]
fn text_size_14_keeps_the_boards_legends() {
    assert!((legend_size("A", 40., 1.) - 13.6).abs() < 1e-3);
    assert_eq!(legend_size("A", 28., 1.), 10.);
    assert!((legend_size("TAB", 40., 1.) - 10.).abs() < 1e-3);
    // Four letters keep a tenth of a one-unit cap clear on each side, which the smallest cap spends a floor on.
    assert!((legend_size("CAPS", 28., 1.) - 7.097).abs() < 1e-3);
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
    let letter = legend_size("A", 56., scale);
    assert!((letter - 56. * 0.34).abs() < 1e-3, "a letter at {letter}");
    let name = legend_size("CAPS", 40., scale);
    assert!((name - 7.5 * scale).abs() < 1e-3, "a name at {name}");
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
        let bound = inks(Look::Bound, &ink);
        let faint = inks(Look::Faint, &ink);
        let high = ratio(color(bound.text).quantized(), color(bound.fill).quantized());
        let low = ratio(color(faint.text).quantized(), tray);
        let raised = ratio(color(bound.edge).quantized(), tray);
        let recessed = ratio(color(faint.edge).quantized(), tray);
        eprintln!("{name} caps {high:.3} {low:.3} {raised:.3} {recessed:.3}");
        assert_eq!(color(faint.fill).quantized(), tray);
        assert!(color(bound.fill).luminance() > tray.luminance());
        assert!(raised >= 1.55, "{name} bound edge");
        assert!((1.12..=1.30).contains(&recessed), "{name} faint edge");
        assert!(
            high >= if tray.luminance() > 0.5 { 10.5 } else { 8. },
            "{name} bound"
        );
        assert!(high >= 1.6 * low, "{name} legend hierarchy");
        assert!(low >= 4.5, "{name} faint {low}");
        result_contrast(name, &ink);
        for (look, floor) in [
            (Look::Lit, 4.6),
            (Look::Bound, 7.),
            (Look::Custom, 7.),
            (Look::Faint, 4.5),
        ] {
            let paint = inks(look, &ink);
            let fill = color(paint.fill).quantized();
            let text = color(paint.text).quantized();
            let shifted = color(paint.shifted).quantized();
            let edge = color(paint.edge).quantized();
            let edge_floor = match look {
                Look::Faint => 1.12,
                Look::Bound => 1.55,
                _ => 1.8,
            };
            assert!(ratio(edge, tray) >= edge_floor, "{name} {look:?} edge");
            assert!(
                ratio(text, fill) >= floor,
                "{name} {look:?} label {}",
                ratio(text, fill)
            );
            assert!(
                ratio(shifted, fill) >= 4.5,
                "{name} {look:?} shifted {}",
                ratio(shifted, fill)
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

fn result_contrast(name: &str, ink: &super::Ink) {
    use super::super::super::results::{custom_ink, result_ink};
    use super::color;
    use flea::theme::ratio;
    let card = color(ink.surface).quantized();
    for tint in [0., 0.065, 0.15] {
        let button = result_ink(ink, tint);
        let ground = color(button.surface).quantized();
        assert!(
            ratio(color(button.muted).quantized(), ground) >= 4.5,
            "{name} Change"
        );
        assert!(
            ratio(color(button.accent).quantized(), ground) >= 3.,
            "{name} button frame"
        );
    }
    let row = result_ink(ink, 0.15);
    let fill = color(row.surface).quantized();
    let rail = color(row.accent).quantized();
    let text = color(row.foreground).quantized();
    let wash = color(row.wash14).quantized();
    let custom = color(custom_ink(&row, false)).quantized();
    let matched = color(custom_ink(&row, true)).quantized();
    eprintln!(
        "{name} row {:.3} {:.3} {:.3} {:.3} {:.3} {:.3}",
        ratio(rail, card),
        ratio(rail, fill),
        ratio(text, fill),
        ratio(text, wash),
        ratio(custom, fill),
        ratio(matched, wash)
    );
    assert!(
        ratio(rail, card) >= 3.5 && ratio(rail, fill) >= 3.5,
        "{name} rail"
    );
    assert!(
        ratio(text, fill) >= 6.5 && ratio(text, wash) >= 4.5,
        "{name} label"
    );
    assert!(
        ratio(custom, fill) >= 4.5 && ratio(matched, wash) >= 4.5,
        "{name} custom"
    );
}

#[test]
fn faint_printing_keys_and_function_keys_are_enabled_unlike_locks() {
    use crate::g2::settings_pages::sheet_keyboard_mounted_tests::opened;
    let sheet = opened(1100., 700.);
    sheet.view.read_with(&sheet.cx, |view, _| {
        let board = view.sheet.keyboard.as_ref().unwrap();
        let face = |id| board.faces.iter().find(|face| face.cap.id == id).unwrap();
        for id in ["FK01", "AD01", "AE01", "LCTL"] {
            assert!(super::clickable(face(id)), "{id}");
        }
        assert!(!face("AE01").shifted.is_empty());
        for id in ["CAPS", "SCLK", "PAUS"] {
            assert!(!super::clickable(face(id)), "{id}");
        }
    });
}

#[test]
fn legends_use_centered_weights_and_scaled_sizes() {
    use super::{legend_style, FontWeight};
    use crate::g2::settings_pages::sheet_keyboard_mounted_tests::opened;
    let sheet = opened(1100., 700.);
    sheet.view.read_with(&sheet.cx, |view, _| {
        let board = view.sheet.keyboard.as_ref().unwrap();
        let face = |id| board.faces.iter().find(|face| face.cap.id == id).unwrap();
        let letter = legend_style(face("AD01"), 28., 1.);
        assert_eq!(letter, (10., Some(FontWeight::MEDIUM)));
        for id in ["FK01", "FK07", "FK09", "FK12"] {
            let (size, weight) = legend_style(face(id), 32., 1.);
            assert_eq!(weight, Some(FontWeight::MEDIUM), "{id}");
            assert_eq!(size, legend_style(face("HOME"), 32., 1.).0, "{id}");
        }
        for key in board.faces.iter().filter(|face| !face.shifted.is_empty()) {
            for (unit, scale) in [(28., 1.), (32., 10. / 12.), (56., 17. / 12.)] {
                let (size, weight) = legend_style(key, unit, scale);
                assert_eq!(weight, Some(FontWeight::MEDIUM), "{}", key.cap.id);
                assert_eq!(size, stack(unit, scale).base, "{}", key.cap.id);
            }
        }
        let sclk = legend_style(face("SCLK"), 32., 1.);
        assert_eq!(sclk.1, None);
        assert!((7.5..=8.).contains(&sclk.0), "sclk {}", sclk.0);
    });
}

#[test]
fn a_pair_of_legends_keeps_clear_of_itself_and_the_borders_at_every_unit() {
    // JetBrains Mono inks a bracket 0.12 em below its baseline to 0.84 em above; its line centers 0.36 em above it.
    let ink = |top: f32, size: f32| {
        let baseline = (top + line_box(size) / 2. + 0.36 * size).round();
        (baseline - 0.84 * size, baseline + 0.12 * size)
    };
    // Every text size from 12 to 17, from the unit its smallest legends need.
    let sizes = (12..=17).flat_map(|text| (28 * text / 12..=56).map(move |unit| (unit, text)));
    for (unit, text) in sizes {
        let (unit, scale) = (unit as f32, text as f32 / 12.);
        let inner = inner_height(unit);
        let pair = stack(unit, scale);
        let budget = pair.shifted + pair.gap + pair.base + 3. * CLEAR + LIP;
        assert!(budget <= inner + 1e-3, "{budget} in {inner} at unit {unit}");
        assert!(pair.shifted >= (7. * scale).floor() && pair.base >= (9. * scale).floor());
        assert!(pair.shifted < pair.base, "unit {unit}");
        let (over, under) = ink(pair.top, pair.shifted);
        let (from, to) = ink(pair.top + line_box(pair.shifted) + pair.gap, pair.base);
        assert!(
            over >= CLEAR,
            "the shifted legend's top {over} at unit {unit}"
        );
        assert!(from - under >= CLEAR, "{under} meets {from} at unit {unit}");
        assert!(
            to <= inner - LIP,
            "the base's foot {to} in {inner} at unit {unit}"
        );
        let off = (over + to) / 2. - inner / 2.;
        assert!(
            off.abs() <= 1.,
            "the pair sits {off} off centre at unit {unit}"
        );
    }
}

#[test]
fn named_caps_keep_room_beside_their_letters_at_every_unit() {
    // Every monospace cell here is 0.6 em; a tenth of the cap stays clear on each side.
    let caps = flea::keys::physical::caps(true);
    for name in [
        "PGUP", "PGDN", "HOME", "SCRL", "PAUS", "SUPER", "MENU", "CTRL",
    ] {
        let cap = caps.iter().find(|cap| cap.name == name).unwrap();
        for unit in 28..=56 {
            let unit = unit as f32;
            let (_, wide) = span(cap.x, cap.w, unit);
            let inside = wide - 2. * BORDER;
            let size = legend_size(name, unit, 1.);
            let side = (inside - name.len() as f32 * 0.6 * size) / 2.;
            assert!(side >= 0.1 * inside, "{name} keeps {side} at unit {unit}");
            assert!(size >= 7., "{name} reads at {size} at unit {unit}");
        }
    }
}

#[test]
fn drawn_legends_are_centered_on_their_caps() {
    use crate::g2::settings_pages::sheet_keyboard_mounted_tests::opened;
    for (width, height) in [(1100., 700.), (2560., 1400.)] {
        let mut sheet = opened(width, height);
        for (cap, legends) in [
            ("sheet-cap-PGUP", ["sheet-legend-PGUP"].as_slice()),
            ("sheet-cap-AD01", &["sheet-legend-AD01"]),
            (
                "sheet-cap-AD11",
                &["sheet-shifted-AD11", "sheet-legend-AD11"],
            ),
        ] {
            let cap = sheet.cx.debug_bounds(cap).unwrap();
            let boxes: Vec<_> = legends
                .iter()
                .map(|id| sheet.cx.debug_bounds(id).unwrap())
                .collect();
            for legend in &boxes {
                assert_eq!(legend.center().x, cap.center().x, "{legends:?}");
                assert!(legend.top() > cap.top() && legend.bottom() < cap.bottom());
            }
            if let [shifted, base] = boxes[..] {
                assert!(base.top() - shifted.bottom() >= gpui::px(2.));
            } else {
                assert_eq!(boxes[0].center().y, cap.center().y, "{legends:?}");
            }
        }
    }
}
