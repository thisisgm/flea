use super::*;
use crate::backend::testdir::TestDir;

fn pile_of(paths: &[&str]) -> Vec<Json> {
    paths
        .iter()
        .map(|path| Json::Obj(vec![("path".to_string(), Json::Str((*path).to_string()))]))
        .collect()
}

#[test]
fn the_bind_rings_a_bell_rather_than_setting_a_state() {
    let dir = TestDir::new("summon-ring");
    let summon = Summon::at(dir.path());
    assert_eq!(summon.rings(), 0, "a shelf nobody has summoned has rung nothing");
    assert_eq!(summon.ring().unwrap(), 1);
    assert_eq!(summon.ring().unwrap(), 2, "each press is its own ring, so the card and the file cannot disagree");
    assert_eq!(summon.rings(), 2);
}

#[test]
fn only_the_last_five_piles_are_kept_and_the_newest_is_first() {
    let dir = TestDir::new("summon-keep");
    let summon = Summon::at(dir.path());
    for i in 0..7 {
        summon.keep(pile_of(&[&format!("/p/{}", i)]), 1_000 + i as u64).unwrap();
    }
    let piles = summon.piles();
    assert_eq!(piles.len(), KEPT_PILES);
    assert_eq!(piles[0].get("at").and_then(Json::as_f64), Some(1_006.0), "the newest clear is the first row");
    assert_eq!(piles[4].get("at").and_then(Json::as_f64), Some(1_002.0), "and the two oldest have fallen off");
}

#[test]
fn an_empty_pile_is_not_worth_keeping() {
    let dir = TestDir::new("summon-empty");
    let summon = Summon::at(dir.path());
    summon.keep(Vec::new(), 1_000).unwrap();
    assert!(summon.piles().is_empty(), "clearing an empty shelf must not push a row nobody can use");
}

#[test]
fn a_restored_pile_leaves_the_history_with_it() {
    let dir = TestDir::new("summon-take");
    let summon = Summon::at(dir.path());
    summon.keep(pile_of(&["/p/old"]), 1_000).unwrap();
    summon.keep(pile_of(&["/p/new"]), 2_000).unwrap();
    let taken = summon.restore_pile(0).unwrap();
    assert_eq!(taken.len(), 1);
    assert_eq!(taken[0].get("path").and_then(Json::as_str), Some("/p/new"));
    assert_eq!(summon.piles().len(), 1, "the same entry cannot be restored twice");
    assert!(summon.restore_pile(4).is_err(), "a row the card never drew is refused");
}

#[test]
fn a_history_file_that_cannot_be_read_reads_as_no_history_and_is_never_written_over() {
    let dir = TestDir::new("summon-broken");
    let summon = Summon::at(dir.path());
    let dir_of = summon.piles_file().parent().unwrap().to_path_buf();
    std::fs::create_dir_all(&dir_of).unwrap();
    std::fs::write(summon.piles_file(), "{\"piles\":[{\"at").unwrap();
    assert!(summon.piles().is_empty());
    // A summon file that is there and unreadable, so the count answers zero from the parse rather
    // than from a file that was never written.
    std::fs::write(dir_of.join("summon.json"), "{\"summon\":").unwrap();
    assert_eq!(summon.rings(), 0);
    assert!(summon.ring().unwrap_err().contains("left unchanged"));
    assert_eq!(std::fs::read_to_string(dir_of.join("summon.json")).unwrap(), "{\"summon\":");
}

#[test]
fn the_chord_is_read_off_the_line_in_the_users_own_config() {
    let config = "o.bind(\"SUPER + RETURN\", \"Terminal\", { omarchy = \"terminal\" })\n\
                  o.bind(\"SUPER + SHIFT + D\", \"Drop shelf\", \"flea shelf toggle\")\n";
    assert_eq!(summon_chord(config), Some("super+shift+d".to_string()));
    // The README offers the line, so a user who has only read it has not installed it.
    assert_eq!(summon_chord("-- o.bind(\"SUPER + D\", \"Drop shelf\", \"flea shelf toggle\")\n"), None,
               "a commented line is a suggestion, not a bind");
    assert_eq!(summon_chord("o.bind(\"SUPER + SHIFT + F\", \"File manager\", \"flea --gui\")\n"), None,
               "a bind that opens Flea itself is not the shelf's own");
}

