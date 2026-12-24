// The drag guard's stored words, its fallback and the keys each mode takes (#534).
use super::*;
use crate::jsondoc::{parse, render};
use crate::uistate::{from_file, patched};

const MODES: [FileDragMode; 3] = [
    FileDragMode::Normal,
    FileDragMode::Modifier,
    FileDragMode::Disabled,
];

#[test]
fn every_mode_round_trips_through_the_state_file() {
    let fresh = from_file("{}");
    assert_eq!(FileDragMode::stored(&fresh), FileDragMode::Normal);
    for mode in MODES {
        let patch = parse(&format!(r#"{{"{KEY}":"{}"}}"#, mode.word())).unwrap();
        let saved = render(&patched(&fresh, &patch).unwrap());
        assert_eq!(FileDragMode::stored(&from_file(&saved)), mode);
    }
}

#[test]
fn an_absent_or_unknown_word_reads_normal_and_a_bad_patch_is_refused() {
    let fresh = from_file("{}");
    for held in [
        "{}",
        r#"{"fileDragMode":"sometimes"}"#,
        r#"{"fileDragMode":""}"#,
        r#"{"fileDragMode":true}"#,
        r#"{"fileDragMode":null}"#,
    ] {
        assert_eq!(FileDragMode::stored(&parse(held).unwrap()), FileDragMode::Normal, "{held}");
        assert_eq!(
            from_file(held).get(KEY).and_then(Json::as_str),
            Some("normal"),
            "a file holding {held} heals to the default"
        );
    }
    for bad in [r#"{"fileDragMode":"sometimes"}"#, r#"{"fileDragMode":false}"#] {
        let message = patched(&fresh, &parse(bad).unwrap()).unwrap_err();
        assert!(message.contains(KEY), "{message}");
    }
}

#[test]
fn a_file_from_before_the_setting_keeps_its_other_keys() {
    let loaded = from_file(r#"{"openMode":"single","openFoldersWhileDragging":true}"#);
    assert_eq!(FileDragMode::stored(&loaded), FileDragMode::Normal);
    assert_eq!(loaded.get("openMode").and_then(Json::as_str), Some("single"));
    assert_eq!(loaded.get("openFoldersWhileDragging").and_then(Json::as_bool), Some(true));
}

#[test]
fn each_mode_lifts_only_with_the_keys_it_takes() {
    let held = [(false, false), (true, false), (false, true), (true, true)];
    let lifts = |mode: FileDragMode| held.map(|(ctrl, shift)| mode.lifts(ctrl, shift));
    assert_eq!(lifts(FileDragMode::Normal), [true; 4]);
    assert_eq!(lifts(FileDragMode::Modifier), [false, true, true, true]);
    assert_eq!(lifts(FileDragMode::Disabled), [false; 4]);
}
