//! The footer count follows the surface covering the focused folder; its disk facts keep their existing owner.
use crate::{
    pane::states::Kind,
    state::Shell,
    strips::status_host::{self, Listing},
    window::pane::PaneHost,
};
use gpui::{App, SharedString};
use std::{
    cell::RefCell,
    rc::{Rc, Weak},
};

#[derive(Default)]
pub(super) struct FolderCache(RefCell<Option<(FolderKey, Snapshot)>>);

struct FolderKey {
    held: Weak<crate::list::pane::Held>,
    selection: Rc<[usize]>,
    sizes: u64,
    kind: Kind,
    filter: Option<flea::ui_logic_listing_filter::Counts>,
    locale: u64,
    side: Option<&'static str>,
}

impl PartialEq for FolderKey {
    fn eq(&self, other: &Self) -> bool {
        self.held.ptr_eq(&other.held)
            && Rc::ptr_eq(&self.selection, &other.selection)
            && self.sizes == other.sizes
            && self.kind == other.kind
            && self.filter == other.filter
            && self.locale == other.locale
            && self.side == other.side
    }
}

#[derive(Clone)]
pub(super) struct Snapshot {
    pub kind: Kind,
    pub total: usize,
    pub selected: usize,
    pub text: SharedString,
    pub compact: Option<SharedString>,
}

pub(super) fn trash(shell: &Shell, cx: &App) -> Option<Snapshot> {
    let host = shell
        .trash
        .as_ref()
        .filter(|host| host.side == shell.focus_side && shell.slots.covers[host.side].is_some())?;
    let pane = host.pane.read(cx);
    if !pane.view().opened {
        return None;
    }
    // Trash keeps the footer with no count until a list settles; the folder's own count must not show for it.
    let total = pane.confirmed_total();
    let selected = total.map_or(0, |_| pane.view().selected_count());
    Some(Snapshot {
        kind: Kind::Ready,
        total: total.unwrap_or(0),
        selected,
        text: status_host::left(
            &shell.locale.catalog,
            total.map_or(Listing::Loading, Listing::Ready),
            "",
            Some((selected, -1, String::new())),
            None,
        )
        .into(),
        compact: (selected > 0)
            .then(|| status_host::selection_count(&shell.locale.catalog, selected).into()),
    })
}

/// WindowBody.qml flashCount: the flash pane counts its drives, 2 drives, and selects nothing.
pub(super) fn flash(shell: &Shell) -> Option<Snapshot> {
    if !shell.flash_covers(shell.focus_side) {
        return None;
    }
    let flash = &shell.operations.archive.flash;
    Some(Snapshot {
        kind: Kind::Ready,
        total: flash.drive_count(),
        selected: 0,
        text: flash.drives_line(&shell.locale.catalog).into(),
        compact: None,
    })
}

impl FolderCache {
    pub(super) fn folder(&self, host: &PaneHost, shell: &Shell) -> Snapshot {
        let held = &host.pane.held;
        let side = (shell.view == crate::window::startup::View::Dual
            && shell
                .panes
                .iter()
                .flatten()
                .any(|pane| !pane.selected.is_empty()))
        .then(|| side_key(shell.focus_side, shell.mirrored()));
        let key = FolderKey {
            held: Rc::downgrade(held),
            selection: host.shared_selection(),
            sizes: host.list.borrow().view.mark_revision(held.listing).1,
            kind: host.pane.state.kind,
            filter: host
                .filter
                .owner
                .up()
                .then(|| host.filter.owner.counts(held.listing))
                .flatten(),
            locale: shell.locale.revision,
            side,
        };
        let mut saved = self.0.borrow_mut();
        if let Some((_, snapshot)) = saved.as_ref().filter(|(previous, _)| *previous == key) {
            return snapshot.clone();
        }
        let snapshot = folder(host, &key, &shell.locale.catalog);
        *saved = Some((key, snapshot.clone()));
        snapshot
    }
}

fn folder(host: &PaneHost, key: &FolderKey, catalog: &flea::i18n::I18n) -> Snapshot {
    let kind = key.kind;
    let held = &host.pane.held;
    let total = held.total;
    let selected = key.selection.len();
    let bytes = if selected <= held.rows.len() {
        // A folder counts by its finished walk, as ui/js/Status.js selectionBytes reads DirSizes.
        let mut sizes = Vec::with_capacity(selected);
        let mut walked = Vec::with_capacity(selected);
        let mut dirs = Vec::with_capacity(selected);
        for &index in &host.selected {
            let row = held.row(index);
            let dir = row.is_some_and(|row| row.dir);
            let walk = dir
                .then(|| host.sizes.walked(held.listing, index))
                .flatten();
            sizes.push(if dir { walk } else { row.map(|row| row.size) });
            walked.push(walk.is_some());
            dirs.push(dir);
        }
        status_host::selection_bytes(selected, held.rows.len(), &sizes, &walked, &dirs)
    } else {
        -1
    };
    let listing = match kind {
        Kind::Ready => Listing::Ready(total),
        Kind::Empty => Listing::Empty,
        Kind::Locked => Listing::Locked,
        Kind::Error | Kind::Waiting => Listing::Error,
        Kind::Loading => Listing::Loading,
    };
    // HIG filter.png and grid-filter-matches.png: a standing filter's count, 1 of 10 shown, takes the left.
    let filtered = key
        .filter
        .map(|counts| crate::g2::listing_filter::present::status(&counts, catalog));
    let text = status_host::left(
        catalog,
        listing,
        "",
        Some((
            selected,
            bytes,
            catalog.locale().format_size(bytes.max(0) as u64),
        )),
        filtered.as_deref(),
    );
    let label = |text: String| -> SharedString {
        match key.side {
            Some(side) => format!("{} \u{b7} {text}", catalog.tr(side)).into(),
            None => text.into(),
        }
    };
    Snapshot {
        kind,
        total,
        selected,
        text: label(text),
        compact: (kind == Kind::Ready && selected > 0)
            .then(|| label(status_host::selection_count(catalog, selected))),
    }
}

fn side_key(side: usize, mirrored: bool) -> &'static str {
    if (side == 0) != mirrored {
        "plugins.shelf.rail.left"
    } else {
        "plugins.shelf.rail.right"
    }
}

#[test]
fn selection_owner_follows_the_physical_pane_in_both_directions() {
    assert_eq!(side_key(0, false), "plugins.shelf.rail.left");
    assert_eq!(side_key(1, false), "plugins.shelf.rail.right");
    assert_eq!(side_key(0, true), side_key(1, false));
    assert_eq!(side_key(1, true), side_key(0, false));
}

/// StatusBar.qml's ElideRight keeps the space before the ellipsis, which GPUI's own truncation trims.
pub(super) fn elided(
    text: &gpui::SharedString,
    room: f32,
    mut measure: impl FnMut(&str) -> f32,
) -> gpui::StyledText {
    if measure(text) <= room {
        return gpui::StyledText::new(text.clone());
    }
    // ends[k] is where the first k + 1 characters end.
    let ends: Vec<usize> = text.char_indices().skip(1).map(|(at, _)| at).collect();
    let (mut low, mut high) = (0, ends.len());
    while low < high {
        let mid = (low + high).div_ceil(2);
        if measure(&format!("{}\u{2026}", &text[..ends[mid - 1]])) <= room {
            low = mid;
        } else {
            high = mid - 1;
        }
    }
    let head = if low == 0 { "" } else { &text[..ends[low - 1]] };
    gpui::StyledText::new(format!("{head}\u{2026}"))
}
