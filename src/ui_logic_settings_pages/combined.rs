//! Settings choices backed by the existing, independently readable state leaves.
use super::{
    pages,
    rows::{choice, Row},
    Text,
};
use crate::jsondoc::Json;

struct Choice {
    group: Option<&'static str>,
    leaves: &'static [(&'static str, bool)],
    stops: &'static [(u8, &'static str)],
}

fn choice_for(id: &str) -> Option<Choice> {
    let (group, leaves, stops): (_, &[_], &[_]) = match id {
        "rememberPerFolder" => (
            None,
            &[("rememberSort", true), ("rememberViewPerFolder", false)],
            &[
                (0, "settings.choice.off"),
                (1, "keys.action.sortNext"),
                (2, "settings.section.view"),
                (3, "settings.choice.both"),
            ],
        ),
        "hiddenFiles" => (
            None,
            &[("hidden", false), ("hiddenLast", false)],
            &[
                (0, "settings.choice.off"),
                (1, "plugins.shelf.show"),
                (3, "settings.choice.show_last"),
            ],
        ),
        "wrapCursor" => (
            None,
            &[("wrapAtEnds", false), ("gridWrapRows", false)],
            &[
                (0, "settings.choice.off"),
                (1, "settings.row.wrap"),
                (2, "settings.choice.grid_rows"),
                (3, "settings.choice.both"),
            ],
        ),
        "places.sizesAndCounts" => (
            Some("places"),
            &[("driveSize", false), ("trashCount", false)],
            &[
                (0, "settings.choice.off"),
                (1, "settings.choice.drive_sizes"),
                (2, "settings.choice.trash_counts"),
                (3, "settings.choice.both"),
            ],
        ),
        "preview.externalThumbnails" => (
            Some("preview"),
            &[
                ("thumbUsb", true),
                ("thumbNetwork", false),
                ("thumbPhone", false),
            ],
            &[
                (0, "settings.choice.local"),
                (1, "settings.choice.local_usb"),
                (7, "dialogs.output.all"),
            ],
        ),
        _ => return None,
    };
    Some(Choice {
        group,
        leaves,
        stops,
    })
}

pub fn row(data: &Json, id: &str, label: &'static str, glyph: &'static str) -> Row {
    let Some(spec) = choice_for(id) else {
        let selected = if pages::is_true(data, &["places", "autoHide"]) {
            "auto"
        } else {
            pages::word(data, &["places", "rail"], "shown")
        };
        return choice(
            id,
            label,
            glyph,
            &["shown", "auto", "hidden"],
            &[
                "settings.choice.shown",
                "settings.places.auto_hide",
                "settings.choice.hidden",
            ],
            selected,
        );
    };
    let mut mask = spec
        .leaves
        .iter()
        .enumerate()
        .fold(0, |mask, (i, &(key, default))| {
            let owner = spec
                .group
                .map_or(data, |group| data.get(group).unwrap_or(&Json::Null));
            let on = owner.get(key).and_then(Json::as_bool).unwrap_or(default);
            mask | (u8::from(on) << i)
        });
    // Hidden-last has no effect while hidden files are off.
    if id == "hiddenFiles" && mask & 1 == 0 {
        mask = 0;
    }
    if id == "preview.externalThumbnails" {
        let labels: Vec<_> = (0..8).map(external_label).collect();
        return Row {
            id: id.into(),
            glyph,
            values: (0..8).map(|value| value.to_string()).collect(),
            value: labels[usize::from(mask)].clone(),
            labels,
            selected: mask.to_string(),
            ..Row::new(super::rows::Kind::Choice, Text::Key(label))
        };
    }
    let values: Vec<_> = spec
        .stops
        .iter()
        .map(|(mask, _)| mask.to_string())
        .collect();
    let keys: Vec<_> = values.iter().map(String::as_str).collect();
    let labels: Vec<_> = spec.stops.iter().map(|(_, label)| *label).collect();
    let mut row = choice(id, label, glyph, &keys, &labels, &mask.to_string());
    if !row.values.contains(&row.selected) {
        row.value = Text::Key("settings.choice.custom");
    }
    row
}

fn external_label(mask: u8) -> Text {
    match mask {
        0 => Text::Key("settings.choice.local"),
        1 => Text::Key("settings.choice.local_usb"),
        7 => Text::Key("dialogs.output.all"),
        _ => Text::List(
            std::iter::once(Text::Key("settings.choice.local"))
                .chain(
                    [
                        "preview.class.usb_title",
                        "preview.class.network_title",
                        "preview.class.phone_title",
                    ]
                    .into_iter()
                    .enumerate()
                    .filter(|(index, _)| mask & (1 << index) != 0)
                    .map(|(_, key)| Text::Key(key)),
                )
                .collect(),
        ),
    }
}

/// An Off re-selection retains the stored preference hidden by the Off state.
pub(super) fn keeps_dormant_hidden_last(id: &str, value: &str, data: &Json) -> bool {
    id == "hiddenFiles"
        && value == "0"
        && !pages::is_true(data, &["hidden"])
        && pages::is_true(data, &["hiddenLast"])
}

pub fn patch(id: &str, value: &str) -> Option<Json> {
    if id == "places.sidebar" {
        let fields = Json::Obj(vec![
            (
                "rail".into(),
                Json::Str(if value == "hidden" { "hidden" } else { "shown" }.into()),
            ),
            ("autoHide".into(), Json::Bool(value == "auto")),
        ]);
        return Some(Json::Obj(vec![("places".into(), fields)]));
    }
    let spec = choice_for(id)?;
    let mask = value.parse::<u8>().ok()?;
    let fields = Json::Obj(
        spec.leaves
            .iter()
            .enumerate()
            .map(|(index, &(key, _))| (key.into(), Json::Bool(mask & (1 << index) != 0)))
            .collect(),
    );
    Some(match spec.group {
        Some(group) => Json::Obj(vec![(group.into(), fields)]),
        None => fields,
    })
}
