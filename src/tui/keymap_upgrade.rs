use super::{spell, supported, Key, Map};
use flea::keys::{self, user, Context, Frontend, Input, Match};

impl Map {
    pub(crate) fn load_configured() -> Self {
        let mut map = Self::load();
        if let Ok(config) = flea::userfile::config_home()
            && let Ok(user::write::Seen::Text(text)) = user::write::seen(&config.join(user::FILE))
        {
            map.user = user::parse(&text);
        }
        map
    }

    pub(super) fn upgraded(
        &self,
        key: &Key,
        preset: &str,
        builtin: &str,
    ) -> Option<&user::UserBinding> {
        if self.user.bindings.is_empty() {
            return None;
        }
        let modifiers = match key.mods.as_str() {
            "" => 0,
            "shift" => keys::SHIFT,
            "ctrl" => keys::CONTROL,
            "ctrlshift" => keys::CONTROL | keys::SHIFT,
            _ => return None,
        };
        let input = Input {
            key: &key.name,
            text: &key.text,
            modifiers,
        };
        // The GUI table identifies the chords introduced in the upgrade.
        let Match::Action(added) = keys::lookup(preset, Context::Listing, Frontend::Gui, input)
        else {
            return None;
        };
        if !user::upgrade_default(added) {
            return None;
        }
        // Terminal N still defaults to New Folder outside Jump, but an existing N binding wins in both contexts.
        if !builtin.is_empty() && !user::upgrade_default(builtin)
            && (builtin, added) != ("newFolder", "prevJumpMatch")
        {
            return None;
        }
        self.user.bindings.iter().find(|binding| {
            (binding.preset == "all" || binding.preset == preset)
                && binding.replaces.is_none()
                && binding.matches(input)
                && supported(&binding.action)
        })
    }

    pub(super) fn upgrade_chord(
        &self,
        action: &str,
        preset: &str,
        context: &str,
        keep: fn(&Key) -> bool,
    ) -> Option<String> {
        if context != "listing" {
            return None;
        }
        self.user
            .bindings
            .iter()
            .filter(|binding| binding.action == action)
            .find_map(|binding| {
                let key = match binding.mods {
                    "text" => Key::character(binding.key.chars().next()?, ""),
                    "none" => Key::named(&binding.key, ""),
                    mods => Key::named(&binding.key, mods),
                };
                let builtin = self.builtin_in_context(&key, preset, context);
                (keep(&key) && self.upgraded(&key, preset, &builtin) == Some(binding))
                    .then(|| spell(&key, &binding.key))
            })
    }
}

#[test]
fn upgraded_shortcuts_keep_their_actions_in_all_presets() {
    let mut map = Map::load();
    map.user = user::parse(include_str!("../../tests/fixtures/shortcut-upgrade.toml"));
    for preset in keys::PRESETS {
        for (key, action) in [
            (Key::character('n', ""), "duplicate"),
            (Key::character('N', "shift"), "duplicate"),
            (Key::character('N', ""), "duplicate"),
            (Key::character(';', ""), "newFolder"),
            (Key::named("J", "ctrl"), "duplicate"),
            (Key::named("P", "ctrlshift"), "newFolder"),
        ] {
            assert_eq!(map.action(&key, preset), action, "{preset} {key:?}");
            if matches!(key.text.as_str(), "n" | "N") {
                assert_eq!(map.in_context(&key, preset, "jump"), action, "active jump: {preset} {key:?}");
            }
        }
    }
}
