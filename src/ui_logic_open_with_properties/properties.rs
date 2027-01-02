// The Properties card's facts: the single item's pairs in board order, a folder's walk, and the several-item summary.
#[path = "properties_format.rs"]
mod format;
#[path = "properties_several.rs"]
mod several;

pub use format::{refusal, refusal_from_reply, KindBucket};
use format::{flag, i64_opt, number, text, u64_field};
pub use several::{
    contents_request, facts_request, next_several, properties_request, several_pairs,
    snapshot_request, Several,
};

use crate::i18n::I18n;
use crate::jsondoc::Json;
use crate::ui_logic_preview_core::{meta, property};

/// The single-item `properties` reply.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Facts {
    pub path: String,
    pub kind: String,
    pub directory: bool,
    pub symlink: bool,
    pub target: String,
    /// Local confirmed link target existence: Some(true), Some(false) for confirmed missing, None when unknown or remote.
    pub target_exists: Option<bool>,
    pub target_unreadable: bool,
    pub bytes: u64,
    /// Unix epoch seconds; None when absent or epoch-0 sentinel.
    pub modified: Option<i64>,
    /// File creation timestamp (STATX_BTIME); None when unavailable.
    pub birth: Option<i64>,
    pub mode: String,
    pub owner: String,
    pub uid: u64,
    /// Empty when /etc/group does not list the gid.
    pub group: String,
    pub gid: u64,
    pub tags: Vec<String>,
    /// The photo object the reply read from the file's EXIF, kept as sent; None for null or a reply without one.
    pub photo: Option<Json>,
}

impl Facts {
    /// A reply without a tags key reads as untagged instead of failing.
    pub fn from_reply(reply: &Json) -> Self {
        Self {
            path: text(reply, "path"),
            kind: text(reply, "kind"),
            directory: flag(reply, "directory"),
            symlink: flag(reply, "symlink"),
            target: text(reply, "target"),
            target_exists: reply.get("targetExists").and_then(Json::as_bool),
            target_unreadable: flag(reply, "targetUnreadable"),
            bytes: u64_field(reply, "bytes"),
            modified: i64_opt(reply, "modified").filter(|&ts| ts != 0),
            birth: i64_opt(reply, "birth").filter(|&ts| ts > 0),
            mode: text(reply, "mode"),
            owner: text(reply, "owner"),
            uid: u64_field(reply, "uid"),
            group: text(reply, "group"),
            gid: u64_field(reply, "gid"),
            tags: reply
                .get("tags")
                .and_then(Json::as_array)
                .unwrap_or(&[])
                .iter()
                .filter_map(Json::as_str)
                .map(str::to_string)
                .collect(),
            photo: reply
                .get("photo")
                .filter(|photo| photo.as_object().is_some())
                .cloned(),
        }
    }

    /// The backend names a regular file "File", untranslated; only that kind has codecs or deferred photo facts, and the backend refuses the rest.
    pub fn asks_media(&self) -> bool {
        self.kind == "File"
    }
}

/// Sample input: {"op":"facts","id":9,"ok":true,"vcodec":"h264","acodec":"aac","bps":8100000,"make":"Canon","model":"Canon EOS R6","lens":"","shutter":[1,250],"fnumber":[28,10],"iso":400,"taken":"2026:09:12 18:31:00"}.
pub fn media(reply: &Json) -> property::Facts {
    property::Facts {
        ok: flag(reply, "ok") && !flag(reply, "cancelled"),
        vcodec: text(reply, "vcodec"),
        acodec: text(reply, "acodec"),
        bps: number(reply, "bps"),
        make: text(reply, "make"),
        model: text(reply, "model"),
        lens: text(reply, "lens"),
        shutter: meta::ratio(reply, "shutter"),
        fnumber: meta::ratio(reply, "fnumber"),
        iso: u64_field(reply, "iso").min(u64::from(u32::MAX)) as u32,
        taken: text(reply, "taken"),
    }
}

/// Until the facts reply lands, or when it is refused, the properties reply's own photo speaks alone, as v0.3.12 did.
pub fn media_pairs(
    i18n: &I18n,
    facts: &Facts,
    media: Option<&property::Facts>,
) -> Vec<(String, String)> {
    if !facts.asks_media() {
        return Vec::new();
    }
    let photo = facts.photo.as_ref().and_then(meta::photo);
    let pending = property::Facts {
        ok: true,
        ..property::Facts::default()
    };
    property::extra_pairs(
        Some(media.filter(|media| media.ok).unwrap_or(&pending)),
        photo.as_ref(),
        i18n,
    )
}

