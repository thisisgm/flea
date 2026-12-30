//! A selected contents block reads in the theme's selection ink on its selection plate.
use super::*;
use crate::g2::trash_browser::marked_ink_tests::LIGHT_PLATE;
use crate::palette::{color, Theme, SELECTION_CONTRAST_TARGET};
use flea::theme::ratio;
use gpui::TestAppContext;

#[gpui::test]
fn a_selected_block_reads_in_the_selection_ink(cx: &mut TestAppContext) {
    let theme = Theme::from_text(LIGHT_PLATE);
    let list = crate::list::Palette::inherited(&gpui::TextStyle::default(), theme);
    let palette = Palette::from_list(&list);
    let mut window = cx.add_empty_window();
    let selection = window.update(|window, cx| {
        cx.set_global(theme);
        palette
            .selected(0.2)
            .for_window(palette.background, window, cx)
    });
    let plate = color(selection.fill).alpha(1.).quantized();
    assert_eq!(plate.hex(), "#f5e0dc");
    for (role, ink) in [("text", selection.ink), ("icon", selection.icon)] {
        assert_eq!(color(ink).alpha(1.).quantized().hex(), "#1e1e2e", "{role}");
        let read = ratio(color(ink).over(plate).quantized(), plate);
        assert!(read >= SELECTION_CONTRAST_TARGET, "{role} {read}");
    }
}

#[test]
fn contents_name_ink_shades_dotfiles_and_rule_hidden_rows_at_rest() {
    let theme = Theme::default();
    let list = crate::list::Palette::inherited(&gpui::TextStyle::default(), theme);
    let palette = Palette::from_list(&list);
    let ink = palette.foreground;
    let hidden = crate::palette::hidden_name_ink(palette.muted, palette.background);
    for (name, rule_hidden, at_rest) in [
        (".env", false, hidden),
        ("secrets.txt", true, hidden),
        ("notes.txt", false, ink),
    ] {
        let row = flea::protocol::RowFacts {
            name: name.into(),
            rule_hidden,
            ..Default::default()
        };
        assert_eq!(palette.name_ink(Some(&row), false, ink, hidden), at_rest);
        assert_eq!(palette.name_ink(Some(&row), true, ink, hidden), ink);
    }
}
