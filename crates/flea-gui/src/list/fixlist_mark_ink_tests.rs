//! Dual rests unselected icons and keeps every selected icon legible in both panes.
use super::{element::Shown, ListView, Palette, RowState, RowStates};
use crate::palette::{color, RowIcons, Theme};
use flea::theme::ratio;

const LATTE: &str = "background='#eff1f5'\nforeground='#4c4f69'\naccent='#1e66f5'\ndark_background='#e3e4e8'\nmuted='#acb0be'";
const SUNSET: &str = "background='#1c120d'\nforeground='#c6b395'\naccent='#d28a41'\ndark_background='#150d0a'\nmuted='#68544b'";

fn shown(state: RowState) -> Shown {
    Shown {
        index: 0,
        view: 0,
        prepared: None,
        clip: None,
        state,
        bold_match: false,
        picture: None,
        plugin_icon: None,
        emblems: [None, None],
        painted_mark: Default::default(),
    }
}

fn pane(current: bool) -> RowStates {
    RowStates {
        focused: current,
        other_pane: !current,
        ..RowStates::default()
    }
}

fn mark_ink(row: &Shown, view: &ListView, palette: Palette, states: &RowStates) -> gpui::Hsla {
    let wash = row.state.wash(&palette, states.focused);
    super::picker::mark_ink(
        row,
        view,
        palette,
        states,
        &mut RowIcons::new(palette.background, palette.background),
        wash,
    )
}

#[test]
fn fixlist_crcmpo1_f3_f4_dual_marks_rest_in_the_muted_frame() {
    let rest = RowState::default();
    let cursor = RowState {
        cursor: true,
        ..RowState::default()
    };
    let marked = RowState {
        selected: true,
        ..RowState::default()
    };
    let hovered = RowState {
        hovered: true,
        hover_lit: true,
        ..RowState::default()
    };
    let target = RowState {
        drop_target: true,
        ..RowState::default()
    };
    for (name, text) in [("catppuccin-latte", LATTE), ("sunset", SUNSET)] {
        let palette = Palette::inherited(&gpui::TextStyle::default(), Theme::from_text(text));
        assert_ne!(
            palette.muted_frame, palette.metadata_frame,
            "{name}: the fixture needs two inks"
        );
        let dual = ListView {
            dual: true,
            ..ListView::default()
        };
        // F3: a rest row in either pane draws the muted frame, below the divider's weight.
        for current in [true, false] {
            assert_eq!(
                mark_ink(&shown(rest), &dual, palette, &pane(current)),
                palette.muted_frame,
                "{name}: rest {current}"
            );
            assert_eq!(
                mark_ink(&shown(marked), &dual, palette, &pane(current)),
                palette.selection.icon,
                "{name}: marked {current}"
            );
            for state in [hovered, target, cursor] {
                let wash = state.wash(&palette, current).unwrap();
                let ground = color(wash).over(color(palette.background)).quantized();
                let mut row = shown(state);
                for cut in [false, true] {
                    row.clip = cut.then_some(crate::row::marks::ClipMark::Cut);
                    let ink = mark_ink(&row, &dual, palette, &pane(current));
                    let contrast = ratio(color(ink).over(ground).quantized(), ground);
                    assert!(
                        contrast >= 3.,
                        "{name} {state:?} {current} {cut}: {contrast}"
                    );
                    if !cut && (!state.cursor || !current) {
                        assert_ne!(ink, palette.foreground, "keep the inactive icon quiet");
                    }
                }
            }
        }
        // Check the painted inactive mark on the grey cursor.
        let other = color(cursor.wash(&palette, false).unwrap()).over(color(palette.background));
        assert!(
            ratio(
                color(mark_ink(&shown(cursor), &dual, palette, &pane(false))),
                other
            ) >= 3.,
            "{name}"
        );
        assert_eq!(
            mark_ink(&shown(cursor), &dual, palette, &pane(true)),
            palette.foreground,
            "{name}: current pane cursor"
        );
        // The pane side decides, never the keyboard: a menu borrowing the current pane's keyboard keeps its cursor lifted.
        let behind_menu = RowStates {
            focused: false,
            ..RowStates::default()
        };
        assert_eq!(
            mark_ink(&shown(cursor), &dual, palette, &behind_menu),
            palette.foreground,
            "{name}: current pane cursor behind a menu"
        );
        // A single pane keeps Row.qml's metadata frame at rest and the foreground on a lifted row.
        let single = ListView::default();
        assert_eq!(
            mark_ink(&shown(rest), &single, palette, &pane(true)),
            palette.metadata_frame,
            "{name}: single rest"
        );
        assert_eq!(
            mark_ink(&shown(cursor), &single, palette, &pane(false)),
            palette.foreground,
            "{name}: single cursor"
        );
    }
}

// A chooser's selected row keeps its selection icon marks, cut or not, never the picker-less foreground.
#[test]
fn picker_selected_row_marks_draw_the_selection_file_icon() {
    use crate::row::marks::ClipMark;

    let mut palette = Palette::inherited(&gpui::TextStyle::default(), Theme::from_text(LATTE));
    let sunset = Theme::from_text(SUNSET);
    let icon = sunset.accent;
    let cut_icon = sunset.foreground;
    palette.selection.icon = icon;
    palette.selection.cut_icon = cut_icon;
    assert_ne!(icon, cut_icon);
    assert_ne!(palette.foreground, icon);
    assert_ne!(palette.metadata_frame, icon);
    let view = ListView {
        picker: Some(true),
        ..ListView::default()
    };
    let marked = RowState {
        selected: true,
        ..RowState::default()
    };
    assert_eq!(
        mark_ink(&shown(marked), &view, palette, &pane(true)),
        icon,
        "a selected picker row keeps the selection icon"
    );
    let mut cut = shown(marked);
    cut.clip = Some(ClipMark::Cut);
    assert_eq!(
        mark_ink(&cut, &view, palette, &pane(true)),
        cut_icon,
        "a selected cut picker row keeps the cut selection icon"
    );
}