/// A folder's walk as the card knows it: the floor while it counts, the whole once done.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Walk {
    pub bytes: u64,
    pub items: u64,
    pub partial: bool,
    pub done: bool,
    pub observed: bool,
}

/// A folder starts without counted content; its entry size is not a recursive total.
pub fn begin(_facts: &Facts) -> Walk {
    Walk::default()
}

/// A cancelled or refused walk ends as the floor already counted, so the card never counts forever.
pub fn next(walk: Walk, reply: &Json) -> Walk {
    if walk.done {
        return walk;
    }
    if flag(reply, "cancelled") || !flag(reply, "ok") {
        return Walk {
            partial: true,
            done: true,
            ..walk
        };
    }
    Walk {
        bytes: walk.bytes.max(u64_field(reply, "bytes")),
        items: walk.items.max(u64_field(reply, "items")),
        partial: flag(reply, "partial"),
        done: flag(reply, "done"),
        observed: true,
    }
}

/// One drawn value: the value in the row's ink and an optional muted tail on the same line.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Line {
    pub value: String,
    pub tail: String,
}

fn floor(walk: Option<Walk>) -> bool {
    walk.is_some_and(|w| !w.done || w.partial)
}

pub(super) fn tail(i18n: &I18n, counting: bool) -> String {
    if counting {
        i18n.tr("dialogs.file.properties.counting")
    } else {
        String::new()
    }
}

/// A file's own bytes or a folder's walk; incomplete zero or unobserved is Unknown, positive partial bytes are an inclusive floor.
pub fn size(i18n: &I18n, bytes: u64, walk: Option<Walk>) -> Line {
    let shown = walk.map_or(bytes, |w| w.bytes);
    let is_floor = floor(walk);
    let key = if is_floor {
        "dialogs.file.properties.size_floor"
    } else {
        "dialogs.file.properties.size"
    };
    let locale = i18n.locale();
    let unknown = is_floor && (shown == 0 || walk.is_some_and(|w| !w.observed));
    let size_text = if is_floor {
        locale.format_size_floor(shown)
    } else {
        locale.format_size(shown)
    };
    Line {
        value: if unknown {
            i18n.tr("dialogs.file.properties.unknown")
        } else {
            i18n.tr_args(key, &[&size_text, &locale.format_u64(shown)])
        },
        tail: tail(i18n, walk.is_some_and(|w| !w.done)),
    }
}

/// A folder's item count: Unknown until positive floor or complete walk, exact zero only on complete walks, no duplicate counting tail.
pub fn contains(i18n: &I18n, walk: Option<Walk>) -> Option<Line> {
    let walk = walk?;
    let is_floor = floor(Some(walk));
    let value = if is_floor && (!walk.observed || walk.items == 0) {
        i18n.tr("dialogs.file.properties.unknown")
    } else if is_floor {
        i18n.trn_u64("dialogs.file.properties.contains_floor", walk.items)
    } else {
        i18n.trn_u64("items.count", walk.items)
    };
    Some(Line {
        value,
        tail: String::new(),
    })
}

/// A fact's name, the label column's word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Label {
    Path,
    Location,
    Kind,
    Size,
    Contains,
    Tags,
    Created,
    Modified,
    Permissions,
    Owner,
    Group,
    LinkTarget,
    Kinds,
    Combined,
    Newest,
    Oldest,
}

impl Label {
    pub fn key(self) -> &'static str {
        match self {
            Self::Path => "dialogs.file.properties.path",
            Self::Location => "window.column_location",
            Self::Kind => "dialogs.file.properties.kind",
            Self::Size => "dialogs.file.properties.size_label",
            Self::Contains => "dialogs.file.properties.contains",
            Self::Tags => "dialogs.file.properties.tags",
            Self::Created => "properties.birth",
            Self::Modified => "dialogs.file.properties.modified",
            Self::Permissions => "dialogs.file.properties.permissions",
            Self::Owner => "dialogs.file.properties.owner",
            Self::Group => "dialogs.file.properties.group",
            Self::LinkTarget => "dialogs.file.properties.link_target",
            Self::Kinds => "dialogs.file.properties.kinds",
            Self::Combined => "dialogs.file.properties.combined",
            Self::Newest => "dialogs.file.properties.newest",
            Self::Oldest => "dialogs.file.properties.oldest",
        }
    }
}

