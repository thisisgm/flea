//! The filter card's upward anchor uses the card height at the live text size, not the base size.
use super::card_height;
use flea::ui_logic_context_menus::{fit, Entry, Text};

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
