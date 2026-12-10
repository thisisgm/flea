use super::colours_text;
use crate::desktop_theme::{self, Desktop};
use proptest::prelude::*;

proptest! {
    #![proptest_config(crate::proptest_support::proptest_config())]

    #[test]
    fn palette_and_theme_inputs_are_panic_free(
        input in proptest::collection::vec(any::<char>(), 0..192),
    ) {
        let text: String = input.into_iter().collect();
        let css = format!("@define-color window_bg_color {text}; /* {text} */");
        let ini = format!("[Colors:Window]\nBackgroundNormal={text}\n[Settings]\ngtk-application-prefer-dark-theme={text}");
        let _ = colours_text(&[&text, &css]);
        let _ = desktop_theme::resolve(None, false, &Desktop {
            kde: &ini,
            gtk4: [&css, &text, ""],
            settings: [&ini, ""],
            kde_first: true,
            ..Desktop::default()
        }, None);
    }
}
