// Multi-item Properties summary, progressive merge, and request wire builders.
use super::format::{flag, format_kind_counts, i64_opt, parse_kind_counts, text, u64_field};
use super::{pair, tail, KindBucket, Label, Line, Name, Pair};
use crate::i18n::I18n;
use crate::jsondoc::Json;

/// The several-item reply: structured kinds, shared parent, combined bytes and modified extrema.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Several {
    pub kinds: String,
    pub kind_counts: Vec<(KindBucket, u64)>,
    pub parent: String,
    pub bytes: u64,
    pub newest: String,
    pub oldest: String,
    pub newest_epoch: Option<i64>,
    pub oldest_epoch: Option<i64>,
    pub partial: bool,
    pub done: bool,
    pub cancelled: bool,
}

impl Several {
    pub fn from_reply(reply: &Json) -> Self {
        Self {
            kinds: text(reply, "kinds"),
            kind_counts: parse_kind_counts(reply),
            parent: text(reply, "parent"),
            bytes: u64_field(reply, "bytes"),
            newest: text(reply, "newest"),
            oldest: text(reply, "oldest"),
            newest_epoch: i64_opt(reply, "newestEpoch").filter(|&ts| ts != 0),
            oldest_epoch: i64_opt(reply, "oldestEpoch").filter(|&ts| ts != 0),
            partial: flag(reply, "partial"),
            done: flag(reply, "done"),
            cancelled: flag(reply, "cancelled"),
        }
    }
}

fn keep_text(next: String, prev: &str) -> String {
    if next.is_empty() {
        prev.to_owned()
    } else {
        next
    }
}

/// Folds a follow-up aggregate reply without losing metadata or regressing a floor; terminal state is absorbing.
pub fn next_several(prev: &Several, reply: &Json) -> Several {
    if prev.done || prev.cancelled {
        return prev.clone();
    }
    let next = Several::from_reply(reply);
    Several {
        kinds: keep_text(next.kinds, &prev.kinds),
        kind_counts: if next.kind_counts.is_empty() {
            prev.kind_counts.clone()
        } else {
            next.kind_counts
        },
        parent: keep_text(next.parent, &prev.parent),
        bytes: prev.bytes.max(next.bytes),
        newest: keep_text(next.newest, &prev.newest),
        oldest: keep_text(next.oldest, &prev.oldest),
        newest_epoch: next.newest_epoch.or(prev.newest_epoch),
        oldest_epoch: next.oldest_epoch.or(prev.oldest_epoch),
        partial: prev.partial || next.partial,
        done: next.done,
        cancelled: next.cancelled,
    }
}

/// Kinds, optional shared Location, Combined, Newest and Oldest; unavailable fields are omitted rather than blank.
pub fn several_pairs(i18n: &I18n, several: &Several) -> Vec<Pair> {
    let exact = several.done && !several.partial;
    let locale = i18n.locale();
    let size_text = if exact {
        locale.format_size(several.bytes)
    } else {
        locale.format_size_floor(several.bytes)
    };
    let combined = Line {
        value: if !exact && several.bytes == 0 {
            i18n.tr("dialogs.file.properties.unknown")
        } else if exact {
            i18n.tr_args(
                "dialogs.file.properties.size",
                &[&size_text, &locale.format_u64(several.bytes)],
            )
        } else {
            i18n.tr_args("dialogs.file.properties.combined_floor", &[&size_text])
        },
        tail: tail(i18n, !several.done),
    };
    let mut out = Vec::with_capacity(5);
    let kinds = if !several.kind_counts.is_empty() {
        format_kind_counts(i18n, &several.kind_counts)
    } else {
        several.kinds.clone()
    };
    if !kinds.is_empty() {
        out.push(pair(Label::Kinds, kinds));
    }
    if !several.parent.is_empty() {
        out.push(pair(Label::Location, several.parent.clone()));
    }
    out.push(Pair {
        name: Name::Own(Label::Combined),
        line: combined,
    });
    let newest = several
        .newest_epoch
        .and_then(|ts| locale.format_date(ts))
        .or_else(|| (!several.newest.is_empty()).then(|| several.newest.clone()));
    if let Some(newest) = newest {
        out.push(pair(Label::Newest, newest));
    }
    let oldest = several
        .oldest_epoch
        .and_then(|ts| locale.format_date(ts))
        .or_else(|| (!several.oldest.is_empty()).then(|| several.oldest.clone()));
    if let Some(oldest) = oldest {
        out.push(pair(Label::Oldest, oldest));
    }
    out
}

pub fn properties_request(id: u64) -> String {
    format!(r#"{{"c":"menuaction","op":"properties","id":{id}}}"#)
}

pub fn contents_request(id: u64) -> String {
    format!(r#"{{"c":"menuaction","op":"contents","id":{id}}}"#)
}

pub fn facts_request(id: u64) -> String {
    format!(r#"{{"c":"menuaction","op":"facts","id":{id}}}"#)
}

/// The snapshot that captures the selection before Properties asks; it names the listing its rows were read from, as the menu's does.
pub fn snapshot_request(id: u64, listing: usize, rows: &[usize], cursor: usize) -> String {
    let rows: Vec<String> = rows.iter().map(usize::to_string).collect();
    format!(
        r#"{{"c":"menuaction","op":"snapshot","id":{id},"listing":{listing},"rows":[{}],"cursor":{cursor}}}"#,
        rows.join(",")
    )
}
