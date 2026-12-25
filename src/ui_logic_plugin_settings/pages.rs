//! The rows Settings draws for Plugins: the installed list, one plugin's page and the Add card's state.
use super::builtin;
use super::manifest::Invalid;
use super::wire::{Plugin, Source};
use crate::i18n::I18n;

mod access;
mod schema_rows;
pub use access::access_lines;
use schema_rows::schema_rows;

// One Settings row as plain data; the Settings host paints every kind in its own row look.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Row {
    // A heading; switch is a master checkbox with its on or off word, action a flat plus and caption on the title row.
    Group {
        id: String,
        label: String,
        switch: Option<bool>,
        action: Option<String>,
    },
    // The group rule alone, which sets the page's last row apart.
    Rule,
    // The muted line under the pane's title.
    Description {
        text: String,
    },
    // Why the plugin cannot run, in error ink under its description.
    Failure {
        text: String,
    },
    // A plugin in the installed list: its mark, name, enable checkbox and chevron, with a state word in error ink when it failed.
    Plugin {
        id: String,
        name: String,
        glyph: String,
        mark: String,
        on: bool,
        failure: Option<String>,
    },
    Check {
        id: String,
        label: String,
        glyph: String,
        on: bool,
        available: bool,
    },
    // swatches is empty, or holds one optional #rrggbb dot per value.
    Choice {
        id: String,
        label: String,
        glyph: String,
        values: Vec<String>,
        labels: Vec<String>,
        swatches: Vec<Option<u32>>,
        selected: String,
        available: bool,
    },
    Number {
        id: String,
        label: String,
        value: i64,
        min: i64,
        max: i64,
        step: i64,
        unit: String,
        available: bool,
    },
    Field {
        id: String,
        label: String,
        glyph: String,
        value: String,
        placeholder: String,
        available: bool,
    },
    Hint {
        text: String,
    },
    // A muted fact, one per ACCESS entry, and the source line with its origin in the value column.
    Fact {
        text: String,
        value: String,
    },
    // A pressable row: its value in the value column, a chevron when Enter does something.
    Action {
        id: String,
        label: String,
        glyph: String,
        value: String,
        chevron: bool,
        available: bool,
    },
    // A pinned shelf entry, as the favourites list draws one.
    Favourite {
        id: String,
        label: String,
        path: String,
        glyph: String,
        error: String,
        available: bool,
    },
}

impl Row {
    pub fn id(&self) -> &str {
        match self {
            Row::Group { id, .. }
            | Row::Plugin { id, .. }
            | Row::Check { id, .. }
            | Row::Choice { id, .. }
            | Row::Number { id, .. }
            | Row::Field { id, .. }
            | Row::Action { id, .. }
            | Row::Favourite { id, .. } => id,
            Row::Rule
            | Row::Description { .. }
            | Row::Failure { .. }
            | Row::Hint { .. }
            | Row::Fact { .. } => "",
        }
    }

    // Rows the keyboard cursor stops on; headings stop only when they carry a switch or an action, and a greyed control never.
    pub fn focusable(&self) -> bool {
        match self {
            Row::Group { switch, action, .. } => switch.is_some() || action.is_some(),
            Row::Rule
            | Row::Description { .. }
            | Row::Failure { .. }
            | Row::Hint { .. }
            | Row::Fact { .. } => false,
            Row::Check { available, .. }
            | Row::Choice { available, .. }
            | Row::Number { available, .. }
            | Row::Field { available, .. }
            | Row::Favourite { available, .. }
            | Row::Action { available, .. } => *available,
            Row::Plugin { .. } => true,
        }
    }
}

// What the Update row shows; v0.3.12's Update Flea words.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Update {
    #[default]
    Idle,
    Checking,
    Current(String),
    Failed,
}

// The INSTALLED heading, whose Add Plugin opens the Add card.
pub const ADD_ID: &str = "plugins.installed";
pub const UPDATE_ID: &str = "plugins.update";
pub const REMOVE_ID: &str = "plugins.remove";

