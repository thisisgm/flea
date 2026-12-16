use super::Ink;
use crate::list::Palette;
use crate::palette::Theme;
use gpui::TextStyle;

#[test]
fn tile_ink_takes_the_style_ground_and_the_style_colour() {
    let theme = Theme::default();
    // A style with its own background and its own colour: the tile draws that ground and that colour, never the theme's.
    let background = theme.foreground.opacity(0.5);
    let colour = theme.background;
    let style = TextStyle {
        color: colour,
        background_color: Some(background),
        ..Default::default()
    };
    let ink = Ink::inherited(&style, theme);
    assert_eq!(
        ink.background, background,
        "the tile ground is the style background"
    );
    assert_eq!(ink.foreground, colour, "the tile text is the style colour");
    assert_eq!(
        ink.accent, theme.accent,
        "the tile accent is the theme role"
    );
    assert_eq!(
        ink.accent_frame, theme.accent_frame,
        "the tile accent frame is the theme role"
    );
    assert_eq!(
        ink.muted_frame,
        crate::palette::Roles::for_inherited(background, colour, theme.urgent).muted_frame,
        "the tile muted frame follows the inherited ground contrast lift"
    );
    let list = Palette::inherited(&style, theme);
    assert_eq!(
        (
            ink.background,
            ink.foreground,
            ink.muted_frame,
            ink.accent,
            ink.accent_frame
        ),
        (
            list.background,
            list.foreground,
            list.muted_frame,
            list.accent,
            list.accent_frame
        ),
        "the tile ink reads the list palette role for role"
    );
}

#[test]
fn tile_ink_falls_back_to_the_theme_without_a_style_ground() {
    let theme = Theme::default();
    // A style with its own colour but no background: the theme sets the ground and the ink, the style colour unused.
    let style = TextStyle {
        color: theme.foreground.opacity(0.5),
        ..Default::default()
    };
    let ink = Ink::inherited(&style, theme);
    assert_eq!(
        ink.background, theme.background,
        "the tile ground is the theme background"
    );
    assert_eq!(
        ink.foreground, theme.foreground,
        "the tile text is the theme foreground"
    );
    assert_eq!(
        ink.accent, theme.foreground,
        "the tile accent is the theme foreground"
    );
    assert_eq!(
        ink.accent_frame, theme.foreground,
        "the tile accent frame is the theme foreground"
    );
    assert_eq!(
        ink.muted_frame, theme.muted_frame,
        "the tile muted frame is the theme's muted frame role"
    );
}

// A chooser lends its selection plate; a selected tile still takes the lifted selection icon.
#[gpui::test]
fn selected_grid_tile_under_a_lent_picker_plate_draws_the_selection_icon(
    cx: &mut gpui::TestAppContext,
) {
    use super::super::{
        element::{Decor, GridElement, GridState, Overlay, Plain},
        geometry::Metrics,
        FocusFacts, GridView,
    };
    use crate::list::bench::held;
    use gpui::{div, prelude::*, Context, IntoElement, Render, Window};
    use std::cell::RefCell;
    use std::rc::Rc;

    struct SelectedTile {
        fill: gpui::Hsla,
    }
    impl FocusFacts for SelectedTile {
        fn cursor(&self) -> usize {
            0
        }
        fn selected(&self, row: usize) -> bool {
            row == 1
        }
        fn selection_fill(&self) -> Option<gpui::Hsla> {
            Some(self.fill)
        }
    }
    struct Host {
        held: Rc<crate::pane::Held>,
        state: Rc<RefCell<GridState>>,
        fill: gpui::Hsla,
    }
    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(GridElement::new(
                Rc::clone(&self.held),
                None,
                GridView::new(Metrics::board(), (400., 300.)),
                Rc::new(SelectedTile { fill: self.fill }),
                Rc::new(Plain) as Rc<dyn Decor>,
                Overlay::default(),
                Rc::clone(&self.state),
            ))
        }
    }
    let theme = Theme::from_text("background='#1a1b26'\nforeground='#a9b1d6'\naccent='#7aa2f7'");
    cx.update(|cx| cx.set_global(theme));
    let fill = theme.accent.opacity(0.3);
    let state = Rc::new(RefCell::new(GridState::new(gpui::font("JetBrains Mono"))));
    let held = held(vec![
        flea::protocol::RowFacts {
            name: "folder".into(),
            icon: "folder".into(),
            dir: true,
            ..Default::default()
        },
        flea::protocol::RowFacts {
            name: "note.txt".into(),
            icon: "text-plain".into(),
            ..Default::default()
        },
    ]);
    let handle = cx.add_window(|_, _| Host {
        held,
        state: Rc::clone(&state),
        fill,
    });
    cx.update_window(handle.into(), |_, window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    })
    .expect("the grid test window");
    let state = state.borrow();
    let ink = state.ink.expect("the frame recorded its ink");
    let selected = state
        .language_marks()
        .find(|mark| mark.index == 1)
        .expect("the selected tile painted its mark");
    assert_eq!(
        selected.ink, ink.selection.icon,
        "a selected tile under a picker plate takes the lifted selection icon"
    );
    assert_ne!(
        ink.selection.icon, ink.foreground,
        "the fixture needs a lifted selection icon"
    );
}
