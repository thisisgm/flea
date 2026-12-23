//! Wire adapters keep the optional denied-directory mode and captured row numbering intact.
use super::{failure, Event, Failure, Located};
use crate::navigation::{folder_state::Order, Command, Listing};
use crate::pane::requests::RowAction;
use flea::protocol::{parse_reply_envelope, FolderFacts, Reply};
use flea::{json::escape, jsondoc};
use std::io::{self, Write};

pub(super) fn failed(output: &async_channel::Sender<Event>, error: Failure) {
    let _sent = output.send_blocking(Event::Failed(error));
    #[cfg(test)]
    if let Err(error) = _sent {
        panic!(
            "backend fixture lost a worker failure: {:?}",
            error.into_inner()
        );
    }
}

pub(super) struct ParsedLine {
    pub(super) event: Event,
    pub(super) listed_folder: Option<(String, bool)>,
    pub(super) reload_changed: Option<usize>,
}

fn fallback_other(line: &str, kind: &str) -> Event {
    if kind != "menuaction" && flea::ui_logic_file_ops::parse(line).is_some() {
        Event::Operations(line.into())
    } else {
        Event::Producer(line.to_owned())
    }
}

pub(super) fn parse(line: &str) -> Result<Event, String> {
    parse_line(line).map(|parsed| parsed.event)
}

pub(super) fn garbled(error: impl ToString) -> Event {
    Event::Garbled(failure("window.backend_protocol", error))
}

pub(super) fn wire_line(line: &str) -> ParsedLine {
    parse_line(line).unwrap_or_else(|error| ParsedLine {
        event: garbled(error),
        listed_folder: None,
        reload_changed: None,
    })
}

// Sample input: {"t":"listed","path":"/files","n":4,"w":false,"gen":2,"changed":1}
pub(super) fn parse_line(line: &str) -> Result<ParsedLine, String> {
    let envelope = parse_reply_envelope(line)?;
    match envelope.reply {
        // A contents search failure keeps its gen, so the search settles only the query it answers.
        Reply::Error { operation, .. } if operation == "searchcontents" => Ok(ParsedLine {
            event: Event::Producer(line.to_owned()),
            listed_folder: None,
            reload_changed: None,
        }),
        Reply::Error {
            operation,
            path,
            message,
            mode,
        } => Ok(ParsedLine {
            event: Event::Refused {
                operation,
                path,
                message,
                mode,
            }
            .numbered(envelope.request),
            listed_folder: None,
            reload_changed: None,
        }),
        Reply::Other => {
            let kind = envelope.other_kind.as_deref().unwrap_or("");
            let event = match kind {
                "plugins" | "pluginop" | "pluginruntime" | "pluginprogress" => {
                    Event::Plugins(line.into())
                }
                "trashbrowse" | "trashthumbed" | "trashdeletestarted" => {
                    Event::TrashLine(line.to_owned())
                }
                _ => match OTHER_TYPED_KINDS.iter().find(|(name, _)| *name == kind) {
                    Some((_, route)) => other(line, *route)?,
                    None => fallback_other(line, kind),
                },
            };
            Ok(ParsedLine {
                event,
                listed_folder: None,
                reload_changed: None,
            })
        }
        reply => {
            let generation = match envelope.generation {
                None => 0,
                Some(Ok(value)) => value,
                Some(Err(())) => return Err("gen must be an unsigned integer".into()),
            };
            let listed_folder = match &reply {
                Reply::Listed { path, .. } => Some((path.clone(), envelope.writable)),
                _ => None,
            };
            let reload_changed = if generation == 0 && matches!(reply, Reply::Listed { .. }) {
                envelope.changed
            } else {
                None
            };
            let folder = envelope.folder;
            let told = listed_folder.is_some() && folder != FolderFacts::default();
            let event = match generation {
                0 if told => Event::FolderListed { reply, folder },
                0 => Event::Reply(reply),
                _ => Event::Session { generation, reply },
            };
            Ok(ParsedLine {
                event: event.numbered(envelope.request),
                listed_folder,
                reload_changed,
            })
        }
    }
}

pub(super) fn write_rows(
    output: &mut impl Write,
    command: &str,
    action: &RowAction,
) -> io::Result<()> {
    write!(
        output,
        "{{\"c\":\"{command}\",\"listing\":{},\"rows\":[",
        action.listing
    )?;
    for (at, row) in action.rows.iter().enumerate() {
        if at > 0 {
            write!(output, ",")?;
        }
        write!(output, "{row}")?;
    }
    writeln!(output, "]}}")?;
    output.flush()
}

