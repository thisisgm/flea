use super::*;

const KEYS: [&str; 2] = ["SUPER + SHIFT + F", "SUPER + ALT + SHIFT + F"];

#[test]
fn the_float_block_asks_for_omarchys_own_tag_and_names_only_the_picker() {
    let b = float_block();
    assert!(b.contains("o.window(\"com.thisisgm.flea.picker\", { tag = \"+floating-window\" })"));
    // The window's own app id is a prefix of the picker's, so a rule naming it would take both.
    assert!(!b.contains("\"com.thisisgm.flea\""));
    assert_eq!(b.matches("o.window(").count(), 1);
    // Its own markers, so flea --picker off cannot take flea --default's block with it.
    assert!(b.contains(FLOAT_BEGIN) && b.contains(FLOAT_END) && !b.contains(BEGIN));
}

#[test]
fn the_two_blocks_are_removed_one_at_a_time() {
    let both = with_block(&appended("-- user\n", &float_block()));
    let without_float = cut(&both, FLOAT_BEGIN, FLOAT_END).expect("float cut").expect("the float block is there");
    assert!(!without_float.contains(FLOAT_BEGIN) && without_float.contains(BEGIN));
    let without_keys = without_block(&both).expect("keys cut").expect("the keys block is there");
    assert!(without_keys.contains(FLOAT_BEGIN) && !without_keys.contains(BEGIN));
}

fn has_block(text: &str) -> bool {
    begin_at(text, BEGIN).is_some()
}

// The block v0.4.3 and earlier wrote, byte for byte, which a second flea --default replaces.
const OLD_BLOCK: &str = "\n-- flea --default: begin. Written by `flea --default`; `flea --default off` removes the block whole.\nhl.unbind(\"SUPER + SHIFT + F\")\no.bind(\"SUPER + SHIFT + F\", \"File manager\", { launch = 'flea --gui' })\nhl.unbind(\"SUPER + ALT + SHIFT + F\")\no.bind(\"SUPER + ALT + SHIFT + F\", \"File manager (cwd)\", { launch = 'flea --gui \"$(omarchy-cmd-terminal-cwd)\"' })\n-- flea --default: end.\n";

// The override examples ~/.config/hypr/bindings.lua ships with on Omarchy 4.5 and on 4.0, commented out.
const OMARCHY_45: &str = "-- Keep only your personal keybinding overrides here. Add new bindings with\n-- o.bind or replace defaults with o.rebind.\n\n-- Change an existing binding. o.rebind takes the same arguments as o.bind.\n-- This example replaces the default file manager with Flea.\n-- o.rebind(\"SUPER + SHIFT + F\", \"File manager\", { launch = \"flea\" })\n\n-- Disable a default binding without replacing it.\n-- hl.unbind(\"SUPER + SHIFT + B\")\n";
const OMARCHY_40: &str = "-- Change an existing binding by unbinding it first, then binding the key again.\n-- This example changes SUPER+SPACE from the launcher to the Omarchy root menu.\n-- hl.unbind(\"SUPER + SPACE\")\n-- o.bind(\"SUPER + SPACE\", \"Omarchy menu\", \"omarchy-menu toggle root\")\n";
const USER_LINE: &str = "o.bind(\"SUPER + Y\", nil, \"y\")\n";

#[test]
fn the_block_rebinds_each_key_through_omarchys_helper_and_touches_no_other() {
    let b = block();
    // Omarchy 4.5's o.rebind where it exists, and on 4.0 the unbind then bind it stands for.
    assert_eq!(b.matches("local rebind = o.rebind or function(keys, ...) hl.unbind(keys) o.bind(keys, ...) end\n").count(), 1);
    for key in KEYS {
        assert_eq!(b.matches(&format!("  rebind(\"{}\", ", key)).count(), 1, "{} is not rebound once", key);
    }
    assert_eq!(b.matches("rebind(\"").count(), 2);
    assert_eq!(b.matches("hl.unbind(").count(), 1);
    assert_eq!(b.matches("o.bind(").count(), 1);
    // A scope of its own, so the local cannot shadow a name the user's later lines use.
    let lines: Vec<&str> = b.lines().collect();
    assert_eq!(lines[1..3], [BEGIN, "do"]);
    assert_eq!(lines[lines.len() - 2..], ["end", END]);
    // The same launcher Omarchy's own { launch = } bindings use, and the cwd one reads the terminal's directory.
    assert!(b.contains("{ launch = 'flea --gui' }"));
    assert!(b.contains("{ launch = 'flea --gui \"$(omarchy-cmd-terminal-cwd)\"' }"));
}

#[test]
fn a_fresh_file_gets_the_block_appended_and_a_second_claim_changes_nothing() {
    for text in ["", "a\n", OMARCHY_45, OMARCHY_40] {
        let (written, placed) = claimed(text).expect("well formed").expect("a file with no block takes one");
        assert_eq!((written.as_str(), placed), (with_block(text).as_str(), "appended to"));
        assert_eq!(claimed(&written).expect("well formed"), None, "second claim of {:?}", text);
    }
}

