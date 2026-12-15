//! Hyprland-aware icons: display.hyprlandIcons with a rounded compositor corner draws row and rail marks with
//! round caps and joins, as v0.3.12's Glyph.qml did; otherwise every mark keeps the Omarchy cut it ships with.
use flea::jsondoc::Json;
use gpui::SharedString;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;

const CUT: &str = r#"stroke-linecap="square" stroke-linejoin="miter""#;
const ROUND: &str = r#"stroke-linecap="round" stroke-linejoin="round""#;

// Marks paint on the UI thread, so the switch and its twins live there.
thread_local! {
    static ICONS: Cell<bool> = const { Cell::new(false) };
    static ROUNDED: Cell<bool> = const { Cell::new(false) };
    static TWINS: RefCell<HashMap<&'static str, (SharedString, &'static [u8])>> =
        RefCell::new(HashMap::new());
}

/// Settings > Display > Hyprland-aware icons, read on every settings change.
pub(crate) fn follow_settings(data: &Json) {
    let on = data
        .get("display")
        .and_then(|display| display.get("hyprlandIcons"));
    ICONS.set(on.and_then(Json::as_bool) == Some(true));
}

/// Hyprland's decoration rounding; a square corner keeps the cut even with the setting on.
pub(crate) fn follow_corner(corner: f32) {
    ROUNDED.set(corner > 0.);
}

pub(crate) fn round() -> bool {
    ICONS.get() && ROUNDED.get()
}

/// The mark as drawn now: the shipped cut, or its round twin under an atlas key of its own.
pub(crate) fn styled(key: &'static str, data: &'static [u8]) -> (SharedString, &'static [u8]) {
    let cut = (SharedString::new_static(key), data);
    if !round() {
        return cut;
    }
    TWINS.with_borrow_mut(|twins| {
        twins
            .entry(key)
            .or_insert_with(|| {
                match std::str::from_utf8(data) {
                    Ok(text) if text.contains(CUT) => {
                        // One twin per shipped mark for the thread's life: a fixed, small set.
                        let bytes: &'static [u8] =
                            Box::leak(text.replace(CUT, ROUND).into_bytes().into_boxed_slice());
                        (SharedString::from(format!("{key}+round")), bytes)
                    }
                    _ => cut.clone(),
                }
            })
            .clone()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data(text: &str) -> Json {
        flea::jsondoc::parse(text).unwrap()
    }

    const FOLDER: &[u8] = br#"<svg stroke-width="2" stroke-linecap="square" stroke-linejoin="miter"><path d="M2 20V3h6"/></svg>"#;

    #[test]
    fn marks_keep_the_cut_until_the_setting_and_a_rounded_corner_both_hold() {
        follow_settings(&data("{}"));
        follow_corner(8.);
        assert_eq!(styled("k:folder", FOLDER).1, FOLDER, "off by default");
        follow_settings(&data(r#"{"display":{"hyprlandIcons":true}}"#));
        follow_corner(0.);
        assert_eq!(
            styled("k:folder", FOLDER).0,
            "k:folder",
            "a square corner keeps the cut"
        );
        follow_corner(8.);
        let (key, bytes) = styled("k:folder", FOLDER);
        assert_eq!(key, "k:folder+round");
        let text = std::str::from_utf8(bytes).unwrap();
        assert!(text.contains(ROUND) && !text.contains(CUT), "{text}");
        assert_eq!(
            styled("k:folder", FOLDER).1.as_ptr(),
            bytes.as_ptr(),
            "one twin per mark"
        );
        follow_settings(&data(r#"{"display":{"hyprlandIcons":false}}"#));
        assert_eq!(styled("k:folder", FOLDER).0, "k:folder");
    }

    #[test]
    fn row_and_rail_marks_take_the_round_twin() {
        follow_settings(&data(r#"{"display":{"hyprlandIcons":true}}"#));
        follow_corner(6.);
        let (key, bytes) = crate::row::marks::Mark::Folder.svg();
        assert!(key.ends_with("+round"));
        assert!(std::str::from_utf8(bytes).unwrap().contains(ROUND));
        let (key, _) = crate::g2::rail_places::rows::glyph::svg("house").unwrap();
        assert_eq!(key, "flea-rail:house+round");
        follow_settings(&data("{}"));
        assert_eq!(crate::row::marks::Mark::Folder.svg().0, "flea-mark:folder");
    }
}
