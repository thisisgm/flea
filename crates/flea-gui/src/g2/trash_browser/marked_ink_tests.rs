//! A marked Trash row off the cursor reads in the theme's selection ink on its selection plate.
use super::board::Board;
use super::ink::Ink;
use super::list::{Line, ListPaint};
use crate::list::Palette;
use crate::palette::{color, Theme, SELECTION_CONTRAST_TARGET};
use crate::row::marks::Mark;
use flea::theme::ratio;
use gpui::{px, Hsla, TestAppContext};

// A dark theme with a light selection pair: plain foreground on that plate reads at about 1.67:1.
pub(crate) const LIGHT_PLATE: &str = "background = \"#1a1b26\"\nforeground = \"#a9b1d6\"\naccent = \"#7aa2f7\"\nselection_background = \"#f5e0dc\"\nselection_foreground = \"#1e1e2e\"\n";

fn hex(ink: Hsla) -> String {
    color(ink).alpha(1.).quantized().hex()
}

fn on_plate(ink: Hsla, plate: Hsla) -> f64 {
    let plate = color(plate).alpha(1.).quantized();
    ratio(color(ink).over(plate).quantized(), plate)
}

fn line(name: &str, marked: bool) -> Line {
    Line {
        name: name.into(),
        location: "/fx/v/work".into(),
        deleted: "Yesterday".into(),
        mark: Mark::File,
        marked,
        thumb: None,
    }
}

#[gpui::test]
fn a_marked_trash_row_reads_in_the_selection_ink(cx: &mut TestAppContext) {
    let theme = Theme::from_text(LIGHT_PLATE);
    let palette = Palette::inherited(&gpui::TextStyle::default(), theme);
    let ink = Ink::from_palette(&palette, theme.chrome(), px(8.));
    let mut paint = ListPaint::new(gpui::font("Sans"), Board::default(), ink);
    paint.lines = vec![
        line("a.txt", true),
        line("b.txt", true),
        line("c.txt", false),
    ];
    paint.total = paint.lines.len();
    let mut window = cx.add_empty_window();
    let selection = window.update(|window, cx| {
        cx.set_global(theme);
        ink.selection.for_window(ink.background, window, cx)
    });
    assert!(
        !paint.marked_plate_at(0),
        "the cursor's rung is not the plate"
    );
    assert!(paint.marked_plate_at(1));
    let marked = paint.row_inks(1, &selection, ink.foreground);
    let plate = marked.ground.expect("a marked row draws its plate");
    assert_eq!(hex(plate), "#f5e0dc");
    assert_eq!(hex(marked.text), "#1e1e2e");
    assert_eq!(hex(marked.icon), "#1e1e2e");
    for (role, ink) in [("text", marked.text), ("icon", marked.icon)] {
        let read = on_plate(ink, plate);
        assert!(read >= SELECTION_CONTRAST_TARGET, "{role} {read}");
    }
    assert!(
        on_plate(ink.foreground, plate) < 2.,
        "the plain foreground is the defect"
    );
    let plain = paint.row_inks(2, &selection, ink.foreground);
    assert_eq!((plain.ground, plain.text), (None, ink.foreground));
    paint.cursor = 1;
    paint.edge = false;
    paint.away = true;
    assert!(
        !paint.marked_plate_at(1),
        "the away cursor keeps its grey ground"
    );
    assert_eq!(
        paint.row_inks(1, &selection, ink.foreground).text,
        ink.foreground
    );
}

#[test]
fn trash_shades_only_the_hidden_names_without_a_row_wash() {
    let theme = Theme::from_text(LIGHT_PLATE);
    let palette = Palette::inherited(&gpui::TextStyle::default(), theme);
    let ink = Ink::from_palette(&palette, theme.chrome(), px(8.));
    let mut paint = ListPaint::new(gpui::font("Sans"), Board::default(), ink);
    paint.lines = vec![
        line(".marked", true),
        line(".quiet", false),
        line("plain", false),
    ];
    paint.total = paint.lines.len();
    let text = ink.foreground;
    let hidden = crate::palette::hidden_name_ink(ink.muted, ink.background);
    assert_eq!(paint.name_ink(0, text, hidden), text);
    assert_eq!(paint.name_ink(1, text, hidden), hidden);
    assert_eq!(paint.name_ink(2, text, hidden), text);
}
