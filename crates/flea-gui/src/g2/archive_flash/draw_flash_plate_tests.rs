//! The chosen drive off the cursor reads in the theme's selection ink on its selection plate.
use super::*;
use crate::g2::trash_browser::marked_ink_tests::LIGHT_PLATE;
use crate::palette::{color, Theme, SELECTION_CONTRAST_TARGET};
use flea::theme::ratio;
use gpui::TestAppContext;

fn hex(ink: Hsla) -> String {
    color(ink).alpha(1.).quantized().hex()
}

fn on_plate(ink: Hsla, plate: Hsla) -> f64 {
    let plate = color(plate).alpha(1.).quantized();
    ratio(color(ink).over(plate).quantized(), plate)
}

fn drive(cursor: bool, selected: bool, dimmed: bool) -> DriveRow {
    DriveRow {
        name: "128GB".into(),
        detail: "General USB Flash Disk".into(),
        size: "124.6 GB".into(),
        cursor,
        selected,
        dimmed,
        hint: String::new(),
    }
}

#[gpui::test]
fn the_chosen_drive_reads_in_the_selection_ink(cx: &mut TestAppContext) {
    let theme = Theme::from_text(LIGHT_PLATE);
    let palette = Palette::inherited(&gpui::TextStyle::default(), theme);
    let t = Tokens::of(&palette);
    let mut window = cx.add_empty_window();
    let selection = window.update(|window, cx| {
        cx.set_global(theme);
        palette.selection.for_window(t.surface, window, cx)
    });
    let ink = RowInk::of(&palette, theme.chrome(), selection);
    for dimmed in [false, true] {
        let inks = ink.drive(&t, &drive(false, true, dimmed));
        let plate = inks.plate.expect("the chosen drive draws its plate");
        assert_eq!(hex(plate), "#f5e0dc");
        let roles = [
            ("name", inks.name),
            ("mark", inks.mark),
            ("model", inks.model),
            ("size", inks.size),
        ];
        for (role, ink) in roles {
            assert_eq!(hex(ink), "#1e1e2e", "{role} dimmed={dimmed}");
            let read = on_plate(ink, plate);
            assert!(read >= SELECTION_CONTRAST_TARGET, "{role} {read}");
        }
        assert!(
            on_plate(t.fg, plate) < 2.,
            "the plain foreground is the defect"
        );
    }
    let cursor = ink.drive(&t, &drive(true, true, false));
    assert_eq!((cursor.plate, cursor.name, cursor.size), (None, t.fg, t.fg));
    let other = ink.drive(&t, &drive(false, false, true));
    assert_eq!(
        (other.plate, other.mark, other.model),
        (None, t.muted_frame, ink.caption)
    );
}
