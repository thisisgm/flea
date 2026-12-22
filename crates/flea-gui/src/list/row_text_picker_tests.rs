use super::*;
use crate::list::{
    bench::{english, fixture},
    columns::Cell,
};
use std::rc::Rc;

#[test]
fn picker_prepares_localized_day_or_full_stamp() {
    let mut words = format::Words::from_catalog(&english());
    words.locale.zero_digit = '\u{06f0}';
    let mut view = ListView {
        words: Rc::new(words),
        picker: Some(false),
        ..ListView::default()
    };
    let facts = fixture("uniform").swap_remove(0);
    let stamp = format::date_text(facts.mtime, &view.words);
    let layout = Layout {
        cells: [Some(Cell::default()); 5],
        ..Layout::default()
    };
    let shaping = Shaping {
        cells: [20; 5],
        ..Shaping::default()
    };
    let blank = Arc::new(LineLayout::default());
    for (show, expected) in [
        (false, stamp.split_once(' ').unwrap().0),
        (true, stamp.as_str()),
    ] {
        view.picker_modified_time = show;
        let mut captions = Vec::new();
        let actual = prepare_with(
            &facts,
            Extra::default(),
            &PrepareEnv {
                shaping: &shaping,
                view: &view,
                layout: &layout,
                blank: &blank,
            },
            |_, _| Arc::clone(&blank),
            &mut |value| {
                captions.push(value.to_owned());
                Arc::clone(&blank)
            },
        );
        assert_eq!(actual.date_text, expected);
        assert_eq!(actual.date_text.chars().count(), if show { 16 } else { 10 });
        assert_eq!(captions[1], expected);
    }
}