// The card numbers its menu rows from one and sends that number, so this is the conversion it
// depends on: row one is the newest pile, and anything that is not a row number is refused.
#[test]
fn the_pile_number_the_card_sends_is_one_based() {
    assert_eq!(chosen_index(&[]), Ok(0), "no argument at all is the newest pile");
    assert_eq!(chosen_index(&["1".to_string()]), Ok(0));
    assert_eq!(chosen_index(&["5".to_string()]), Ok(4));
    assert!(chosen_index(&["0".to_string()]).is_err(), "there is no row zero on the card");
    assert!(chosen_index(&["two".to_string()]).is_err(), "and a word is not a row number");
}

#[test]
fn files_with_no_folder_above_them_say_so_in_the_shelfs_words() {
    let dir = TestDir::new("summon-root");
    let mut summon = Summon::at(dir.path());
    summon.summon = std::path::PathBuf::from("/");
    assert_eq!(summon.ring().unwrap_err(), "the shelf has no folder to write in");
    let mut summon = Summon::at(dir.path());
    summon.piles = std::path::PathBuf::from("/");
    assert_eq!(summon.keep(pile_of(&["/p/a"]), 1_000).unwrap_err(), "the shelf has no folder to write in");
    assert_eq!(summon.restore_pile(0).unwrap_err(), "the shelf has no folder to write in");
}

#[test]
fn a_pile_that_neither_the_shelf_nor_the_history_would_take_says_what_happened() {
    assert_eq!(
        pile_lost("busy"),
        "the pile could not be restored, and it could not go back into the history (busy)"
    );
}

#[test]
fn a_fresh_summon_file_keeps_its_epoch_until_recreated() {
    let dir = TestDir::new("summon-epoch");
    let summon = Summon::at(dir.path());
    assert_eq!(summon.ring().unwrap(), 1);
    let first = jsondoc::parse(&fs::read_to_string(&summon.summon).unwrap()).unwrap();
    let epoch1 = first.get("epoch").and_then(Json::as_str).unwrap().to_string();
    assert_eq!(epoch1.len(), EPOCH_BYTES * 2);

    assert_eq!(summon.ring().unwrap(), 2);
    let second = jsondoc::parse(&fs::read_to_string(&summon.summon).unwrap()).unwrap();
    assert_eq!(second.get("epoch").and_then(Json::as_str), Some(epoch1.as_str()));

    fs::remove_file(&summon.summon).unwrap();
    assert_eq!(summon.ring().unwrap(), 1);
    let recreated = jsondoc::parse(&fs::read_to_string(&summon.summon).unwrap()).unwrap();
    let epoch2 = recreated.get("epoch").and_then(Json::as_str).unwrap().to_string();
    assert_eq!(epoch2.len(), EPOCH_BYTES * 2);
    assert_ne!(epoch1, epoch2);
}

#[test]
fn a_legacy_summon_file_without_epoch_increments_and_rejects_bad_epochs() {
    let dir = TestDir::new("summon-legacy-epoch");
    let summon = Summon::at(dir.path());
    fs::create_dir_all(summon.summon.parent().unwrap()).unwrap();
    fs::write(&summon.summon, "{\"summon\":7}\n").unwrap();
    assert_eq!(summon.ring().unwrap(), 8);
    let upgraded = jsondoc::parse(&fs::read_to_string(&summon.summon).unwrap()).unwrap();
    assert_eq!(upgraded.get("summon").and_then(Json::as_f64), Some(8.0));
    assert!(upgraded.get("epoch").is_none());

    let overlong = format!("{{\"summon\":1,\"epoch\":\"{}\"}}", "a".repeat(65));
    for bad in [
        "{\"summon\":1,\"epoch\":\"\"}",
        "{\"summon\":1,\"epoch\":123}",
        "{\"summon\":1,\"schemaVersion\":999}",
        overlong.as_str(),
    ] {
        fs::write(&summon.summon, bad).unwrap();
        assert!(summon.ring().unwrap_err().contains("left unchanged"), "expected refusal for {}", bad);
        assert_eq!(fs::read_to_string(&summon.summon).unwrap(), bad);
    }
}