#[derive(Clone, Copy)]
enum OtherKind {
    Filesystem,
    DirectorySize,
    Peek,
    Jump,
    Changed,
    Paths,
    Located,
}

const OTHER_TYPED_KINDS: &[(&str, OtherKind)] = &[
    ("fsinfo", OtherKind::Filesystem),
    ("dirsized", OtherKind::DirectorySize),
    ("peeked", OtherKind::Peek),
    ("jumped", OtherKind::Jump),
    ("changed", OtherKind::Changed),
    ("paths", OtherKind::Paths),
    ("located", OtherKind::Located),
];

// Unsolicited and pathed replies the listing parser has no variant for.
fn other(line: &str, kind: OtherKind) -> Result<Event, String> {
    let document = jsondoc::parse(line)?;
    match kind {
        // A figures-bearing fsinfo is a status fact even without a class.
        OtherKind::Filesystem if document.get("fs").is_some() || document.get("free").is_some() => {
            let facts = super::status::Filesystem::parse(&document)?;
            let reply = match document.get("class") {
                Some(class) => Event::FilesystemDetails {
                    facts,
                    class: class
                        .as_str()
                        .map(str::to_owned)
                        .ok_or("class must be a string")?,
                },
                None => Event::Filesystem(facts),
            };
            Ok(match document.get("system") {
                Some(system) => Event::FilesystemSystem {
                    system: system.as_bool().ok_or("system must be a boolean")?,
                    reply: Box::new(reply),
                },
                None => reply,
            })
        }
        OtherKind::Filesystem | OtherKind::DirectorySize => crate::list::sizes::parse(&document)?
            .map(Event::ListDetails)
            .ok_or_else(|| "list details answer is malformed".into()),
        // Preserve every peek field for the path-to-Columns claim chain in Shell::receive.
        OtherKind::Peek => Ok(Event::Peeked(document)),
        OtherKind::Jump => crate::path::answer(&document)
            .map(Event::Path)
            .ok_or_else(|| "path answer is malformed".into()),
        OtherKind::Changed => Ok(Event::Changed {
            path: other_text(&document, "path")?,
        }),
        OtherKind::Paths => Ok(Event::Paths(
            document
                .get("paths")
                .and_then(jsondoc::Json::as_array)
                .ok_or("paths must be an array")?
                .iter()
                .map(|path| {
                    path.as_str()
                        .map(str::to_owned)
                        .ok_or("paths must be strings")
                })
                .collect::<Result<_, _>>()?,
        )),
        OtherKind::Located => located(&document),
    }
}

fn other_text(document: &jsondoc::Json, key: &str) -> Result<String, String> {
    match document.get(key) {
        Some(jsondoc::Json::Str(value)) => Ok(value.clone()),
        _ => Err(format!("{key} must be a string")),
    }
}

fn located(document: &jsondoc::Json) -> Result<Event, String> {
    let number = |value: Option<&jsondoc::Json>| match value {
        Some(jsondoc::Json::Num(value)) => value.parse::<i64>().ok(),
        _ => None,
    };
    let matches = match document.get("matches").and_then(jsondoc::Json::as_array) {
        Some(found) => found
            .iter()
            .filter_map(|found| {
                let index = usize::try_from(number(found.get("index"))?).ok()?;
                Some((found.get("path")?.as_str()?.to_owned(), index))
            })
            .collect(),
        None => Vec::new(),
    };
    Ok(Event::Located(Located {
        directory: other_text(document, "directory")?,
        path: other_text(document, "path").unwrap_or_default(),
        index: number(document.get("index")).unwrap_or(-1),
        id: number(document.get("id")).and_then(|id| u64::try_from(id).ok()),
        transfer: number(document.get("transferId")).unwrap_or(0),
        ok: document.get("ok").and_then(jsondoc::Json::as_bool) != Some(false),
        matches,
    }))
}

fn order_fields(
    order: Order,
    folders_first: bool,
    group_by_kind: bool,
    hidden_last: bool,
) -> String {
    format!(
        "\"by\":\"{}\",\"desc\":{},\"foldersFirst\":{folders_first},\"groupByKind\":{group_by_kind},\"hiddenLast\":{hidden_last}",
        order.key, order.desc
    )
}

// The backend echoes this number on every line that answers the request.
fn request_field(listing: &Listing) -> String {
    let request = listing.request;
    request.map_or_else(String::new, |request| format!(",\"pickerGen\":{request}"))
}

