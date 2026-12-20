use super::{test_projection::projection, *};
use crate::keys::{Input, CONTROL};

fn none(_: &str) -> bool {
    false
}

#[test]
fn issue_750_bindings_project_and_keep_the_other_caps_lock_actions() {
    let keys = parse(
        r#"[[text]]
key = "a"
action = "newFile"
replaces = "addNetwork"
[[shift]]
key = "H"
action = "extendLeft"
replaces = "historyBack"
[[shift]]
key = "L"
action = "extendRight"
replaces = "historyForward"
[[alt]]
key = "1"
action = "sidebar"
[[ctrlshift]]
key = "D"
action = "goto"
path = "~/Downloads"
"#,
    );
    assert!(keys.problems.is_empty(), "{:?}", keys.problems);
    let verdicts = keys.verdicts("default", &none, &projection());
    assert_eq!(
        verdicts,
        [
            Verdict::Replaces("addNetwork"),
            Verdict::Replaces("historyBack"),
            Verdict::Replaces("historyForward"),
            Verdict::Live,
            Verdict::Live,
        ]
    );
    assert_eq!(builtin_label("newFile"), Some("menu.row.new_file"));
    assert_eq!(keys.bindings[4].path.as_deref(), Some("~/Downloads"));
    let case = parse("[[code]]\nkey = \"a\"\naction = \"newFile\"\nreplaces = \"addNetwork\"\n");
    let verdicts = case.verdicts("default", &none, &projection());
    assert_eq!(verdicts, [Verdict::Replaces("addNetwork")]);
    for (printed, action, expected, chord) in [
        ("a", "addNetwork", Some("newFile"), Chord::User(0)),
        ("A", "openAgent", None, Chord::Preset("openAgent", None)),
    ] {
        let input = Input {
            key: "a",
            text: printed,
            modifiers: 0,
        };
        assert_eq!(
            case.chord("default", [Some(input), None], "settings", &verdicts).0,
            chord
        );
        let replaced = case.find_override("default", input, action, &none, &verdicts);
        assert_eq!(
            replaced.flatten().map(|binding| binding.action.as_str()),
            expected
        );
    }
}

#[test]
fn punctuation_aliases_record_display_project_and_match_the_same_chord() {
    for (symbol, name) in [
        ("/", "Slash"),
        (";", "Semicolon"),
        ("'", "Apostrophe"),
        ("\\", "Backslash"),
        ("`", "QuoteLeft"),
        (",", "Comma"),
        (".", "Period"),
        ("[", "BracketLeft"),
        ("]", "BracketRight"),
        ("-", "Minus"),
        ("=", "Equal"),
        ("\"", "QuoteDbl"),
    ] {
        let source = |key| {
            parse(&format!(
                "[[ctrl]]\nkey = \"{}\"\naction = \"searchContents\"\n",
                crate::json::escape(key)
            ))
        };
        let by_symbol = source(symbol);
        let by_name = source(name);
        assert!(by_symbol.problems.is_empty(), "{symbol}");
        assert_eq!(by_symbol, by_name);
        assert_eq!(Stroke::new(symbol, CONTROL), Stroke::new(name, CONTROL));
        assert_eq!(Stroke::new(name, CONTROL).unwrap().key, name);
        assert_eq!(
            crate::keys::presentation::spelled(&by_symbol.bindings[0].keys()),
            format!("Ctrl+{symbol}")
        );
        for event_key in [symbol, name] {
            assert!(by_symbol.bindings[0].matches(Input {
                key: event_key,
                text: "",
                modifiers: CONTROL
            }));
        }
    }
    let keys = parse("[[ctrl]]\nkey = \"/\"\naction = \"searchContents\"\n");
    for key in ["/", "Slash"] {
        let input = Input {
            key,
            text: "",
            modifiers: CONTROL,
        };
        let projection = Projection {
            modifiers: vec![CONTROL],
            samples: vec![Sample::new([Some(input), None]).unwrap()],
        };
        let verdicts = keys.verdicts("default", &none, &projection);
        assert_eq!(verdicts, [Verdict::Live]);
        assert_eq!(
            keys.find("default", input, &none, &verdicts)
                .map(|binding| binding.action.as_str()),
            Some("searchContents")
        );
    }
}
