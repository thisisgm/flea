//! Boundary joiner stripping and Unicode Default_Ignorable_Code_Point coverage for hidden drives.
use super::super::rows::{Kind, Row};
use super::super::test_support::say;
use super::*;
use crate::jsondoc::parse;

#[test]
fn boundary_joiners_and_default_ignorable_scalars_fold_and_fallback_cleanly() {
    let state_text = concat!(
        r#"{"places":{"hiddenDevices":["#,
        r#"{"id":"uuid:11110001","label":"WorkSSD"},"#,
        r#"{"id":"uuid:11110002","label":"WorkSSD\u200d"},"#,
        r#"{"id":"uuid:11110003","label":"WorkSSD\u200c"},"#,
        r#"{"id":"uuid:11110004","label":"WorkSSD\u00a0\u200d"},"#,
        r#"{"id":"uuid:11110005","label":"\u200dWorkSSD"},"#,
        r#"{"id":"uuid:22220001","label":"\u206a"},"#,
        r#"{"id":"uuid:22220002","label":"\udb40\udd00"},"#,
        r#"{"id":"uuid:33330001","label":"A\u200dB"},"#,
        r#"{"id":"uuid:33330002","label":"A\u200cB"},"#,
        r#"{"id":"uuid:33330003","label":"AB"}"#,
        r#"]}}"#,
    );
    let data = parse(state_text).unwrap();
    let hidden: Vec<Row> = places_rows(&State::new(&data))
        .into_iter()
        .filter(|r| r.kind == Kind::HiddenDevice)
        .collect();
    assert_eq!(hidden.len(), 10);

    for (idx, lbl, cap) in [
        (0, "WorkSSD", "11110001"),
        (1, "WorkSSD\u{200d}", "11110002"),
        (2, "WorkSSD\u{200c}", "11110003"),
        (3, "WorkSSD\u{00a0}\u{200d}", "11110004"),
        (4, "\u{200d}WorkSSD", "11110005"),
    ] {
        assert_eq!(
            (say(&hidden[idx].label), say(&hidden[idx].caption)),
            (lbl.into(), cap.into()),
            "boundary joiner sibling {idx} must receive distinct ID caption"
        );
    }

    assert_eq!(say(&hidden[5].label), "uuid:22220001");
    assert_eq!(say(&hidden[6].label), "uuid:22220002");

    // Interior shaping joiners remain distinct and receive no spurious disambiguator.
    for idx in [7usize, 8, 9] {
        assert!(
            hidden[idx].caption.is_empty(),
            "interior joiner row {idx} must remain distinct from AB"
        );
    }

    assert_eq!(canonical_fold("WorkSSD\u{200d}"), "workssd");
    assert_eq!(canonical_fold("WorkSSD\u{200c}"), "workssd");
    assert_eq!(canonical_fold("WorkSSD\u{00a0}\u{200d}"), "workssd");
    assert_eq!(canonical_fold("\u{200d}WorkSSD"), "workssd");
    assert_eq!(canonical_fold("Work\u{206a}SSD"), "workssd");
    assert_eq!(canonical_fold("Work\u{e0100}SSD"), "workssd");
    assert_ne!(canonical_fold("A\u{200d}B"), canonical_fold("AB"));
    assert_ne!(canonical_fold("A\u{200c}B"), canonical_fold("AB"));
    assert!(super::places::is_visually_blank("\u{206a}"));
    assert!(super::places::is_visually_blank("\u{e0100}"));
    assert!(super::places::is_visually_blank(
        "\u{17b4}\u{180b}\u{1bca0}\u{1d173}"
    ));
}
