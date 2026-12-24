//! Every stock palette keeps readable link, program and cursor names on Solid and on glass.
use super::*;
use crate::{
    controls::{CURSOR, ROW_FOCUS},
    palette::controls::tests::stock_fixture,
    window::glass::Inputs,
};
use flea::theme::{Material, Theme as Core};

const STOCK_PALETTES: usize = 23;
const TEXT: f64 = 4.5;

fn stock(mut check: impl FnMut(&str, &str)) {
    let fixture = stock_fixture();
    let palettes = fixture.get("palettes").unwrap().as_object().unwrap();
    assert_eq!(palettes.len(), STOCK_PALETTES);
    for (name, text) in palettes {
        check(name, text.as_str().unwrap());
    }
}

fn wash(ground: Color, ink: Hsla, alpha: f32) -> Color {
    ground.mix(color(ink), f64::from(alpha)).quantized()
}

#[test]
fn stock_link_and_program_names_clear_the_captions_on_every_resting_ground() {
    stock(|name, text| {
        let theme = Theme::from_text(text);
        let planes = [theme.background, theme.surface].map(|plane| color(plane).quantized());
        let rows = planes.map(|plane| wash(plane, theme.foreground, ROW_FOCUS));
        let grounds = [planes, rows].concat();
        for (role, ink) in [("symlink", theme.symlink), ("executable", theme.executable)] {
            let got = contrast_on(color(ink).quantized(), &grounds);
            assert!(got >= SEMANTIC_NAME_RATIO, "{name} {role}: {got:.3}");
        }
    });
}

#[test]
fn stock_cursor_names_are_never_weaker_than_the_rest_of_their_row() {
    stock(|name, text| {
        let theme = Theme::from_text(text);
        for plane in [theme.background, theme.surface] {
            let row = wash(color(plane).quantized(), theme.foreground, CURSOR);
            let [bright, primary] = [theme.foreground_bright, theme.foreground]
                .map(|ink| ratio(color(ink).quantized(), row));
            assert!(bright >= TEXT, "{name}: cursor name {bright:.3}");
            assert!(primary >= TEXT, "{name}: cursor date {primary:.3}");
            assert!(bright >= primary, "{name}: {bright:.3} < {primary:.3}");
        }
    });
}

#[test]
fn stock_glass_names_keep_the_same_order() {
    stock(|name, text| {
        let parts = Core::resolve(text, "", "", None, "monospace").colors;
        let glass = Inputs::resolve(text, "", "", false, true);
        let material = Material::from_colors(&parts, true);
        let inks = glass.chrome_inks.expect("automatic glass recipe");
        let [primary, bright, muted, symlink, executable] =
            [0, 1, 2, 8, 9].map(|at| color(inks[at]).quantized());
        let rest = |ink| material.worst(ink, glass.wanted_alpha);
        let alpha = f64::from(glass.wanted_alpha) / 255.;
        let on_wash = |ink: Color, wash: Color| {
            [parts.background, parts.surface]
                .into_iter()
                .flat_map(|plane| {
                    material.backdrops().map(|backdrop| {
                        let floor = plane.alpha(alpha).over(backdrop).quantized();
                        ratio(ink, wash.over(floor).quantized())
                    })
                })
                .fold(f64::INFINITY, f64::min)
        };
        for (role, ink) in [("symlink", symlink), ("executable", executable)] {
            let got = rest(ink);
            assert!(got >= 5.55, "{name} glass {role}: {got:.3}");
            assert!(got >= rest(muted), "{name} glass {role} is below a caption");
            let hovered = on_wash(ink, parts.foreground.alpha(f64::from(ROW_FOCUS)));
            assert!(hovered >= TEXT, "{name} glass {role} row: {hovered:.3}");
        }
        let cursor = parts.foreground.alpha(f64::from(CURSOR));
        let [name_ink, date] = [bright, primary].map(|ink| on_wash(ink, cursor));
        assert!(name_ink >= TEXT, "{name} glass cursor name {name_ink:.3}");
        assert!(name_ink >= date, "{name} glass {name_ink:.3} < {date:.3}");
        println!(
            "NAMES {name} fg={} bright={} muted={} link={} exe={} raw={}/{}",
            primary.hex(),
            bright.hex(),
            muted.hex(),
            symlink.hex(),
            executable.hex(),
            parts.opaqueSymlink.hex(),
            parts.opaqueExecutable.hex()
        );
    });
}