#[test]
fn an_old_block_is_replaced_where_it_stands_and_only_once() {
    for head in ["", "a\n", OMARCHY_45, OMARCHY_40] {
        for tail in ["", USER_LINE] {
            let text = format!("{}{}{}", head, OLD_BLOCK, tail);
            let (written, placed) = claimed(&text).expect("well formed").expect("an old block is replaced");
            assert_eq!(placed, "updated in");
            // The new block takes the old one's place, so a line the user put after it still comes after it.
            assert_eq!(written, format!("{}{}", with_block(head), tail), "migration of {:?}", text);
            assert_eq!(written.matches(BEGIN).count(), 1);
            assert_eq!(written.matches(END).count(), 1);
            assert!(!written.contains("hl.unbind(\"SUPER + SHIFT + F\")") && !written.contains("o.bind(\"SUPER + SHIFT + F\""));
            assert_eq!(claimed(&written).expect("well formed"), None, "second claim of {:?}", text);
            // flea --default off then leaves the user's file as it was before the first claim.
            assert_eq!(without_block(&written).expect("well formed"), Some(format!("{}{}", head, tail)));
        }
    }
}

#[test]
fn flea_default_off_removes_an_old_block_too() {
    for head in ["", "a\n", OMARCHY_45] {
        let text = format!("{}{}{}", head, OLD_BLOCK, USER_LINE);
        assert_eq!(without_block(&text).expect("well formed"), Some(format!("{}{}", head, USER_LINE)));
    }
}

#[test]
fn omarchys_commented_examples_are_not_a_block_and_stay_untouched() {
    for template in [OMARCHY_45, OMARCHY_40] {
        assert!(!has_block(template));
        assert_eq!(without_block(template).expect("well formed"), None);
        let (written, _) = claimed(template).expect("well formed").expect("appended");
        assert!(written.starts_with(template));
        assert_eq!(written.matches("-- o.rebind(\"SUPER + SHIFT + F\"").count(), template.matches("-- o.rebind(\"SUPER + SHIFT + F\"").count());
    }
}

#[test]
fn a_block_the_user_edited_or_left_without_a_final_newline_is_put_right() {
    let edited = format!("a\n{}", OLD_BLOCK.replace("flea --gui' }", "nautilus' }"));
    let (written, placed) = claimed(&edited).expect("well formed").expect("an edited block is replaced");
    assert_eq!((written.as_str(), placed), (with_block("a\n").as_str(), "updated in"));
    // The current block missing only its last line break is already Flea's and is not rewritten.
    let trimmed = with_block("a\n").trim_end_matches('\n').to_string();
    assert_eq!(claimed(&trimmed).expect("well formed"), None);
    let old_trimmed = format!("a\n{}", OLD_BLOCK.trim_end_matches('\n'));
    assert_eq!(claimed(&old_trimmed).expect("well formed").expect("replaced").0, with_block("a\n"));
}

#[test]
fn adding_then_removing_the_block_is_the_identity() {
    for text in ["", "a\n", "-- a comment\no.bind(\"SUPER + X\", nil, \"x\")\n"] {
        let added = with_block(text);
        assert!(has_block(&added));
        assert_eq!(without_block(&added).expect("well formed"), Some(text.to_string()), "round trip of {:?}", text);
    }
    // A file with no final newline gains one, and nothing else.
    assert_eq!(without_block(&with_block("a")).expect("well formed"), Some("a\n".to_string()));
}

#[test]
fn a_line_the_user_added_after_the_block_survives_its_removal() {
    let text = format!("{}o.bind(\"SUPER + Y\", nil, \"y\")\n", with_block("a\n"));
    assert_eq!(without_block(&text).expect("well formed"), Some("a\no.bind(\"SUPER + Y\", nil, \"y\")\n".to_string()));
}

#[test]
fn a_file_without_the_block_has_nothing_to_remove() {
    assert!(!has_block("a\n"));
    assert_eq!(without_block("a\n").expect("well formed"), None);
    // The marker counts only at the start of a line.
    let quoted = format!("-- do not write {} here\n", block().lines().nth(1).expect("begin"));
    assert!(!has_block(&quoted));
}

#[test]
fn a_begin_marker_with_no_end_marker_is_refused() {
    let begin = block().lines().nth(1).expect("begin").to_string();
    let unclosed = format!("a\n{}\ndo\n", begin);
    assert!(without_block(&unclosed).is_err());
    // A claim refuses it too rather than writing a second block after it.
    assert!(claimed(&unclosed).is_err());
}

