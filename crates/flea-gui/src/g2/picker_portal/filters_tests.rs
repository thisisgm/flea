//! The filter card's upward anchor uses the card height at the live text size, not the base size.
use super::card_height;
use flea::ui_logic_context_menus::{fit, Entry, Text};
use gpui::{px, size, TestAppContext};

#[test]
fn filter_card_height_follows_the_text_size() {
    let rows = |count: usize| {
        (0..count)
            .map(|index| {
                Entry::leaf(
                    format!("chip:{index}"),
                    Text::Data(format!("Filter {index}")),
                )
            })
            .collect::<Vec<_>>()
    };
    let base = (fit::ROW * 3 + 2 * fit::PAD) as f32;
    assert_eq!(
        card_height(3, 14.),
        base,
        "the base size keeps the old anchor"
    );
    for body in [11., 14., 18., 24.] {
        let metrics = fit::Metrics::at(body);
        let fitted = (metrics.content_height(&rows(4)) + 2 * metrics.pad) as f32;
        assert_eq!(card_height(4, body), fitted, "body {body}");
    }
    assert!(
        card_height(3, 18.) > base,
        "a larger text size lifts the card higher"
    );
}

#[gpui::test]
fn opened_filter_card_frame_matches_card_height_at_body_18(cx: &mut TestAppContext) {
    use super::super::tests::fixture::locale;
    use crate::g2::picker_listing::chrome::ChipMenu;
    use crate::list::Typeface;
    use flea::ui_logic_picker_listing::request::Chip;
    let catalog = (*locale().catalog).clone();
    let face = Typeface {
        body: px(18.),
        ..Typeface::omarchy_default()
    };
    let (menu, mut cx) =
        cx.add_window_view(move |_, _| ChipMenu::new(catalog.clone(), face.clone()));
    cx.simulate_resize(size(px(1100.), px(700.)));
    let chips = vec![
        Chip {
            label: "Images".into(),
            index: 0,
        },
        Chip {
            label: "Text files".into(),
            index: 1,
        },
        Chip {
            label: "Documents".into(),
            index: 2,
        },
        Chip {
            label: "All files".into(),
            index: -1,
        },
    ];
    menu.update_in(&mut cx, |menu, window, cx| {
        menu.open(&chips, (40., 40.), window);
        cx.notify();
    });
    cx.run_until_parked();
    menu.update(&mut cx, |menu, _| {
        let frame = menu.card_frame().expect("the card opened");
        assert_eq!(
            frame.h,
            card_height(4, 18.),
            "the drawn card matches the upward anchor height"
        );
    });
}
