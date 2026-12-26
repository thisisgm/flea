//! Unit tests for Command Palette fuzzy matching, ranking, categories, and eligibility guards.
use super::*;
use crate::ui_logic_settings_pages::sheet::Candidate;
use crate::ui_logic_settings_pages::test_support::english;
use crate::ui_logic_settings_pages::Text;

fn action(id: &str, label: &str, keys: &str) -> Candidate {
    Candidate {
        label: Text::data(label),
        keys: keys.into(),
        section: 0,
        action: id.into(),
        ..Default::default()
    }
}

fn menu(id: &str, label: &str, keys: &str, disabled: bool, reason: &str) -> Candidate {
    Candidate {
        label: Text::data(label),
        keys: keys.into(),
        section: 1,
        menu_action: id.into(),
        disabled,
        reason: if reason.is_empty() {
            Text::Empty
        } else {
            Text::data(reason)
        },
        ..Default::default()
    }
}

#[test]
fn fuzzy_match_scores_exact_above_prefix_above_word_boundary_above_subsequence() {
    let exact = fuzzy_match("Copy", "copy").expect("exact");
    let prefix = fuzzy_match("Copy path", "copy").expect("prefix");
    let boundary = fuzzy_match("Quick Copy", "copy").expect("boundary");
    let subseq = fuzzy_match("Compress with Password", "cwp").expect("subseq");
    assert!(exact.score > prefix.score, "{exact:?} vs {prefix:?}");
    assert!(prefix.score > boundary.score, "{prefix:?} vs {boundary:?}");
    assert!(boundary.score > subseq.score, "{boundary:?} vs {subseq:?}");
    assert_eq!(exact.runs, vec![(0, 4)]);
    assert_eq!(prefix.runs, vec![(0, 4)]);
    assert_eq!(boundary.runs, vec![(6, 4)]);
    assert_eq!(subseq.runs, vec![(0, 1), (9, 1), (14, 1)]);
}

#[test]
fn fuzzy_match_supports_multi_token_and_highlight_runs() {
    let hit = fuzzy_match("Open in Terminal", "op term").expect("multi-token");
    assert_eq!(hit.runs, vec![(0, 2), (8, 4)]);
    let runs = highlight_runs("With Password", "compress pass");
    assert_eq!(runs, vec![(5, 4)]);
}

#[test]
fn palette_rank_prioritizes_enabled_matches_and_indexes_unbound_context_actions() {
    let cat = english();
    let candidates = vec![
        action("paste", "Paste", "p / ctrl-v"),
        menu("paste", "Paste", "p / ctrl-v", true, "Nothing to paste"),
        menu("extract", "Extract", "", false, ""),
        menu("compress", "Compress", "", false, ""),
        menu("copyTo", "Copy To", "", false, ""),
        menu("moveTo", "Move To", "", false, ""),
        action("openTerminal", "Open terminal", "ctrl-t"),
    ];
    let ranked = rank(&candidates, "extr", &cat);
    assert_eq!(ranked.len(), 1);
    assert_eq!(ranked[0].menu_action, "extract");
    assert!(ranked[0].keys.is_empty());

    let term = rank(&candidates, "ctrl+t", &cat);
    assert_eq!(term[0].action, "openTerminal");

    let empty = rank(&candidates, "", &cat);
    assert!(empty.iter().any(|r| r.menu_action == "extract"));
    assert!(empty.iter().any(|r| r.menu_action == "copyTo"));
    assert!(empty.iter().any(|r| r.menu_action == "moveTo"));
    assert!(empty.iter().any(|r| r.action == "paste" && r.disabled));
}

#[test]
fn palette_rank_puts_enabled_above_disabled_at_equal_tier() {
    let cat = english();
    let candidates = vec![
        menu("paste", "Paste", "p", true, "Nothing to paste"),
        menu("permissions", "Pasteboard", "", false, ""),
    ];
    let ranked = rank(&candidates, "past", &cat);
    assert_eq!(ranked[0].menu_action, "permissions");
    assert_eq!(ranked[1].menu_action, "paste");
    assert!(ranked[1].disabled);
}