fn suffix(id: &str) -> &str {
    id.strip_prefix(super::manifest::RESERVED_PREFIX)
        .unwrap_or(id)
}

// A built-in's name and description are Flea's own words, so they follow Flea's catalogs.
pub fn name(plugin: &Plugin, i18n: &I18n) -> String {
    match plugin.source {
        Source::Builtin => i18n.tr(&format!(
            "plugins.builtin.{}.name",
            suffix(&plugin.manifest.id)
        )),
        _ => plugin.manifest.name.clone(),
    }
}

pub fn description(plugin: &Plugin, i18n: &I18n) -> String {
    match plugin.source {
        Source::Builtin => i18n.tr(&format!(
            "plugins.builtin.{}.description",
            suffix(&plugin.manifest.id)
        )),
        _ => plugin.manifest.description.clone(),
    }
}

pub fn failure_word(plugin: &Plugin, i18n: &I18n) -> Option<String> {
    let failure = plugin.failure.as_ref()?;
    Some(if failure.in_manifest() {
        i18n.tr("plugins.state.invalid")
    } else {
        i18n.tr("plugins.state.failed")
    })
}

// A refusal in words: its code picks the sentence, its detail fills the sentence.
pub fn sentence(error: &Invalid, i18n: &I18n) -> String {
    i18n.tr_args(&super::sentence_key(error.code), &[&error.detail])
}

pub fn list_rows(plugins: &[Plugin], i18n: &I18n) -> Vec<Row> {
    let mut rows = vec![Row::Group {
        id: ADD_ID.into(),
        label: i18n.tr("plugins.installed"),
        switch: None,
        action: Some(i18n.tr("plugins.add")),
    }];
    for p in plugins {
        rows.push(Row::Plugin {
            id: p.manifest.id.clone(),
            name: name(p, i18n),
            glyph: p.manifest.glyph.clone(),
            mark: p.mark_path.clone(),
            on: p.enabled,
            failure: failure_word(p, i18n),
        });
    }
    rows
}

fn update_value(update: &Update, i18n: &I18n) -> (String, bool) {
    match update {
        Update::Idle => (i18n.tr("plugins.update.check"), true),
        Update::Checking => (i18n.tr("plugins.update.checking"), false),
        Update::Current(version) => (i18n.tr_args("plugins.update.current", &[version]), true),
        Update::Failed => (i18n.tr("plugins.update.failed"), true),
    }
}

// The plugin's page: description, why it failed, its heading carrying the enable, its settings, ACCESS, SOURCE when added, and Back.
pub fn page_rows(plugin: &Plugin, update: &Update, i18n: &I18n) -> Vec<Row> {
    page_rows_with(plugin, update, None, i18n)
}

// The same page with the window's AirDrop facts, which only the AirDrop plugin's page draws.
pub fn page_rows_with(
    plugin: &Plugin,
    update: &Update,
    airdrop: Option<&super::airdrop::Page>,
    i18n: &I18n,
) -> Vec<Row> {
    page_rows_with_facts(plugin, update, airdrop, &super::flux::Page::default(), i18n)
}

