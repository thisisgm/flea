use super::*;
use crate::palette::{color, Theme};
use flea::theme::{ratio, Color};
use gpui::{TestAppContext, WindowBackgroundAppearance};

fn composite(selected: crate::palette::Selection, ground: Hsla) -> (Color, Color) {
    let ground = color(ground).quantized();
    let plate = color(selected.fill).over(ground).quantized();
    (plate, color(selected.ink).quantized())
}

#[gpui::test]
fn custom_selection_plates_paint_in_all_views(cx: &mut TestAppContext) {
    let pair = Theme::from_text(
        "background='#1a1b26'\nforeground='#a9b1d6'\naccent='#7aa2f7'\nselection_background='#f5e0dc'\nselection_foreground='#1e1e2e'",
    );
    let shell_text = "background='#1a1b26'\nforeground='#a9b1d6'\naccent='#7aa2f7'";
    let red = Theme::from_text(shell_text).with_shell_marks(
        shell_text,
        "",
        "[controls]\nselection-color = \"#ff0000\"\nselection-fill-alpha = 0.2\n",
    );
    let invisible =
        Theme::from_text("background='#101010'\nforeground='#ffffff'\naccent='#101010'");
    let cases = [
        ("selection pair", pair, Some("#f5e0dc")),
        ("shell selection", red, Some("#ff0000")),
        ("indistinguishable accent", invisible, None),
    ];
    for (label, theme, expected) in cases {
        cx.update(|cx| cx.set_global(theme));
        for view in [View::List, View::Columns, View::Grid] {
            let handle = cx.open_window(size(px(WIDTH), px(HEIGHT)), |_, _| Rows::new(view));
            for cursor in [0, MARKED] {
                handle
                    .update(cx, |rows, _, _| rows.cursor = cursor)
                    .unwrap();
                let (selected, painted) = cx
                    .update_window(handle.into(), |_, window, cx| {
                        glass::mount(window, WindowBackgroundAppearance::Opaque, cx);
                        window.refresh();
                        window.draw(cx).clear(cx);
                        let selected = selection(theme, window, cx);
                        let painted = window
                            .painted_quads()
                            .iter()
                            .filter_map(|quad| quad.background.as_solid())
                            .collect::<Vec<_>>();
                        (selected, painted)
                    })
                    .unwrap();
                assert!(selected.custom, "{label} {view:?}");
                if let Some(expected) = expected {
                    assert_eq!(
                        color(selected.fill).hex(),
                        expected,
                        "{label} {view:?} cursor {cursor} fill"
                    );
                }
                assert!(
                    painted.contains(&selected.fill),
                    "{label} {view:?} cursor {cursor} painted {:?}",
                    selected.fill
                );
                let ground = theme.background;
                let (plate, ink) = composite(selected, ground);
                assert_ne!(plate, color(ground).quantized(), "{label} disappeared");
                let contrast = ratio(ink.over(plate).quantized(), plate);
                assert!(
                    contrast >= crate::palette::NAME_CONTRAST,
                    "{label} {contrast}"
                );
                for glyph in [selected.icon, selected.cut_icon] {
                    let contrast = ratio(color(glyph).over(plate).quantized(), plate);
                    assert!(contrast >= 3., "{label} {view:?} icon {contrast}");
                }
            }
            handle
                .update(cx, |_, window, _| window.remove_window())
                .unwrap();
        }
    }
}
