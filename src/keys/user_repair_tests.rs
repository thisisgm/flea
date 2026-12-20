//! A planned key edit is proven before it is written, a mirrored window is read as dispatch reads it, and each folder jump is a row of its own.
use super::test_projection::projection;
use super::write::{apply, Change};
use super::*;
use crate::keys::{Input, CONTROL, SHIFT};

fn none(_: &str) -> bool {
    false
}

fn input(key: &'static str, text: &'static str, modifiers: u8) -> Input<'static> {
    Input {
        key,
        text,
        modifiers,
    }
}

fn verdicts(text: &str) -> Vec<Verdict> {
    parse(text).verdicts("default", &none, &projection())
}

// The check the sheet makes before it offers or writes `change`: the file it would leave, read back and resolved.
fn holds(text: &str, change: &Change) -> bool {
    let after = apply(text, change).expect("apply");
    parse(text).holds(change, &verdicts(text), &verdicts(&after))
}

#[test]
fn a_move_onto_a_letter_holds_only_as_the_character_it_types() {
    // Settings answers alt-k. The person moves it onto g, which the preset gives cursorFirst.
    let text = "[[alt]]\nkey = \"K\"\naction = \"settings\"\n";
    let keys = parse(text);
    let standing = verdicts(text);
    assert_eq!(standing, [Verdict::Live]);
    let press = [Some(input("g", "g", 0)), None];
    let (chord, stroke) = keys.chord("default", press, "settings", &standing);
    assert_eq!(chord, Chord::Preset("cursorFirst", None));
    let plan = |stroke: &Stroke| {
        let mut change = keys.add_key(stroke, "settings", &chord).expect("add");
        change.drop.push(0);
        change
    };
    // A hand-written physical entry can replace cursorFirst and leave cursorLast alone. The recorder detects
    // the other case so it writes the exact character that was pressed.
    let by_key = plan(&stroke.expect("stroke"));
    let after = apply(text, &by_key).expect("apply");
    assert_eq!(verdicts(&after), [Verdict::Replaces("cursorFirst")]);
    assert!(projection().has_caps_conflict("default", &parse(&after).bindings[0]));
    // The character names one case, so the same move holds and g alone runs Settings.
    let typed = Stroke::typed(input("g", "g", 0)).expect("typed");
    assert_eq!((typed.mods, typed.key.as_str()), ("text", "g"));
    let by_text = plan(&typed);
    assert!(holds(text, &by_text));
    let after = apply(text, &by_text).expect("apply");
    assert_eq!(verdicts(&after), [Verdict::Replaces("cursorFirst")]);
    let planned = parse(&after);
    assert!(!projection().has_caps_conflict("default", &planned.bindings[0]));
    let runs = |text| {
        let found = planned.find_override(
            "default",
            input("g", text, 0),
            "cursorFirst",
            &none,
            &verdicts(&after),
        );
        found.flatten().map(|binding| binding.action.as_str())
    };
    assert_eq!(runs("g"), Some("settings"));
    assert_eq!(runs("G"), None);
}

#[test]
fn only_a_character_typed_without_ctrl_alt_or_super_makes_a_text_stroke() {
    let typed = |input| Stroke::typed(input).map(|stroke| stroke.key);
    assert_eq!(typed(input("g", "G", SHIFT)).as_deref(), Some("G"));
    assert_eq!(typed(input("c", "c", CONTROL)), None);
    assert_eq!(typed(input("F5", "", 0)), None);
    assert_eq!(typed(input("Return", "\r", 0)), None);
}

#[test]
fn a_change_holds_while_what_it_writes_answers_and_nothing_that_answered_stops() {
    let keys = parse("[[ctrl]]\nkey = \"E\"\naction = \"settings\"\n[[ctrl]]\nkey = \"C\"\naction = \"rename\"\n");
    let add = |key: &str| Change {
        add: vec![write::NewEntry {
            stroke: Stroke::new(key, CONTROL).expect("stroke"),
            action: "trash".into(),
            replaces: None,
        }],
        ..Change::default()
    };
    let (live, taken) = (Verdict::Live, Verdict::Taken("copy"));
    let was = [live.clone(), taken.clone()];
    let holds = |change: &Change, now: &[Verdict]| keys.holds(change, &was, now);
    // The refused ctrl-c entry stays refused: it never worked, so the edit loses nothing.
    assert!(holds(
        &add("F11"),
        &[live.clone(), taken.clone(), live.clone()]
    ));
    // The entry the edit adds must answer.
    assert!(!holds(
        &add("F11"),
        &[live.clone(), taken.clone(), Verdict::Repeated]
    ));
    assert!(!holds(
        &add("F11"),
        &[live.clone(), taken.clone(), Verdict::Unavailable]
    ));
    // An entry that answered must still answer.
    assert!(!holds(
        &add("F11"),
        &[Verdict::Repeated, taken.clone(), live.clone()]
    ));
    // A dropped entry is not asked to stand, and a Remove entry stands as it is.
    let dropped = Change {
        drop: vec![0],
        ..add("F11")
    };
    assert!(holds(&dropped, &[taken.clone(), live.clone()]));
    assert!(holds(&dropped, &[taken.clone(), Verdict::Removed("copy")]));
    // An entry given `replaces` must answer from then on.
    let amended = Change {
        replace: vec![(1, "copy".into())],
        ..Change::default()
    };
    assert!(holds(&amended, &[live.clone(), Verdict::Replaces("copy")]));
    assert!(!holds(&amended, &[live.clone(), taken.clone()]));
    // Verdicts for another file prove nothing.
    assert!(!holds(&add("F11"), &[live.clone(), taken]));
    let short = std::slice::from_ref(&live);
    assert!(!keys.holds(&add("F11"), short, &was));
}