#[test]
fn eligibility_guards_empty_pane_multi_select_read_only_and_contexts() {
    let empty = Eligibility::new(Eligibility::DIR_WRITABLE);
    assert_eq!(
        empty.unavailable_reason("rename"),
        Some("palette.reason.no_items")
    );
    assert_eq!(
        empty.unavailable_reason("copy"),
        Some("palette.reason.no_items")
    );
    assert_eq!(
        empty.unavailable_reason("duplicate"),
        Some("palette.reason.no_items")
    );
    assert_eq!(empty.unavailable_reason("newFolder"), None);
    assert_eq!(empty.unavailable_reason("newFile"), None);
    for action in [
        "swapPanes",
        "focusLeftPane",
        "focusRightPane",
        "openInOtherPane",
    ] {
        assert_eq!(
            empty.unavailable_reason(action),
            Some("palette.reason.dual_only"),
            "{action}"
        );
    }
    assert_eq!(
        empty.unavailable_reason("tabNext"),
        Some("palette.reason.one_tab")
    );
    assert_eq!(
        empty.unavailable_reason("reveal"),
        Some("palette.reason.search_only")
    );
    assert_eq!(
        empty.unavailable_reason("zoomIn"),
        Some("palette.reason.preview_only")
    );
    assert_eq!(
        empty.unavailable_reason("mute"),
        Some("palette.reason.preview_only")
    );
    assert_eq!(
        empty.unavailable_reason("historyBack"),
        Some("palette.reason.no_history")
    );
    assert_eq!(empty.unavailable_reason("paste"), Some("paste.nothing"));

    let multi = Eligibility::new(
        Eligibility::HAS_ROWS | Eligibility::MULTI_SELECT | Eligibility::DIR_WRITABLE,
    );
    assert_eq!(
        multi.unavailable_reason("duplicate"),
        Some("palette.reason.single_item")
    );
    assert_eq!(
        multi.unavailable_reason("properties"),
        Some("palette.reason.single_item")
    );
    assert_eq!(multi.unavailable_reason("copy"), None);

    let readonly = Eligibility::new(
        Eligibility::HAS_ROWS
            | Eligibility::HAS_CLIPBOARD
            | Eligibility::HAS_PASTE_CLIPBOARD
            | Eligibility::HAS_MOVE_CLIPBOARD,
    );
    assert_eq!(
        readonly.unavailable_reason("newFolder"),
        Some("palette.reason.read_only")
    );
    assert_eq!(
        readonly.unavailable_reason("newFile"),
        Some("palette.reason.read_only")
    );
    assert_eq!(
        readonly.unavailable_reason("paste"),
        Some("palette.reason.read_only")
    );
    assert_eq!(
        readonly.unavailable_reason("pasteAs"),
        Some("palette.reason.read_only")
    );
    assert_eq!(
        readonly.unavailable_reason("movePaste"),
        Some("palette.reason.read_only")
    );
    assert_eq!(
        readonly.unavailable_reason("rename"),
        Some("palette.reason.read_only")
    );
    assert_eq!(readonly.unavailable_reason("copy"), None);

    // Paste menu verdict allows image/text paste and writable opened-in-place folders inside a read-only parent.
    let paste_only = Eligibility::new(
        Eligibility::HAS_ROWS | Eligibility::CAN_PASTE | Eligibility::HAS_PASTE_CLIPBOARD,
    );
    assert_eq!(paste_only.unavailable_reason("paste"), None);
    assert_eq!(
        paste_only.unavailable_reason("pasteAs"),
        Some("paste.nothing")
    );
    assert_eq!(
        paste_only.unavailable_reason("movePaste"),
        Some("paste.nothing")
    );
    assert_eq!(
        paste_only.unavailable_reason("newFile"),
        Some("palette.reason.read_only")
    );

    let opened_in_place = Eligibility::new(
        Eligibility::HAS_ROWS
            | Eligibility::HAS_CLIPBOARD
            | Eligibility::HAS_PASTE_CLIPBOARD
            | Eligibility::HAS_MOVE_CLIPBOARD
            | Eligibility::PASTE_WRITABLE
            | Eligibility::CAN_PASTE
            | Eligibility::CAN_PASTE_AS,
    );
    assert_eq!(opened_in_place.unavailable_reason("paste"), None);
    assert_eq!(opened_in_place.unavailable_reason("pasteAs"), None);
    assert_eq!(opened_in_place.unavailable_reason("movePaste"), None);
    assert_eq!(
        opened_in_place.unavailable_reason("rename"),
        Some("palette.reason.read_only")
    );

    let recent = Eligibility::new(
        Eligibility::HAS_ROWS
            | Eligibility::DIR_WRITABLE
            | Eligibility::CAN_PASTE
            | Eligibility::CAN_PASTE_AS
            | Eligibility::HAS_CLIPBOARD
            | Eligibility::HAS_PASTE_CLIPBOARD
            | Eligibility::HAS_MOVE_CLIPBOARD
            | Eligibility::PASTE_WRITABLE
            | Eligibility::IN_RECENT,
    );
    assert_eq!(
        recent.unavailable_reason("toggleHidden"),
        Some("places.recent.hidden_refused")
    );
    assert_eq!(
        recent.unavailable_reason("newFile"),
        Some("palette.reason.read_only")
    );
    assert_eq!(
        recent.unavailable_reason("paste"),
        Some("places.recent.paste_refused")
    );
    assert_eq!(
        recent.unavailable_reason("pasteAs"),
        Some("places.recent.paste_refused")
    );
    assert_eq!(
        recent.unavailable_reason("movePaste"),
        Some("places.recent.paste_refused")
    );
}

