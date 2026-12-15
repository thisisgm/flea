//! The preview toggle's own marks: crisp evenodd frames at the default and the Omarchy sizes.
use super::{own_svg, MARK};

// Theme.chromeMarkSize at Omarchy's default text size 12.
const OMARCHY_MARK: f32 = 14.;

#[test]
fn preview_marks_are_distinct_evenodd_frames_at_both_sizes() {
    let eye = crate::g2::settings_pages::glyphs::svg("eye").map(|(key, _)| key);
    for side in [MARK, OMARCHY_MARK] {
        let off = own_svg("preview-off", side).expect("the closed preview mark");
        let on = own_svg("preview-on", side).expect("the open preview mark");
        for (key, data) in [&off, &on] {
            let text = std::str::from_utf8(data).expect("the mark is text");
            assert!(text.starts_with("<svg "), "{key}");
            assert!(text.contains(r#"fill-rule="evenodd""#), "{key}");
            assert!(text.contains(r#"fill="currentColor""#), "{key}");
            assert_ne!(key.as_ref(), "flea-st1:eye");
            assert_ne!(Some(key), eye.as_ref());
        }
        assert_ne!(off.0, on.0, "the two states draw under their own keys");
        assert_ne!(off.1, on.1, "the two states draw different marks");
    }
    let default_box = r#"viewBox="0 0 16 16""#;
    let omarchy_box = r#"viewBox="0 0 24 24""#;
    for name in ["preview-off", "preview-on"] {
        let default = own_svg(name, MARK).expect("the default mark");
        let omarchy = own_svg(name, OMARCHY_MARK).expect("the Omarchy mark");
        assert!(std::str::from_utf8(default.1)
            .unwrap()
            .contains(default_box));
        assert!(std::str::from_utf8(omarchy.1)
            .unwrap()
            .contains(omarchy_box));
        assert_ne!(default.0, omarchy.0);
    }
}
