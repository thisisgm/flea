// Wire parsing, localized kind plural formatting, and refusal mapping for the Properties card.
use crate::i18n::I18n;
use crate::jsondoc::Json;

/// The eight multi-select kind buckets the backend counts, in board display order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KindBucket {
    Folder,
    Link,
    Text,
    Image,
    Video,
    Audio,
    File,
    Special,
}

pub const KIND_ORDER: [(&str, KindBucket); 8] = [
    ("folder", KindBucket::Folder),
    ("link", KindBucket::Link),
    ("text", KindBucket::Text),
    ("image", KindBucket::Image),
    ("video", KindBucket::Video),
    ("audio", KindBucket::Audio),
    ("file", KindBucket::File),
    ("special", KindBucket::Special),
];

impl KindBucket {
    pub fn key(self) -> &'static str {
        match self {
            Self::Folder => "dialogs.file.properties.kinds_folder",
            Self::Link => "dialogs.file.properties.kinds_link",
            Self::Text => "dialogs.file.properties.kinds_text",
            Self::Image => "dialogs.file.properties.kinds_image",
            Self::Video => "dialogs.file.properties.kinds_video",
            Self::Audio => "dialogs.file.properties.kinds_audio",
            Self::File => "dialogs.file.properties.kinds_file",
            Self::Special => "dialogs.file.properties.kinds_special",
        }
    }
}

pub(super) fn text(reply: &Json, key: &str) -> String {
    reply
        .get(key)
        .and_then(Json::as_str)
        .unwrap_or("")
        .to_string()
}

pub(super) fn number(reply: &Json, key: &str) -> f64 {
    reply
        .get(key)
        .and_then(Json::as_f64)
        .filter(|n| n.is_finite())
        .unwrap_or(0.)
}

/// Parses an unsigned integer field without f64 precision loss above 2^53.
pub(super) fn u64_field(reply: &Json, key: &str) -> u64 {
    let Some(value) = reply.get(key) else {
        return 0;
    };
    if let Some(exact) = value.as_u64() {
        return exact;
    }
    value
        .as_f64()
        .filter(|n| n.is_finite() && *n >= 0.)
        .map_or(0, |n| n as u64)
}

/// Parses a signed integer field without f64 precision loss.
pub(super) fn i64_opt(reply: &Json, key: &str) -> Option<i64> {
    let value = reply.get(key)?;
    if let Some(exact) = value.as_i64() {
        return Some(exact);
    }
    value.as_f64().filter(|n| n.is_finite()).map(|n| n as i64)
}

pub(super) fn flag(reply: &Json, key: &str) -> bool {
    reply.get(key).and_then(Json::as_bool) == Some(true)
}

pub(super) fn parse_kind_counts(reply: &Json) -> Vec<(KindBucket, u64)> {
    let Some(counts) = reply.get("kindCounts").filter(|v| v.as_object().is_some()) else {
        return Vec::new();
    };
    KIND_ORDER
        .iter()
        .filter_map(|&(wire, bucket)| {
            let count = u64_field(counts, wire);
            (count > 0).then_some((bucket, count))
        })
        .collect()
}

pub(super) fn format_kind_counts(i18n: &I18n, counts: &[(KindBucket, u64)]) -> String {
    counts
        .iter()
        .filter(|(_, count)| *count > 0)
        .map(|(bucket, count)| i18n.trn_u64(bucket.key(), *count))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Maps backend refusal sentences to localized text.
pub fn refusal_from_reply(i18n: &I18n, reply: &Json) -> String {
    let error = reply.get("error").and_then(Json::as_str).unwrap_or("");
    refusal(i18n, error)
}

/// A refusal the backend names by its fixed sentence, mapped to the card's own words; any other text stays the backend's.
pub fn refusal(i18n: &I18n, error: &str) -> String {
    const KNOWN: [(&str, &str); 9] = [
        (
            "The selected items stopped answering.",
            "dialogs.file.properties.err_stopped",
        ),
        (
            "Selected items changed; reopen the menu.",
            "dialogs.file.properties.err_items_changed",
        ),
        (
            "Selected item moved or disappeared; reopen the menu.",
            "dialogs.file.properties.err_moved",
        ),
        (
            "Selected item changed; reopen the menu.",
            "dialogs.file.properties.err_item_changed",
        ),
        (
            "Could not format the selected items' modification dates.",
            "dialogs.file.properties.err_dates",
        ),
        (
            "The selected items are too large to total.",
            "dialogs.file.properties.err_total",
        ),
        (
            "A menu request is still running; try again when it finishes.",
            "dialogs.file.properties.err_running",
        ),
        (
            "Menu request cancelled.",
            "dialogs.file.properties.err_cancelled",
        ),
        (
            "The menu stopped answering; reopen this window.",
            "dialogs.file.properties.err_menu_stopped",
        ),
    ];
    if let Some(mount) = error.strip_suffix(" is not responding.")
        && !mount.is_empty()
    {
        let shown = crate::bytename::display(mount);
        return i18n.tr_args("dialogs.file.properties.err_not_responding", &[&shown]);
    }
    match KNOWN.iter().find(|(sentence, _)| *sentence == error) {
        Some((_, key)) => i18n.tr(key),
        None if error.is_empty() => i18n.tr("dialogs.file.properties.err_generic"),
        None => error.to_string(),
    }
}