#[test]
fn categories_group_actions_and_menus_in_stable_order() {
    assert_eq!(
        category_key(&action("open", "Open", "enter")),
        "keys.group.move"
    );
    assert_eq!(
        category_key(&action("viewGrid", "Grid", "ctrl-3")),
        "keys.group.look"
    );
    assert_eq!(
        category_key(&action("search", "Search", "ctrl-f")),
        "keys.group.find"
    );
    assert_eq!(
        category_key(&action("copy", "Copy", "ctrl-c")),
        "keys.group.change"
    );
    assert_eq!(
        category_key(&menu("extract", "Extract", "", false, "")),
        "palette.group.actions"
    );
    assert!(category_order("keys.group.move") < category_order("palette.group.actions"));
    assert!(
        category_order("palette.group.actions") < category_order("settings.sheet.where_places")
    );
    assert!(category_order("settings.sheet.where_places") < category_order("palette.group.recent"));
}

#[test]
fn fuzzy_match_handles_turkish_dotted_i_with_valid_char_spans() {
    for label in ["\u{0130}leri", "\u{0130}zinler", "\u{0130}\u{00e7}erik"] {
        let self_hit = fuzzy_match(label, label).expect("Turkish U+0130 matches itself");
        assert_eq!(self_hit.runs, vec![(0, label.chars().count())]);
        let lower_query = format!("i{}", &label['\u{0130}'.len_utf8()..]);
        let lower_hit = fuzzy_match(label, &lower_query).expect("lowercase i matches U+0130");
        assert_eq!(lower_hit.runs, vec![(0, label.chars().count())]);
        let runs = highlight_runs(label, label);
        assert_eq!(runs, vec![(0, label.chars().count())]);
    }
}

#[test]
fn fuzzy_match_bounds_long_queries_and_large_inputs_without_stalling() {
    let long_text = "ab".repeat(1500);
    let long_miss = format!("{}z", "a".repeat(1500));
    assert_eq!(fuzzy_match(&long_text, &long_miss), None);

    let subseq_text = "ax".repeat(512);
    let subseq_pat = "a".repeat(500);
    let hit = fuzzy_match(&subseq_text, &subseq_pat).expect("greedy fallback matches");
    let matched_chars: usize = hit.runs.iter().map(|&(_, len)| len).sum();
    assert_eq!(matched_chars, 500);
    for &(start, len) in &hit.runs {
        assert!(start + len <= subseq_text.chars().count());
    }

    let many_tokens = "a ".repeat(10_000);
    assert_eq!(fuzzy_match(&long_text, &many_tokens), None);
}