pub fn page_rows_with_facts(
    plugin: &Plugin,
    update: &Update,
    airdrop: Option<&super::airdrop::Page>,
    flux: &super::flux::Page,
    i18n: &I18n,
) -> Vec<Row> {
    let mut rows = Vec::new();
    // A manifest Flea could not read describes nothing, and an empty line would stand as a blank strip.
    let text = description(plugin, i18n);
    if !text.is_empty() {
        rows.push(Row::Description { text });
    }
    rows.extend(plugin.failure.as_ref().map(|failure| Row::Failure {
        text: sentence(failure, i18n),
    }));
    let id = &plugin.manifest.id;
    let airdrop = airdrop.filter(|_| *id == builtin::AIRDROP);
    match (&plugin.shelf, airdrop) {
        (Some(input), _) => rows.extend(super::shelf::rows(input, i18n)),
        (None, Some(page)) => rows.extend(super::airdrop::rows(plugin, page, i18n)),
        _ => {
            rows.push(Row::Group {
                id: format!("{id}:enabled"),
                label: name(plugin, i18n),
                switch: Some(plugin.enabled),
                action: None,
            });
            if *id == builtin::FLUX {
                rows.extend(super::flux::rows(plugin, flux, i18n));
            } else if *id == builtin::TAILSCALE {
                rows.extend(super::tailscale::rows(schema_rows(plugin), i18n));
            } else {
                rows.extend(schema_rows(plugin));
            }
        }
    }
    let mut declared = plugin.manifest.access.clone();
    // The Shelf reads the download folder only while its own row is on, so the list says so only then.
    if plugin.shelf.as_ref().is_some_and(|input| input.downloads) {
        declared.push("shelf:downloads".into());
    }
    let access = access_lines(&declared, i18n);
    if !access.is_empty() {
        rows.push(Row::Group {
            id: "plugins.access".into(),
            label: i18n.tr("plugins.access.heading"),
            switch: None,
            action: None,
        });
        rows.extend(access.into_iter().map(|text| Row::Fact {
            text,
            value: String::new(),
        }));
    }
    if airdrop.is_some() {
        rows.extend(super::airdrop::credit_rows(i18n));
    }
    let origin = match &plugin.source {
        Source::Git(origin) | Source::Folder(origin) => Some(origin.as_str()),
        Source::Builtin | Source::Bundled | Source::Unknown => None,
    };
    if plugin.source == Source::Bundled {
        rows.push(Row::Fact {
            text: i18n.tr("plugins.source.heading"),
            value: i18n.tr("settings.choice.icons_builtin"),
        });
    }
    let removable = !matches!(plugin.source, Source::Builtin | Source::Bundled);
    if let Some(origin) = origin {
        rows.push(Row::Group {
            id: "plugins.source".into(),
            label: i18n.tr("plugins.source.heading"),
            switch: None,
            action: None,
        });
        if !origin.is_empty() {
            rows.push(Row::Fact {
                text: i18n.tr("plugins.source.from"),
                value: shown_origin(origin),
            });
        }
        if matches!(plugin.source, Source::Git(_)) {
            let (value, chevron) = update_value(update, i18n);
            rows.push(Row::Action {
                id: UPDATE_ID.into(),
                label: i18n.tr("plugins.update.label"),
                glyph: "download".into(),
                value,
                chevron,
                available: true,
            });
        }
    } else if removable {
        // A folder nobody recorded an origin for says nothing under SOURCE, so the rule alone sets Remove apart.
        rows.push(Row::Rule);
    }
    if removable {
        rows.push(Row::Action {
            id: REMOVE_ID.into(),
            label: i18n.tr("plugins.remove.label"),
            glyph: String::new(),
            value: String::new(),
            chevron: false,
            available: true,
        });
    }
    rows
}

// Sample input: "https://github.com/mtorvik/flea-checksums.git" shows as "github.com/mtorvik/flea-checksums".
pub fn shown_origin(origin: &str) -> String {
    let bare = origin.split_once("://").map_or(origin, |(_, rest)| rest);
    let bare = bare
        .strip_prefix("git@")
        .map(|r| r.replacen(':', "/", 1))
        .unwrap_or_else(|| bare.to_string());
    bare.trim_end_matches('/')
        .trim_end_matches(".git")
        .to_string()
}

// The plugins whose rows, rail sections and send targets other surfaces draw: enabled and started; any other draws nothing.
pub fn contributing(plugins: &[Plugin]) -> impl Iterator<Item = &Plugin> {
    plugins.iter().filter(|p| p.enabled && p.failure.is_none())
}

pub fn is_builtin(plugin: &Plugin) -> bool {
    builtin::is_builtin(&plugin.manifest.id)
}

// The Add card: Add is the default and stays unavailable until something is typed.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AddCard {
    pub text: String,
    pub busy: bool,
    pub error: Option<String>,
}

impl AddCard {
    pub fn can_add(&self) -> bool {
        !self.busy && !self.text.trim().is_empty()
    }
}
