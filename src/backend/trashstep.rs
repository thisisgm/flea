// A trashed step in the undo journal's file.
use super::Entry;
use flea::bytename::ExactText as _;

// The journal's "t" record: an ordinary entry encodes as before, an unattributed settle adds its resolution data.
pub(crate) fn encode_step(entry: &Entry) -> crate::jsondoc::Json {
    use crate::backend::undocodec::{arr, identity, obj, s};
    let mut fields = vec![
        ("k", s("t")),
        ("path", s(&entry.original.exact_text())),
        ("uri", s(&entry.uri)),
    ];
    if !entry.before.is_empty() {
        fields.push((
            "before",
            arr(entry.before.iter().map(|uri| s(uri)).collect()),
        ));
    }
    if !entry.trashed_at.is_empty() {
        fields.push(("time", s(&entry.trashed_at)));
    }
    if let Some(folder) = &entry.folder {
        fields.push(("dir", identity(folder)));
    }
    obj(fields)
}

// A record from before settle-time resolution data was kept has neither "before" nor "time", and decodes empty.
pub(crate) fn decode_step(
    pairs: &[(String, crate::jsondoc::Json)],
) -> Option<crate::backend::undo::Step> {
    use crate::backend::undocodec::{
        checked_path, checked_text, checked_uri, decode_identity, get,
    };
    let before = match get(pairs, "before") {
        Some(crate::jsondoc::Json::Arr(items)) => items.iter().filter_map(checked_text).collect(),
        _ => Vec::new(),
    };
    // One that cannot be read refuses the record, since without it the item could go to another folder.
    let folder = match get(pairs, "dir") {
        None => None,
        Some(id) => Some(Box::new(decode_identity(id)?)),
    };
    Some(crate::backend::undo::Step::Trashed(Entry {
        original: checked_path(get(pairs, "path")?)?,
        uri: checked_uri(get(pairs, "uri")?)?,
        before,
        trashed_at: get(pairs, "time")
            .and_then(checked_text)
            .unwrap_or_default(),
        folder,
    }))
}