// The one list composition: the folder's order and filters ride every request.
pub fn list_line(listing: &Listing) -> String {
    let mut line = format!(
        "{{\"c\":\"list\",\"path\":\"{}\",\"first\":{},\"hidden\":{},\"wantChanged\":{},{}",
        escape(&listing.path),
        listing.first,
        listing.hidden,
        listing.want_changed,
        order_fields(
            listing.order,
            listing.folders_first,
            listing.group_by_kind,
            listing.hidden_last
        )
    );
    if let Some(select) = &listing.select {
        line.push_str(&format!(",\"select\":\"{}\"", escape(select)));
    }
    line.push_str(&request_field(listing));
    line.push('}');
    line
}

pub(super) fn command_line(command: &Command) -> Option<String> {
    Some(match command {
        Command::List(listing) => list_line(listing),
        Command::ListPaths(listing, paths) => {
            let paths = paths
                .iter()
                .map(|path| format!("\"{}\"", escape(path)))
                .collect::<Vec<_>>()
                .join(",");
            format!(
                "{{\"c\":\"listpaths\",\"paths\":[{paths}],\"first\":{}{}}}",
                listing.first,
                request_field(listing)
            )
        }
        Command::Window { start, count } => {
            format!("{{\"c\":\"window\",\"start\":{start},\"count\":{count}}}")
        }
        Command::Sort {
            order,
            folders_first,
            group_by_kind,
            hidden_last,
            first,
        } => {
            let fields = order_fields(*order, *folders_first, *group_by_kind, *hidden_last);
            match first {
                Some(first) => format!(
                    "{{\"c\":\"sort\",{fields},\"settle\":true,\"anchor\":\"{}\",\"first\":{}}}",
                    escape(&first.path),
                    first.count
                ),
                None => format!("{{\"c\":\"sort\",{fields}}}"),
            }
        }
        Command::Locate { path } => format!("{{\"c\":\"locate\",\"path\":\"{}\"}}", escape(path)),
        Command::LocateMany { paths, id } => {
            let paths: Vec<String> = paths
                .iter()
                .map(|path| format!("\"{}\"", escape(path)))
                .collect();
            format!(
                "{{\"c\":\"locate\",\"paths\":[{}],\"id\":{id}}}",
                paths.join(",")
            )
        }
        Command::Paths(_) | Command::Persist(_) => return None,
    })
}

#[cfg(test)]
mod tab_peek_tests {
    use super::*;

    #[test]
    fn rev_u25_a_columns_peek_is_not_claimed_as_a_tab_peek() {
        for first in [2, 320] {
            let line = format!(
                "{{\"t\":\"peeked\",\"path\":\"/files/child\",\"first\":{first},\"n\":1,\"rows\":[{{\"n\":\"seed.txt\",\"d\":false}}],\"hidden\":false,\"hiddenLast\":false}}"
            );
            let Event::Peeked(document) = parse(&line).unwrap() else {
                panic!("every peek must keep its shared event shape");
            };
            assert_eq!(document, jsondoc::parse(&line).unwrap());
            // The same parsed event reaches the strip, which claims only its reserved folder check.
            let peek = crate::tabs::transfer::peeked(&document).unwrap();
            let mut world = crate::tabs::test_support::World::new(1);
            let mut bar = world.bar();
            let payload =
                crate::tabs::transfer::payload("222", "pending", "/files/child", "list", "");
            assert!(bar.strip_drop(&mut world, &payload, 0., 1));
            bar.on_peeked(
                &mut world,
                0,
                &peek.path,
                peek.hidden,
                peek.read_failed,
                peek.hidden_last,
                peek.first,
            );
            assert_eq!(
                bar.pending.is_some(),
                first != crate::tabs::transfer::PEEK_FIRST,
                "first={first}"
            );
        }
    }

    #[test]
    fn ey65_fsinfo_figures_are_a_status_fact_with_or_without_a_class() {
        let bare = parse(r#"{"t":"fsinfo","path":"/a","fs":"btrfs","free":5}"#).unwrap();
        assert!(
            matches!(bare, Event::Filesystem(facts) if facts.name == "btrfs" && facts.free == Some(5))
        );
        let classed =
            parse(r#"{"t":"fsinfo","path":"/a","fs":"","free":-1,"class":"ssd"}"#).unwrap();
        assert!(
            matches!(classed, Event::FilesystemDetails { facts, class } if facts.name.is_empty() && class == "ssd")
        );
    }
}
