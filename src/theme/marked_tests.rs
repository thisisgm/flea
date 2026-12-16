use super::*;

fn c(hex: &str) -> Color {
    Color::parse(hex).expect("test colour")
}

fn theme(colors: &str, shell: &str) -> Theme {
    Theme::resolve(colors, shell, "", None, "monospace")
}

const NIGHT: &str = "background = \"#1a1b26\"\nforeground = \"#a9b1d6\"\naccent = \"#7aa2f7\"\n";
const GREY: &str = "background = \"#101010\"\nforeground = \"#d0d0d0\"\naccent = \"#8d8d8d\"\n";

#[test]
fn marked_default_chromatic_theme_takes_an_accent_wash() {
    let t = theme(NIGHT, "");
    let marked = t.marked(c("#7aa2f7"));
    assert_eq!(marked.fill.hex(), c("#7aa2f7").hex());
    assert!(marked.fill.a > 0.18 && marked.fill.a <= MARKED_ACCENT_ALPHA);
    assert_ne!(marked.fill, c("#a9b1d6").alpha(MARKED_FOREGROUND_ALPHA));
    assert_eq!(marked.ink, None);
}

#[test]
fn marked_monochrome_theme_keeps_the_foreground_wash() {
    let t = theme(GREY, "");
    let marked = t.marked(c("#8d8d8d"));
    assert_eq!(marked.fill, c("#d0d0d0").alpha(MARKED_FOREGROUND_ALPHA));
}

#[test]
fn marked_palette_selection_pair_sets_plate_and_ink() {
    let colors =
        format!("{NIGHT}selection_background = \"#f5e0dc\"\nselection_foreground = \"#1e1e2e\"\n");
    let marked = theme(&colors, "").marked(c("#7aa2f7"));
    assert_eq!(marked.fill, c("#f5e0dc"));
    assert_eq!(marked.ink, Some(c("#1e1e2e")));
}

#[test]
fn marked_palette_plate_drops_an_unreadable_selection_ink() {
    let colors =
        format!("{NIGHT}selection_background = \"#33467c\"\nselection_foreground = \"#2a2e40\"\n");
    let marked = theme(&colors, "").marked(c("#7aa2f7"));
    assert_eq!(marked.fill.hex(), c("#33467c").hex());
    assert_eq!(marked.ink, None);
}

fn palette_plate(selection: &str) -> (Marked, f64) {
    let colors = format!("{NIGHT}selection_background = \"{selection}\"\n");
    let marked = theme(&colors, "").marked(c("#7aa2f7"));
    let plate = marked.fill.over(c("#1a1b26")).quantized();
    (marked, ratio(c("#a9b1d6"), plate))
}

#[test]
fn marked_palette_plate_thins_until_the_foreground_reads() {
    let (marked, contrast) = palette_plate("#3d59a1");
    assert_eq!(marked.fill.hex(), c("#3d59a1").hex());
    let alpha = marked.fill.a;
    assert!((alpha - 0.65).abs() < 1e-9, "alpha {alpha}");
    assert!(alpha > f64::from(PALETTE_FLOOR) / PERCENT_SCALE);
    assert!(contrast >= NAME_CONTRAST, "contrast {contrast}");
}

#[test]
fn marked_palette_plate_stops_thinning_at_the_floor() {
    let (marked, contrast) = palette_plate("#c0caf5");
    assert_eq!(marked.fill.hex(), c("#c0caf5").hex());
    assert_eq!(marked.fill.a, f64::from(PALETTE_FLOOR) / PERCENT_SCALE);
    assert!(contrast < NAME_CONTRAST, "contrast {contrast}");
}

#[test]
fn marked_shell_controls_override_the_palette_and_the_accent() {
    let colors = format!("{NIGHT}selection_background = \"#f5e0dc\"\n");
    let shell = "[controls]\nselection-color = \"#ff0000\"\nselection-fill-alpha = 0.2\n";
    let t = theme(&colors, shell);
    assert!(t.shell_sets_selection());
    let marked = t.marked(c("#7aa2f7"));
    assert_eq!(marked.fill, t.fills["markedPlate"]);
    assert_eq!(marked.fill.hex(), c("#ff0000").hex());
    assert_eq!(marked.ink, None);
}

#[test]
fn marked_shell_alpha_alone_counts_as_an_override() {
    let t = theme(NIGHT, "[style]\nselection-fill-alpha = 0.25\n");
    assert!(t.shell_sets_selection());
    let marked = t.marked(c("#7aa2f7"));
    assert_eq!(marked.fill, t.fills["markedPlate"]);
    assert!(!theme(NIGHT, "[controls]\nselected-color = accent\n").shell_sets_selection());
}