#[test]
fn summon_epoch_limit_counts_utf8_bytes_at_64_and_rejects_66() {
    let dir = TestDir::new("summon-utf8-epoch");
    let summon = Summon::at(dir.path());
    fs::create_dir_all(summon.summon.parent().unwrap()).unwrap();

    let ok_epoch = "\u{00e9}".repeat(32);
    assert_eq!(ok_epoch.len(), 64);
    let ok_doc = format!("{{\"summon\":6,\"epoch\":\"{}\"}}\n", ok_epoch);
    fs::write(&summon.summon, &ok_doc).unwrap();
    assert_eq!(summon.ring().unwrap(), 7);
    let kept = jsondoc::parse(&fs::read_to_string(&summon.summon).unwrap()).unwrap();
    assert_eq!(kept.get("epoch").and_then(Json::as_str), Some(ok_epoch.as_str()));

    let bad_epoch = "\u{00e9}".repeat(33);
    assert_eq!(bad_epoch.len(), 66);
    let bad_doc = format!("{{\"summon\":1,\"epoch\":\"{}\"}}\n", bad_epoch);
    fs::write(&summon.summon, &bad_doc).unwrap();
    assert!(summon.ring().unwrap_err().contains("left unchanged"));
    assert_eq!(fs::read_to_string(&summon.summon).unwrap(), bad_doc);
}

#[test]
fn summon_safe_integer_limit_rotates_epoch_at_max_and_rejects_overflow() {
    let dir = TestDir::new("summon-safe-int");
    let summon = Summon::at(dir.path());
    fs::create_dir_all(summon.summon.parent().unwrap()).unwrap();

    let at_max = format!("{{\"summon\":{},\"epoch\":\"ep-max\"}}\n", crate::persistdoc::MAX_SAFE_SUMMON);
    fs::write(&summon.summon, &at_max).unwrap();
    assert_eq!(summon.ring().unwrap(), 1);
    let rotated = jsondoc::parse(&fs::read_to_string(&summon.summon).unwrap()).unwrap();
    let new_epoch = rotated.get("epoch").and_then(Json::as_str).unwrap().to_string();
    assert_eq!(new_epoch.len(), EPOCH_BYTES * 2);
    assert_ne!(new_epoch, "ep-max");
    assert_eq!(rotated.get("from").and_then(Json::as_str), Some("ep-max"));

    // Subsequent increments preserve rollover origin until deletion/recreation.
    assert_eq!(summon.ring().unwrap(), 2);
    let after_inc = jsondoc::parse(&fs::read_to_string(&summon.summon).unwrap()).unwrap();
    assert_eq!(after_inc.get("epoch").and_then(Json::as_str), Some(new_epoch.as_str()));
    assert_eq!(after_inc.get("from").and_then(Json::as_str), Some("ep-max"));

    fs::remove_file(&summon.summon).unwrap();
    assert_eq!(summon.ring().unwrap(), 1);
    let recreated = jsondoc::parse(&fs::read_to_string(&summon.summon).unwrap()).unwrap();
    assert!(recreated.get("from").is_none(), "ordinary recreation after deletion must omit from");

    let legacy_max = format!("{{\"summon\":{}}}\n", crate::persistdoc::MAX_SAFE_SUMMON);
    fs::write(&summon.summon, &legacy_max).unwrap();
    assert_eq!(summon.ring().unwrap(), 1);
    let legacy_rotated = jsondoc::parse(&fs::read_to_string(&summon.summon).unwrap()).unwrap();
    let leg_epoch = legacy_rotated.get("epoch").and_then(Json::as_str).unwrap().to_string();
    assert_eq!(leg_epoch.len(), EPOCH_BYTES * 2);
    assert_eq!(legacy_rotated.get("from").and_then(Json::as_str), Some(""));
    assert_eq!(summon.ring().unwrap(), 2);
    let leg_inc = jsondoc::parse(&fs::read_to_string(&summon.summon).unwrap()).unwrap();
    assert_eq!(leg_inc.get("epoch").and_then(Json::as_str), Some(leg_epoch.as_str()));
    assert_eq!(leg_inc.get("from").and_then(Json::as_str), Some(""));

    for bad in [
        "{\"summon\":9007199254740992}",
        "{\"summon\":9007199254740992,\"epoch\":\"ep-over\"}",
        "{\"summon\":9007199254740993,\"epoch\":\"ep-over\"}",
        "{\"summon\":1,\"from\":\"ep-max\"}",
        "{\"summon\":1,\"from\":\"\"}",
        "{\"summon\":1,\"epoch\":\"ep-same\",\"from\":\"ep-same\"}",
        "{\"summon\":1,\"epoch\":\"ep-2\",\"from\":123}",
    ] {
        fs::write(&summon.summon, bad).unwrap();
        assert!(summon.ring().unwrap_err().contains("left unchanged"), "expected refusal for {}", bad);
        assert_eq!(fs::read_to_string(&summon.summon).unwrap(), bad);
    }
}

