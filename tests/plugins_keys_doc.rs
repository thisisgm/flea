use flea::keys::user::{self, Verdict};
use flea::keys::PRESETS;
use flea::ui_logic_plugin_settings::{contributions, manifest};

const GUIDE: &str = include_str!("../PLUGINS.md");
const CHECKSUMS: &str = include_str!("../examples/plugins/checksums/manifest.json");

fn binding_example(guide: &str, name: &str) -> String {
    let start = guide
        .find(&format!("```toml keys={name}\n"))
        .expect("the guide has a keys.toml example");
    let body = &guide[start..];
    let body = &body[body.find('\n').unwrap() + 1..];
    body[..body.find("```").expect("the example fence closes")].to_owned()
}

#[test]
fn the_guide_binding_names_the_example_plugin_action_and_is_live_in_every_preset() {
    let keys = user::parse(&binding_example(GUIDE, "keys.toml"));
    assert_eq!(keys.problems, Vec::new());
    assert_eq!(keys.bindings.len(), 1);
    let checksums = manifest::parse(CHECKSUMS, false).unwrap();
    let declared: Vec<String> = contributions::menu_actions(&checksums)
        .unwrap()
        .iter()
        .map(flea::ui_logic_custom_actions::plugins::leaf)
        .collect();
    assert!(declared.contains(&keys.bindings[0].action), "{declared:?}");
    let projection = user::Projection {
        modifiers: vec![flea::keys::CONTROL | flea::keys::SHIFT],
        samples: vec![user::Sample::new([
            Some(flea::keys::Input {
                key: "k",
                text: "",
                modifiers: flea::keys::CONTROL | flea::keys::SHIFT,
            }),
            None,
        ])
        .unwrap()],
    };
    for preset in PRESETS {
        assert_eq!(
            keys.verdicts(preset, &|id| declared.iter().any(|d| d == id), &projection),
            vec![Verdict::Live],
            "{preset}"
        );
        assert_eq!(
            keys.verdicts(preset, &|_| false, &projection),
            vec![Verdict::Inactive],
            "{preset} without the plugin"
        );
    }
}

#[test]
fn the_guide_folder_shortcut_is_a_user_action_and_is_live_in_the_default_preset() {
    let keys = user::parse(&binding_example(GUIDE, "goto"));
    assert!(keys.problems.is_empty(), "{:?}", keys.problems);
    assert_eq!(keys.bindings.len(), 1);
    assert_eq!(keys.bindings[0].action, "goto");
    assert_eq!(keys.bindings[0].path.as_deref(), Some("~/Downloads"));
    assert_eq!(flea::keys::actions::parse("goto"), None);
    let projection = user::Projection {
        modifiers: vec![flea::keys::CONTROL | flea::keys::SHIFT],
        samples: vec![user::Sample::new([Some(keys.bindings[0].input()), None]).unwrap()],
    };
    assert_eq!(
        keys.verdicts("default", &|_| false, &projection),
        vec![Verdict::Live]
    );
}

#[test]
fn the_folder_shortcut_rejects_nul_in_the_path() {
    let text = "[[ctrlshift]]\nkey = \"D\"\naction = \"goto\"\npath = \"/bad\0path\"\n";
    let keys = user::parse(text);
    assert!(keys.bindings.is_empty());
    assert!(keys.problems.iter().any(|problem| problem.line == 4));
}