/// One pair's name: one of the card's own labels, or an extra pair the facts view already named.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Name {
    Own(Label),
    Extra(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pair {
    pub name: Name,
    pub line: Line,
}

pub(super) fn pair(label: Label, value: String) -> Pair {
    Pair {
        name: Name::Own(label),
        line: Line {
            value,
            tail: String::new(),
        },
    }
}

/// The Kind value: Folder for a directory, the MIME database's word for a file when one is known.
pub fn kind_word(i18n: &I18n, facts: &Facts, mime_kind: &str) -> String {
    match facts.kind.as_str() {
        _ if facts.directory => i18n.tr("dialogs.file.properties.kind_folder"),
        "Symbolic link" => i18n.tr("dialogs.file.properties.kind_link"),
        "Special file" => i18n.tr("dialogs.file.properties.kind_special"),
        _ if !mime_kind.is_empty() => mime_kind.to_string(),
        _ => i18n.tr("dialogs.file.properties.kind_file"),
    }
}

/// "gm (gid 1000)" as Owner reads, or the number alone for a group with no name here.
fn group_value(i18n: &I18n, group: &str, gid: u64) -> String {
    let gid = gid.to_string();
    if group.is_empty() {
        return i18n.tr_args("dialogs.file.properties.group_value", &[&gid]);
    }
    i18n.tr_args("dialogs.file.properties.group_named", &[group, &gid])
}

/// Board order: Path, Kind, Size, Contains for a folder, extras, Tags, Created, Modified, Permissions, Owner, Group, Link target.
pub fn pairs(
    i18n: &I18n,
    facts: &Facts,
    walk: Option<Walk>,
    extras: &[(String, String)],
    mime_kind: &str,
) -> Vec<Pair> {
    let mut out = vec![
        pair(Label::Path, facts.path.clone()),
        pair(Label::Kind, kind_word(i18n, facts, mime_kind)),
    ];
    out.push(Pair {
        name: Name::Own(Label::Size),
        line: size(i18n, facts.bytes, walk),
    });
    if facts.directory {
        let line = contains(i18n, walk).unwrap_or_default();
        out.push(Pair {
            name: Name::Own(Label::Contains),
            line,
        });
    }
    out.extend(extras.iter().map(|(name, value)| Pair {
        name: Name::Extra(name.clone()),
        line: Line {
            value: value.clone(),
            tail: String::new(),
        },
    }));
    // A foreign word stays untouched and shows here, so a tag another app set is visible.
    if !facts.tags.is_empty() {
        out.push(pair(Label::Tags, facts.tags.join(", ")));
    }
    if let Some(created) = facts.birth.and_then(|ts| i18n.locale().format_date(ts)) {
        out.push(pair(Label::Created, created));
    }
    if let Some(modified) = facts.modified.and_then(|ts| i18n.locale().format_date(ts)) {
        out.push(pair(Label::Modified, modified));
    }
    if !facts.mode.is_empty() {
        out.push(pair(Label::Permissions, facts.mode.clone()));
    }
    let owner = if facts.owner.is_empty() {
        i18n.tr("dialogs.file.properties.unknown")
    } else {
        facts.owner.clone()
    };
    out.push(pair(
        Label::Owner,
        i18n.tr_args("dialogs.file.properties.owner_value", &[&owner, &facts.uid.to_string()]),
    ));
    out.push(pair(Label::Group, group_value(i18n, &facts.group, facts.gid)));
    if facts.symlink {
        let (value, tail_text) = if facts.target_unreadable || facts.target.is_empty() {
            (i18n.tr("dialogs.file.properties.unknown"), String::new())
        } else {
            let missing = if facts.target_exists == Some(false) {
                i18n.tr("dialogs.file.properties.target_missing")
            } else {
                String::new()
            };
            (facts.target.clone(), missing)
        };
        out.push(Pair {
            name: Name::Own(Label::LinkTarget),
            line: Line {
                value,
                tail: tail_text,
            },
        });
    }
    out
}
