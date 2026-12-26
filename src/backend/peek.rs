// Columns read neighbor rows without replacing the pane's listing.
use crate::backend::fsinfo::dev_of;
use crate::backend::icons::Names;
use crate::backend::mime::Db;
use crate::backend::ops::dir_writable;
use crate::backend::scan::{mode_after, scan};
use crate::backend::sort::sort_by_name;
use crate::error::FleaError;
use crate::json::escape;

#[path = "peek_worker.rs"]
pub(super) mod worker;

use super::peekdetail::Fields;

// Where a peek puts dotfiles, and the folder's own remembered order when the column sent one; none is name order.
#[derive(Clone, Copy)]
pub struct Order {
    pub hidden_last: bool,
    pub by: Option<(crate::backend::sort::SortBy, bool)>,
    pub folder_size: crate::backend::proto::dircount::DirSizeMode,
}

impl Order {
    // The wire's by and desc: absent is name order, and a key the wire never defined is refused, as a sort refuses it.
    #[cfg(test)]
    pub fn wire(hidden_last: bool, by: Option<&str>, desc: bool) -> Result<Order, &'static str> {
        Self::wire_with_mode(
            hidden_last,
            by,
            desc,
            crate::backend::proto::dircount::DirSizeMode::Size,
        )
    }

    pub fn wire_with_mode(
        hidden_last: bool,
        by: Option<&str>,
        desc: bool,
        folder_size: crate::backend::proto::dircount::DirSizeMode,
    ) -> Result<Order, &'static str> {
        Ok(Order {
            hidden_last,
            by: by
                .map(crate::backend::sort::parse_sort_by)
                .transpose()?
                .map(|b| (b, desc)),
            folder_size,
        })
    }

    // The request's by and desc, echoed only when it carried them, so a reader that never sent them reads the line it always did.
    fn echo(&self) -> String {
        match self.by {
            Some((by, desc)) => {
                let mode = if matches!(by, crate::backend::sort::SortBy::Size)
                    && self.folder_size.is_items()
                {
                    r#","folderSize":"items""#
                } else {
                    ""
                };
                format!(
                    r#","by":"{}","desc":{}{mode}"#,
                    crate::backend::sort::sort_by_key(by),
                    desc
                )
            }
            None => String::new(),
        }
    }
}

// A column draws what fits on screen, so a peek at a huge directory is capped rather than streamed.
pub const PEEK_CAP: usize = 512;

// corner: a symlink draws its own mark rather than its target's, unlike a listing row.
#[cfg(test)]
pub fn peek_line(
    path: &str,
    first: usize,
    hidden: bool,
    order: Order,
    focus: &str,
    mime: &Db,
    icons: &Names,
) -> String {
    peek_line_details(
        path,
        first,
        Fields::default(),
        hidden,
        order,
        focus,
        (mime, icons),
    )
}
fn peek_line_details(
    path: &str,
    first: usize,
    fields: Fields,
    hidden: bool,
    order: Order,
    focus: &str,
    tables: (&Db, &Names),
) -> String {
    let (mime, icons) = tables;
    let hidden_last = order.hidden_last;
    let (mut listing, _read_ms) = match scan(path, hidden) {
        Ok(v) => v,
        // The child needs to distinguish a refusal from an empty directory.
        Err(e) => return failed_peek(path, &e, first, hidden, order),
    };
    // A row is stat'd only for a remembered size or date order, so a name-order peek stays cheap enough to run per ancestor per move.
    match order.by {
        Some((by, desc)) => {
            crate::backend::sort::sort_listing_mode(
                &mut listing,
                &flea::bytename::view(path),
                by,
                desc,
                hidden_last,
                &Default::default(),
                order.folder_size,
            );
        }
        None => {
            sort_by_name(&mut listing, false, hidden_last);
        }
    }
    // The directory's own device and writability, once per peek, so a drag from a column takes the listing's verb.
    let (dev, writable) = (
        dev_of(&flea::bytename::view(path)),
        dir_writable(&flea::bytename::view(path)),
    );
    let total = listing.len();
    let count = first.min(PEEK_CAP).min(total);
    let start = if focus.is_empty() {
        0
    } else {
        (0..total)
            .find(|&i| listing.name(i) == focus)
            .map(|i| i.saturating_sub(count / 2).min(total - count))
            .unwrap_or(0)
    };
    let mut out = String::with_capacity(count * 64);
    // Echoed so peek clients tell replies apart: NetworkMounts asks with 1 and 512 while the columns view asks with the pane's window size.
    out.push_str(&format!(
        r#"{{"t":"peeked","path":"{}","hidden":{},"hiddenLast":{},"first":{}{},"n":{},"v":{},"w":{},"rows":["#,
        escape(path), hidden, hidden_last, first, order.echo(), total, dev, writable
    ));
    for i in start..start + count {
        if i > start {
            out.push(',');
        }
        let name = listing.name(i);
        let dir = listing.is_dir(i);
        let link = if listing.spans[i].is_symlink() {
            r#","l":true"#
        } else {
            ""
        };
        let hidden = super::rows::hidden_field(listing.spans[i]);
        // Peek icons use filename facts; optional size metadata does not change their classification.
        let icon = icons.icon_for(mime.lookup(name), dir, 0);
        out.push_str(&format!(
            r#"{{"n":"{}","d":{},"i":"{}"{link}{hidden}{}}}"#,
            escape(name),
            dir,
            escape(icon),
            fields.row(path, name, dir && link.is_empty())
        ));
    }
    out.push_str("]}");
    out
}

// Include the directory mode on a failed scan when its stat succeeds.
fn failed_peek(path: &str, error: &FleaError, first: usize, hidden: bool, order: Order) -> String {
    let mode = mode_after(path, error);
    let mode_field = if mode == 0 {
        String::new()
    } else {
        format!(r#","mode":{}"#, mode)
    };
    format!(
        r#"{{"t":"peeked","path":"{}","hidden":{},"hiddenLast":{},"first":{}{},"n":0,"failed":true{},"rows":[]}}"#,
        escape(path),
        hidden,
        order.hidden_last,
        first,
        order.echo(),
        mode_field
    )
}

#[cfg(test)]
#[path = "peek_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "peek_wire_tests.rs"]
mod wire_tests;

#[cfg(test)]
#[path = "peek_folder_size_tests.rs"]
mod folder_size_tests;