#[test]
fn a_mirrored_window_offers_and_resolves_the_action_its_key_press_runs() {
    let keys = UserKeys::default();
    let left = [Some(input("Left", "", 0)), None];
    let right = [Some(input("Right", "", 0)), None];
    // Left runs parent. A mirrored window reads Left as Right, so there it runs pageForward.
    let plain = keys.chord("default", left, "settings", &[]);
    assert_eq!(plain.0, Chord::Preset("parent", None));
    let (chord, stroke) = keys.chord_read("default", left, right, "settings", &[]);
    assert_eq!(chord, Chord::Preset("pageForward", None));
    // The entry holds the key that was pressed and the action that window took it from.
    let stroke = stroke.expect("stroke");
    assert_eq!(stroke.key, "Left");
    let change = keys.add_key(&stroke, "settings", &chord).expect("add");
    let planned = parse(&apply("", &change).expect("apply"));
    assert_eq!(planned.bindings[0].replaces.as_deref(), Some("pageForward"));
    let layout = |mirrored: bool| {
        let sample = |pressed: [Option<Input<'_>>; 2], other| {
            let read = if mirrored { other } else { pressed };
            Sample::new(pressed).expect("sample").read_as(read)
        };
        Projection {
            modifiers: vec![0],
            samples: vec![sample(left, right), sample(right, left)],
        }
    };
    // Resolved as each window dispatches: the mirrored one runs it, a plain one finds parent on the key.
    assert_eq!(
        planned.verdicts("default", &none, &layout(true)),
        [Verdict::Replaces("pageForward")]
    );
    assert_eq!(
        planned.verdicts("default", &none, &layout(false)),
        [Verdict::Taken("parent")]
    );
    // A stroke read as itself keeps no second reading.
    assert_eq!(
        Sample::new(left).map(|sample| sample.read_as(left)),
        Sample::new(left)
    );
}

#[test]
fn each_folder_jump_is_its_own_row_and_reset_takes_that_row_alone() {
    let text = "[[code]]\nkey = \"F6\"\naction = \"goto\"\npath = \"/alpha\"\n[[code]]\nkey = \"F7\"\naction = \"goto\"\npath = \"/beta\"\n[[ctrl]]\nkey = \"E\"\naction = \"rename\"\nreplaces = \"settings\"\n";
    let keys = parse(text);
    assert_eq!(keys.bindings.len(), 3);
    let alpha = goto_row("/alpha");
    assert_eq!(keys.bindings[0].row_id(), alpha);
    assert_eq!(goto_path(&alpha), Some("/alpha"));
    assert_eq!(goto_path("goto"), None);
    assert_eq!(goto_path("gotoHome"), None);
    assert!(keys.touches(&alpha) && keys.touches(&goto_row("/beta")));
    assert!(!keys.touches("goto") && !keys.touches(&goto_row("/gamma")));
    assert_eq!(keys.reset_action(&alpha).drop, [0]);
    assert_eq!(keys.reset_action(&goto_row("/beta")).drop, [1]);
    // An entry belongs to its own action's row and to the row it took a key from.
    assert_eq!(keys.reset_action("rename").drop, [2]);
    assert_eq!(keys.reset_action("settings").drop, [2]);
    let left = parse(&apply(text, &keys.reset_action(&alpha)).expect("apply"));
    let rows: Vec<String> = left
        .bindings
        .iter()
        .map(|binding| binding.row_id().into_owned())
        .collect();
    assert_eq!(rows, [goto_row("/beta"), "rename".to_owned()]);
}
