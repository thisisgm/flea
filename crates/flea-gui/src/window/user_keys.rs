//! The user's key file (`$XDG_CONFIG_HOME/flea/keys.toml`): read at start and on change, consulted after the key table leaves a listing key unbound, and before it where an entry's `replaces` takes the chord.
use crate::state::Shell;
use flea::{
    jsondoc::Json,
    keys::user::{self, UserBinding},
    ui_logic_plugin_settings::{contributions, store, wire::Plugin},
    ui_logic_settings_pages::pages::{user_binding_refusals, UserKeyFacts},
};
use gpui::{Context, KeyDownEvent, Modifiers, Task, Window};
use std::{
    io::Read,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

#[path = "user_keys_layout.rs"]
pub(crate) mod layout;

#[cfg(test)]
#[path = "user_keys_test_fixture.rs"]
pub(crate) mod test_fixture;

#[cfg(test)]
#[path = "user_keys_projection_tests.rs"]
mod projection_tests;

#[path = "user_keys_follow.rs"]
mod follow;

#[path = "user_keys_goto.rs"]
mod goto;

// Failed reads retry even when a permission repair leaves coarse filesystem timestamps unchanged.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Stamp {
    Absent,
    Blocked,
    Retry,
    File {
        inode: u64,
        size: u64,
        changed: (i64, i64),
        mode: u32,
    },
}

#[derive(Default)]
pub(crate) struct Join {
    pub(crate) facts: UserKeyFacts,
    pub(crate) path: Option<PathBuf>,
    stamp: Option<Stamp>,
    pub(crate) said: Vec<String>,
    watch: Option<Task<()>>,
    pub(crate) layout: layout::Cache,
    layout_watch: Option<gpui::Subscription>,
}

/// What a bound key runs: a built-in action from the key table, a plugin action's `plugin:action` id, or a goto entry's folder as written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Bound {
    Builtin(&'static str),
    Plugin(String),
    Goto(String),
}

type KeyRead = Option<(Option<Stamp>, user::UserKeys)>;

pub(super) fn read(path: &Path, last: Option<Stamp>) -> KeyRead {
    let problem = |detail: String| user::UserKeys {
        bindings: Vec::new(),
        problems: vec![user::Problem { line: 0, detail }],
    };
    let metadata = match std::fs::metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            let stamp = Some(Stamp::Absent);
            return (stamp != last).then(|| (stamp, user::UserKeys::default()));
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotADirectory => {
            // DirWake already watches the parent of the blocking path component.
            let stamp = Some(Stamp::Blocked);
            return (stamp != last).then(|| (stamp, problem(format!("metadata: {error}"))));
        }
        Err(error) => return Some((Some(Stamp::Retry), problem(format!("metadata: {error}")))),
    };
    let stamp = Some(Stamp::File {
        inode: metadata.ino(),
        size: metadata.size(),
        changed: (metadata.ctime(), metadata.ctime_nsec()),
        mode: metadata.mode(),
    });
    if stamp == last {
        return None;
    }
    let mut text = String::new();
    // The shared regular-file open is nonblocking even if the checked path becomes a FIFO.
    let result = flea::backend::regfile::open_if_regular(path, 0).and_then(|file| {
        file.take(user::MAX_BYTES as u64 + 1)
            .read_to_string(&mut text)
    });
    let keys = match result {
        Ok(_) => user::parse(&text),
        Err(error) => return Some((Some(Stamp::Retry), problem(format!("read: {error}")))),
    };
    Some((stamp, keys))
}

/// Each switched-on plugin's menu actions, started or not: a bound key starts its plugin the way `flea --action` does.
pub(crate) fn plugin_actions(plugins: &[Plugin], data: &Json) -> Vec<(String, String, String)> {
    plugins
        .iter()
        .filter(|p| {
            p.enabled && p.failure.is_none() && store::enabled(data, &p.manifest.id, p.enabled)
        })
        .flat_map(|p| contributions::menu_actions(&p.manifest).unwrap_or_default())
        .map(|c| {
            (
                flea::ui_logic_custom_actions::plugins::leaf(&c),
                c.label,
                c.glyph,
            )
        })
        .collect()
}

impl Shell {
    /// A plugin action or goto key; a built-in one runs through the key table's own path instead.
    pub(crate) fn run_user_key(
        &mut self,
        bound: Bound,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !event.is_held {
            match bound {
                Bound::Plugin(id) => self.run_action(
                    &id,
                    crate::window::external_action::Waiting::none(),
                    window,
                    cx,
                ),
                Bound::Goto(path) => self.goto_key(&path, window, cx),
                // input.rs runs a built-in key through the key table and never hands it here.
                Bound::Builtin(action) => {
                    debug_assert!(false, "built-in {action} reached run_user_key")
                }
            }
        }
        cx.stop_propagation();
    }