#[test]
fn summon_rejects_raw_escaped_lone_surrogates_and_keeps_valid_pairs_and_fffd() {
    let dir = TestDir::new("summon-surrogates");
    let summon = Summon::at(dir.path());
    fs::create_dir_all(summon.summon.parent().unwrap()).unwrap();

    for bad in [
        r#"{"summon":7,"epoch":"\ud800"}"#,
        r#"{"summon":7,"epoch":"\udc00"}"#,
        r#"{"summon":7,"epoch":"\ud800\u0041"}"#,
        r#"{"summon":7,"epoch":"\ud800x"}"#,
        r#"{"summon":7,"epoch":"\ud800\ud800\udc00"}"#,
        r#"{"summon":7,"epoch":"\\\ud800"}"#,
        r#"{"summon":7,"epoch":"e2","from":"\ud800"}"#,
        r#"{"summon":7,"epoch":"e2","from":"\udc00"}"#,
    ] {
        assert!(crate::persistdoc::parse_summon(bad).is_err(), "parse_summon must reject {}", bad);
        fs::write(&summon.summon, bad).unwrap();
        assert!(summon.ring().unwrap_err().contains("left unchanged"), "ring must refuse {}", bad);
        assert_eq!(fs::read_to_string(&summon.summon).unwrap(), bad);
    }

    let ok_from_64 = format!("{{\"summon\":2,\"epoch\":\"e2\",\"from\":\"{}\"}}", "\u{00e9}".repeat(32));
    let bad_from_66 = format!("{{\"summon\":2,\"epoch\":\"e2\",\"from\":\"{}\"}}", "\u{00e9}".repeat(33));
    assert!(crate::persistdoc::parse_summon(&ok_from_64).is_ok());
    assert!(crate::persistdoc::parse_summon(&bad_from_66).is_err());

    for (raw, want_epoch) in [
        (r#"{"summon":7,"epoch":"\ud83d\ude00"}"#, "\u{1F600}"),
        (r#"{"summon":7,"epoch":"\uD83D\uDE00"}"#, "\u{1F600}"),
        (r#"{"summon":7,"epoch":"\ufffd"}"#, "\u{FFFD}"),
        ("{\"summon\":7,\"epoch\":\"\u{FFFD}\"}", "\u{FFFD}"),
        (r#"{"summon":7,"epoch":"\\ud800"}"#, r"\ud800"),
    ] {
        let parsed = crate::persistdoc::parse_summon(raw).expect("valid summon document");
        assert_eq!(parsed.get("epoch").and_then(Json::as_str), Some(want_epoch));
        fs::write(&summon.summon, raw).unwrap();
        assert_eq!(summon.ring().unwrap(), 8);
        let next = crate::persistdoc::read_summon(&summon.summon).unwrap();
        assert_eq!(next.get("summon").and_then(Json::as_f64), Some(8.0));
        assert_eq!(next.get("epoch").and_then(Json::as_str), Some(want_epoch));
    }

    // Valid surrogate pair and genuine U+FFFD in from are also preserved across increments.
    let valid_from = r#"{"summon":1,"epoch":"\ud83d\ude00","from":"\ufffd"}"#;
    fs::write(&summon.summon, valid_from).unwrap();
    assert_eq!(summon.ring().unwrap(), 2);
    let kept = crate::persistdoc::read_summon(&summon.summon).unwrap();
    assert_eq!(kept.get("epoch").and_then(Json::as_str), Some("\u{1F600}"));
    assert_eq!(kept.get("from").and_then(Json::as_str), Some("\u{FFFD}"));

    // Shadowed duplicate fields must also reject raw lone surrogates in both key orders.
    for bad_dup in [
        r#"{"summon":1,"epoch":"\ud800","epoch":"E2"}"#,
        r#"{"summon":1,"epoch":"E2","epoch":"\ud800"}"#,
        r#"{"summon":1,"epoch":"\udc00","epoch":"E2"}"#,
        r#"{"summon":1,"epoch":"E2","epoch":"\udc00"}"#,
        r#"{"summon":1,"epoch":"E2","from":"\udc00","from":"E0"}"#,
        r#"{"summon":1,"epoch":"E2","from":"E0","from":"\udc00"}"#,
        r#"{"summon":1,"epoch":"E2","from":"\ud800","from":"E0"}"#,
        r#"{"summon":1,"epoch":"E2","from":"E0","from":"\ud800"}"#,
        r#"{"summon":1,"epoch":"\\\ud800","epoch":"E2"}"#,
    ] {
        assert!(crate::persistdoc::parse_summon(bad_dup).is_err(), "parse_summon must reject {}", bad_dup);
        fs::write(&summon.summon, bad_dup).unwrap();
        assert!(summon.ring().unwrap_err().contains("left unchanged"), "ring must refuse {}", bad_dup);
        assert_eq!(fs::read_to_string(&summon.summon).unwrap(), bad_dup);
    }

    // Shadowed escaped backslashes, valid surrogate pairs, and U+FFFD are accepted in both orders.
    for (raw, want_ep, want_from) in [
        (r#"{"summon":1,"epoch":"\\ud800","epoch":"E2"}"#, "E2", None),
        (r#"{"summon":1,"epoch":"E2","epoch":"\\ud800"}"#, r"\ud800", None),
        (r#"{"summon":1,"epoch":"E2","from":"\\udc00","from":"E0"}"#, "E2", Some("E0")),
        (r#"{"summon":1,"epoch":"E2","from":"E0","from":"\\udc00"}"#, "E2", Some(r"\udc00")),
        (r#"{"summon":1,"epoch":"\ud83d\ude00","epoch":"E2"}"#, "E2", None),
        (r#"{"summon":1,"epoch":"E2","epoch":"\uD83D\uDE00"}"#, "\u{1F600}", None),
        (r#"{"summon":1,"epoch":"E2","from":"\ud83d\ude00","from":"E0"}"#, "E2", Some("E0")),
        (r#"{"summon":1,"epoch":"E2","from":"E0","from":"\ud83d\ude00"}"#, "E2", Some("\u{1F600}")),
        (r#"{"summon":1,"epoch":"\ufffd","epoch":"E2"}"#, "E2", None),
        (r#"{"summon":1,"epoch":"E2","epoch":"\ufffd"}"#, "\u{FFFD}", None),
        (r#"{"summon":1,"epoch":"E2","from":"\ufffd","from":"E0"}"#, "E2", Some("E0")),
        (r#"{"summon":1,"epoch":"E2","from":"E0","from":"\ufffd"}"#, "E2", Some("\u{FFFD}")),
    ] {
        let parsed = crate::persistdoc::parse_summon(raw).expect("valid shadowed summon document");
        assert_eq!(parsed.get("epoch").and_then(Json::as_str), Some(want_ep));
        assert_eq!(parsed.get("from").and_then(Json::as_str), want_from);
    }
}
