//! Hyprland-aware icons use round caps and joins when enabled and the compositor corner is round.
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

    #[test]
    fn approved_house_marks_keep_their_geometry_in_both_cuts() {
        use crate::g2::{
            context_menus::glyphs::mark, media_preview,
            quick_look_overlay::glyph::Glyph as Preview, rail_places::rows::glyph::svg as rail,
            settings_pages::glyphs::svg as settings, status_feedback::mark::Glyph as Status,
        };

        let approved = || {
            [
                rail("history").unwrap(),
                rail("briefcase").unwrap(),
                settings("history").unwrap(),
                settings("folder-icon").unwrap(),
                settings("eye-off").unwrap(),
                settings("file-exchange").unwrap(),
                settings("contrast").unwrap(),
                mark("eye-off"),
                mark("file-exchange"),
                mark("contrast"),
                mark("lock"),
                Preview::Lock.svg(),
                Preview::Alert.svg(),
                Status::Lock.svg(),
                Status::Alert.svg(),
                media_preview::glyphs::Glyph::Alert.svg(),
            ]
        };

        follow_settings(&data(r#"{"display":{"hyprlandIcons":true}}"#));
        follow_corner(0.);
        let square = approved();
        assert_eq!(square[10].1, square[11].1, "menu and Quick Look lock");
        assert_eq!(square[11].1, square[13].1, "Quick Look and status lock");
        assert_eq!(square[12].1, crate::g2::file_ops::glyph::ALERT.1);
        assert_eq!(square[12].1, square[14].1, "Quick Look and status warning");
        assert_eq!(square[14].1, square[15].1, "status and media warning");

        follow_corner(6.);
        for ((key, original), (rounded_key, rounded)) in square.into_iter().zip(approved()) {
            let original = std::str::from_utf8(original).unwrap();
            assert!(original.contains(CUT), "{key}");
            assert_eq!(rounded_key.as_ref(), format!("{key}+round"));
            assert_eq!(rounded, original.replace(CUT, ROUND).as_bytes(), "{key}");
        }
        follow_settings(&data("{}"));
    }

    #[test]
    fn neighboring_marks_switch_cuts_together_on_every_surface() {
        use crate::g2::{
            context_menus::glyphs::{mark, CHEVRON_LEFT},
            media_preview,
            network_shares::marks as network,
            plugin_settings::glyphs::glyph as plugin,
            quick_look_overlay::glyph::Glyph as Preview,
            settings_pages::glyphs::svg as settings,
            status_feedback::mark::Glyph as Status,
        };

        let fixed = || {
            [
                settings("flea").unwrap(),
                settings("hyprland").unwrap(),
                settings("tailscale").unwrap(),
                settings("localsend").unwrap(),
                settings("dropbox").unwrap(),
            ]
        };
        let neighbors = || {
            let mut marks = Vec::new();
            for name in [
                "eye",
                "eye-off",
                "copy",
                "contrast",
                "lock",
                "plus",
                "minus",
                "chevron-right",
                "x",
                "file-exchange",
                "hash",
            ] {
                marks.push(mark(name));
            }
            marks.push(styled(CHEVRON_LEFT.0, CHEVRON_LEFT.1));
            for name in [
                "eye",
                "eye-off",
                "lock",
                "contrast",
                "history",
                "file-exchange",
                "folder-icon",
                "plus",
                "x",
                "search",
                "sliders",
                "check",
                "chevron-down",
                "eye-switch",
                "file-code",
                "server",
            ] {
                marks.push(settings(name).expect(name));
            }
            for glyph in [
                Preview::Close,
                Preview::Minus,
                Preview::Plus,
                Preview::Maximize,
                Preview::ChevronLeft,
                Preview::ChevronRight,
                Preview::Lock,
                Preview::Alert,
            ] {
                marks.push(glyph.svg());
            }
            for name in ["folder", "plug", "plus", "chevron-down", "hash"] {
                marks.push(plugin(name).expect(name));
            }
            for glyph in [Status::Search, Status::Lock, Status::Alert] {
                marks.push(glyph.svg());
            }
            for glyph in [
                media_preview::glyphs::Glyph::Play,
                media_preview::glyphs::Glyph::Pause,
                media_preview::glyphs::Glyph::Volume,
                media_preview::glyphs::Glyph::VolumeX,
                media_preview::glyphs::Glyph::Music,
                media_preview::glyphs::Glyph::Alert,
            ] {
                marks.push(glyph.svg());
            }
            for name in ["alert", "eye", "check"] {
                marks.push(network::svg(name));
            }
            marks
        };

        follow_settings(&data(r#"{"display":{"hyprlandIcons":true}}"#));
        follow_corner(0.);
        let square_fixed = fixed();
        let square = neighbors();
        for (key, data) in &square {
            let text = std::str::from_utf8(data).unwrap();
            assert!(text.contains(CUT), "{key} keeps the square cut");
            assert!(!text.contains(ROUND), "{key}");
            assert!(!key.as_ref().ends_with("+round"), "{key}");
        }
        for (key, _) in &square_fixed {
            assert!(!key.as_ref().ends_with("+round"), "{key} stays fixed");
        }

        follow_corner(6.);
        let round = neighbors();
        assert_eq!(round.len(), square.len());
        for ((key, original), (rounded_key, rounded)) in square.into_iter().zip(round) {
            let original = std::str::from_utf8(original).unwrap();
            assert_eq!(rounded_key.as_ref(), format!("{key}+round"), "{key}");
            assert_eq!(rounded, original.replace(CUT, ROUND).as_bytes(), "{key}");
        }
        for ((key, data), (rounded_key, rounded)) in square_fixed.into_iter().zip(fixed()) {
            assert_eq!(rounded_key, key, "{key} stays fixed");
            assert_eq!(rounded, data, "{key} keeps its own grid");
        }
        follow_settings(&data("{}"));
    }
}