    pub(crate) fn unbound_listing_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        if self.keyboard.context == flea::keys::Context::Listing
            && self.panes[self.focus_side]
                .as_ref()
                .is_some_and(|host| host.filter.shown.is_none())
            && crate::window::input::printable(event.keystroke.key_char.as_deref().unwrap_or(""))
        {
            let hint = flea::keys::presentation::hinted(
                &self.locale.catalog,
                "keys.hint.filter",
                self.key_preset(),
                "filter",
            );
            if !hint.is_empty() {
                self.status_messages(cx, |messages, now| {
                    messages.say(
                        &hint,
                        false,
                        "",
                        flea::ui_logic_status_feedback::status::Hint::None,
                        now,
                    )
                });
                cx.notify();
            }
            cx.stop_propagation();
        }
    }

    pub(crate) fn user_keys_listed(&mut self, line: &str) {
        if let Ok(flea::ui_logic_plugin_settings::wire::Reply::Listing(list)) =
            flea::ui_logic_plugin_settings::wire::parse(line)
        {
            self.user_keys.facts.catalog = Some(
                list.plugins
                    .iter()
                    .flat_map(|p| contributions::menu_actions(&p.manifest).unwrap_or_default())
                    .map(|c| flea::ui_logic_custom_actions::plugins::leaf(&c))
                    .collect(),
            );
        }
    }

    /// The bindings, the enabled plugin actions or the preset changed: refresh Settings > Keys and say each new refusal once on stderr.
    pub(crate) fn user_keys_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.project_user_keys(cx);
        let data = &self.launch.settings.data;
        let listed = self
            .plugins
            .host
            .as_ref()
            .map(|host| plugin_actions(&host.read(cx).plugins, data));
        self.user_keys.facts.plugins = listed.unwrap_or_default();
        if self.user_keys.facts.keys.has_plugin_bindings() {
            if self.user_keys.facts.catalog.is_none()
                && let Some(host) = &self.plugins.host
            {
                host.update(cx, |host, cx| host.refresh_on_demand(cx));
            }
            // A mime-limited plugin action is offered only once the menu's MIME table is read, so read it before the first press.
            self.load_menu_mimes(window, cx);
        }
        let preset = self.key_preset().to_owned();
        self.user_keys.resolve(&preset);
        let facts = &self.user_keys.facts;
        let path = self
            .user_keys
            .path
            .as_ref()
            .map_or_else(String::new, |p| p.display().to_string());
        let mut lines: Vec<String> = user_binding_refusals(facts, &preset)
            .iter()
            .map(|text| format!("flea: {path}: {}", text.resolve(&self.locale.catalog)))
            .collect();
        lines.extend(
            facts
                .keys
                .problems
                .iter()
                .map(|p| format!("flea: {path}:{}: {}", p.line, p.detail)),
        );
        for line in lines
            .iter()
            .filter(|line| !self.user_keys.said.contains(line))
        {
            eprintln!("{line}");
        }
        self.user_keys.said = lines;
        self.sync_settings_user_keys(cx);
        if self.surfaces[self.focus_side].hero.is_some() {
            cx.notify();
        }
    }

    pub(crate) fn sync_settings_user_keys(&mut self, cx: &mut Context<Self>) {
        let facts = self.user_keys.facts.clone();
        if let Some(view) = &self.settings.panel {
            view.update(cx, |view, cx| {
                if view.panel.user_keys.as_ref() != Some(&facts) {
                    view.panel.user_keys = Some(facts);
                    view.panel.rebuild();
                    cx.notify();
                }
            });
        }
    }

    pub(crate) fn key_preset(&self) -> &str {
        self.launch
            .settings
            .data
            .get("keys")
            .and_then(flea::jsondoc::Json::as_str)
            .unwrap_or("default")
    }

    /// The user's binding for a listing key the table left unbound, tried in the key table's own input order.
    pub(crate) fn user_key(
        &self,
        preset: &str,
        event: &KeyDownEvent,
        held: Modifiers,
    ) -> Option<Bound> {
        let facts = &self.user_keys.facts;
        if facts.keys.bindings.is_empty() || self.keyboard.composing(event) {
            return None;
        }
        let verdicts = facts.current_verdicts(preset)?;
        let declares = |id: &str| facts.declares(id);
        let found: Option<&UserBinding> = crate::window::input::event_inputs(event, held)
            .into_iter()
            .flatten()
            .find_map(|input| facts.keys.find(preset, input, &declares, verdicts));
        found.and_then(bound)
    }

    /// A user entry taking a listing key from `dispatched` (`replaces`), `Some(None)` for a Remove entry, else None.
    pub(crate) fn user_override(
        &self,
        preset: &str,
        event: &KeyDownEvent,
        held: Modifiers,
        dispatched: &str,
    ) -> Option<Option<Bound>> {
        let facts = &self.user_keys.facts;
        if facts.keys.bindings.is_empty() || self.keyboard.composing(event) {
            return None;
        }
        let verdicts = facts.current_verdicts(preset)?;
        let declares = |id: &str| facts.declares(id);
        let found = crate::window::input::event_inputs(event, held)
            .into_iter()
            .flatten()
            .find_map(|input| {
                facts
                    .keys
                    .find_override(preset, input, dispatched, &declares, verdicts)
            })?;
        Some(found.and_then(bound))
    }
}

fn bound(binding: &UserBinding) -> Option<Bound> {
    if binding.is_plugin() {
        Some(Bound::Plugin(binding.action.clone()))
    } else if let Some(path) = binding.goto() {
        Some(Bound::Goto(path.to_owned()))
    } else {
        user::builtin(&binding.action).map(Bound::Builtin)
    }
}
