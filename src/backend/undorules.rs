// Which requests may pass what waits behind an active undo; a request no rule names keeps its place in line.
use crate::backend::proto::{parse_request, Request};
use crate::json::{field_str, field_usize, field_usize_array};

fn op(line: &str) -> String {
    field_str(line, "op").unwrap_or_default()
}

// Answered by path, by id or by a worker of its own, so nothing that waits can change what it means.
pub(super) fn independent(request: &Request, line: &str) -> bool {
    match request {
        Request::Nearby { .. }
        | Request::NetworkAddress { .. }
        | Request::TransferCancel { .. }
        | Request::Flash(_)
        | Request::Git { .. }
        | Request::Shebang { .. }
        | Request::Code(_)
        | Request::CodeClose { .. }
        | Request::Html(_)
        | Request::Model3d(_)
        | Request::Compare(_)
        | Request::PdfCopy { .. }
        | Request::OfficePdf { .. }
        | Request::FontLook(_)
        | Request::Formats { .. }
        | Request::TrashThumb { .. }
        | Request::TrashThumbCancel { .. }
        | Request::Jump { .. }
        | Request::Devs { .. }
        | Request::ClipWatch
        | Request::Unknown => true,
        Request::Jobs { .. } => op(line) == "cancel",
        _ => false,
    }
}

// Reads the listing in force and changes nothing, so it passes until something that waits would replace that listing.
pub(super) fn reads_listing(request: &Request) -> bool {
    matches!(
        request,
        Request::Window { .. }
            | Request::Filter { .. }
            | Request::FuzzyJump { .. }
            | Request::Thumb { .. }
            | Request::ThumbWarm
            | Request::ThumbCancel { .. }
            | Request::DirSize { .. }
            | Request::DirSizeCancel { .. }
            | Request::Meta { .. }
            | Request::Owner { .. }
            | Request::FsInfo
    )
}

// The requests that can give the listing's rows new numbers.
pub(super) fn renumbers(line: &str) -> bool {
    matches!(
        parse_request(line),
        Request::List { .. }
            | Request::ListPaths { .. }
            | Request::Sort { .. }
            | Request::Outline { .. }
            | Request::Search { .. }
            | Request::SearchContents { .. }
            | Request::SearchOpen { .. }
            | Request::SearchQuery { .. }
            | Request::SearchCancel
            | Request::SearchClose
    )
}

fn searches(request: &Request) -> bool {
    matches!(
        request,
        Request::SearchContents { .. }
            | Request::SearchOpen { .. }
            | Request::SearchQuery { .. }
            | Request::SearchRemap { .. }
            | Request::SearchCancel
            | Request::SearchClose
    )
}

// Asked of one view alone, so it means nothing once a newer view takes that view's place.
fn of_one_view(request: &Request) -> bool {
    searches(request)
        || reads_listing(request)
        || matches!(
            request,
            Request::List { .. }
                | Request::ListPaths { .. }
                | Request::Search { .. }
                | Request::Sort { .. }
                | Request::Locate { .. }
        )
}

// Asked of a folder's own listing, so a later list of that same folder leaves it in line.
pub(super) fn of_its_folder(request: &Request) -> bool {
    of_one_view(request) && !searches(request)
}

// What a new view makes stale. A name search leaves the folder behind it listed, and a contents search keeps the
// name session until it lands, so each replaces only its own kind and waits behind the rest.
pub(super) fn superseded_by(view: &Request) -> Option<fn(&Request) -> bool> {
    match view {
        Request::List { .. } | Request::ListPaths { .. } | Request::Search { .. } => {
            Some(of_one_view)
        }
        Request::SearchOpen { .. } => Some(searches),
        Request::SearchContents { .. } => {
            Some(|request| matches!(request, Request::SearchContents { .. }))
        }
        _ => None,
    }
}

// Acts on rows, or on the stamped numbering, of the listing it was sent against, so no view may change before it runs.
pub(crate) fn names_rows(line: &str) -> bool {
    let request = parse_request(line);
    !of_one_view(&request)
        && (matches!(request, Request::ImagePaths(_))
            || !field_usize_array(line, "rows").is_empty()
            || ["listing", "row", "cursor"]
                .iter()
                .any(|key| field_usize(line, key).is_some()))
}

pub(super) fn is_write(request: &Request, line: &str) -> bool {
    match request {
        Request::Undo
        | Request::Redo
        | Request::Transfer { .. }
        | Request::Collisions { .. }
        | Request::PasteImage(..)
        | Request::Trash { .. }
        | Request::Rename { .. }
        | Request::BulkRename { .. }
        | Request::Duplicate { .. }
        | Request::MkDir { .. }
        | Request::NewFile { .. }
        | Request::Link { .. }
        | Request::PermissionsBatch { .. }
        | Request::SetTags { .. }
        | Request::Archive { .. }
        | Request::AirDrop { .. }
        | Request::Taildrop { .. }
        | Request::Convert { check: false, .. } => true,
        // Sample input: {"c":"convertbatch","paths":["/d/a.png"]}; only the printer's own facts read no file.
        Request::PrintConvert(_) => field_str(line, "c").as_deref() != Some("printoptions"),
        Request::Actions { .. } => op(line) == "run",
        Request::Jobs { .. } => matches!(op(line).as_str(), "undo" | "retry"),
        Request::Permissions { .. } => op(line) == "apply",
        Request::MenuAction { .. } => matches!(op(line).as_str(), "delete" | "settags"),
        Request::LocalSend { op, .. } => op == "send",
        Request::Rclone { .. } => op(line) == "send",
        Request::TrashBrowse { .. } => {
            matches!(op(line).as_str(), "restore" | "delete" | "empty")
        }
        _ => false,
    }
}

// A write that names its files by path runs the same under any listing.
pub(crate) fn writes_by_path(line: &str) -> bool {
    is_write(&parse_request(line), line) && !names_rows(line)
}