// Read off this box's hyprctl binds, with SUPER + F's fullscreen record as the distractor.
const BINDS_TEXT: &str = "bindd\n\tmodmask: 64\n\tsubmap: \n\tkey: F\n\tkeycode: 0\n\tcatchall: false\n\tdescription: Full screen\n\tdispatcher: __lua\n\targ: 27\n\nbindd\n\tmodmask: 65\n\tsubmap: \n\tkey: F\n\tkeycode: 0\n\tcatchall: false\n\tdescription: File manager\n\tdispatcher: __lua\n\targ: 272\n\nbindd\n\tmodmask: 73\n\tsubmap: \n\tkey: F\n\tkeycode: 0\n\tcatchall: false\n\tdescription: File manager (cwd)\n\tdispatcher: __lua\n\targ: 274\n\n";

#[test]
fn a_config_error_is_told_apart_from_the_one_this_change_caused() {
    assert_eq!(already_broken("line 3"), "Hyprland already reports a config error, so nothing was changed. Fix it first: line 3");
    assert_eq!(block_broke("line 3"), "The new block caused a Hyprland config error, so it was removed. Hyprland said: line 3");
}

#[test]
fn a_bindings_file_that_cannot_be_read_says_why_and_where_the_keys_go() {
    let dir = crate::backend::testdir::TestDir::new("hyprkeysunreadable");
    let folder = dir.dir("bindings.lua");
    assert_eq!(
        read(&folder).unwrap_err(),
        format!("{} could not be read: item is a folder. Omarchy keeps the key bindings there.", folder.display())
    );
}

#[test]
fn descriptions_are_read_off_hyprctl_binds_by_chord() {
    assert_eq!(descriptions(BINDS_TEXT), [Some("File manager".to_string()), Some("File manager (cwd)".to_string())]);
    assert_eq!(descriptions("bindd\n\tmodmask: 65\n\tkey: G\n\tdescription: Other\n\n"), [None, None]);
    assert_eq!(descriptions(""), [None, None]);
}

#[test]
fn descriptions_accept_hyprland_056_exec_dispatcher_records() {
    let binds = concat!(
        "bind\n\tflags: \n\tmodmask: 65\n\tsubmap: \n\tkey: F\n\tkeycode: 0\n\tcatchall: false\n",
        "\tdescription: File manager\n\tdispatcher: HL.Dispatcher(exec_cmd)\n\targ: omarchy-launch-files\n\n",
        "bind\n\tflags: \n\tmodmask: 73\n\tsubmap: \n\tkey: F\n\tkeycode: 0\n\tcatchall: false\n",
        "\tdescription: File manager (cwd)\n\tdispatcher: HL.Dispatcher(exec_cmd)\n\targ: omarchy-launch-files-cwd\n\n",
    );
    assert_eq!(
        descriptions(binds),
        [
            Some("File manager".to_string()),
            Some("File manager (cwd)".to_string())
        ]
    );
}

#[test]
fn bindings_apply_only_to_an_omarchy_configuration() {
    let fixture = crate::backend::testdir::TestDir::new("hyprkeys-layout");
    let path = fixture.join("bindings.lua");
    assert_eq!(read(&path).unwrap(), None);
    for text in [
        "",
        "hl.bind('SUPER + F', hl.dsp.exec_cmd('thunar'))\n",
        "-- vanilla bindings\n",
    ] {
        fs::write(&path, text).unwrap();
        assert_eq!(read(&path).unwrap(), None);
    }
    for text in [OMARCHY_40, OMARCHY_45, USER_LINE, BEGIN, FLOAT_BEGIN] {
        fs::write(&path, text).unwrap();
        assert_eq!(read(&path).unwrap().as_deref(), Some(text));
    }
    fs::write(&path, "").unwrap();
    let dofile = r#"dofile((os.getenv("OMARCHY_PATH") or "/usr/share/omarchy") .. "/default/hypr/bootstrap.lua")"#;
    let require = r#"require("default.hypr.omarchy")"#;
    for call in [dofile, require] {
        fixture.file("hyprland.lua", &format!("  -- {call}\n"));
        assert_eq!(read(&path).unwrap(), None);
        fixture.file("hyprland.lua", call);
        assert_eq!(read(&path).unwrap().as_deref(), Some(""));
    }
    fs::write(&path, [0xff]).unwrap();
    assert!(read(&path).unwrap_err().contains("could not be read"));
}

#[test]
fn an_omarchy_loader_does_not_hide_missing_bindings_or_a_loader_read_error() {
    let fixture = crate::backend::testdir::TestDir::new("hyprkeys-loader-errors");
    let bindings = fixture.join("bindings.lua");
    let loader = fixture.file("hyprland.lua", r#"require("default.hypr.omarchy")"#);
    let missing = read(&bindings).unwrap_err();
    assert!(missing.starts_with(&format!("{} could not be read: ", bindings.display())));
    assert!(missing.ends_with("Omarchy keeps the key bindings there."));
    fs::write(&loader, [0xff]).unwrap();
    let invalid = read(&bindings).unwrap_err();
    assert!(invalid.starts_with(&format!("{} could not be read: ", loader.display())));
}
