//! Retained disk facts and the answered state of the currently committed directory.
#[derive(Default)]
pub(crate) struct Filesystem {
    pub path: String,
    /// Listing the shown folder's facts were asked for; None (never asked) still asks.
    pub(super) listing: Option<usize>,
    pub answered: bool,
    pub system: bool,
    requested: Option<(usize, String)>,
    early: Option<(
        usize,
        crate::backend::status::Filesystem,
        Option<String>,
        bool,
    )>,
    /// Retained across a folder change; only an accepted answer for the shown folder replaces it.
    pub facts: Option<crate::backend::status::Filesystem>,
    class: Option<(String, String)>,
    label: Option<Label>,
}

struct Label {
    facts: Option<crate::backend::status::Filesystem>,
    recent: bool,
    pending: bool,
    locale: u64,
    text: DiskLabel,
}

#[derive(Clone, Default, PartialEq, Eq)]
pub(super) struct DiskLabel {
    pub full: gpui::SharedString,
    pub capacity: Option<gpui::SharedString>,
}

impl Filesystem {
    pub(super) fn label(
        &mut self,
        recent: bool,
        kind: crate::pane::Kind,
        locale: &super::super::locale::Snapshot,
    ) -> DiskLabel {
        use crate::strips::status_host;
        let pending = self.pending(kind);
        if let Some(label) = &self.label
            && label.facts == self.facts
            && label.recent == recent
            && label.pending == pending
            && label.locale == locale.revision
        {
            return label.text.clone();
        }
        let catalog = &locale.catalog;
        let text = if recent {
            DiskLabel {
                full: status_host::disk(catalog, "", None, false).into(),
                capacity: None,
            }
        } else {
            let free = self
                .facts
                .as_ref()
                .and_then(|facts| facts.free)
                .map(|free| catalog.locale().format_size(free));
            let name = self.facts.as_ref().map_or_else(String::new, |facts| {
                status_host::place_name(catalog, &facts.name, &facts.class, free.is_some())
            });
            let full = status_host::disk(catalog, &name, free.as_deref(), pending);
            let capacity = if free.is_some() && !name.is_empty() {
                // The localized disk template separates the name from the capacity.
                full.rsplit_once(flea::ui_logic_status_feedback::status::SEP)
                    .map(|(_, capacity)| capacity.into())
            } else {
                None
            };
            DiskLabel {
                full: full.into(),
                capacity,
            }
        };
        self.label = Some(Label {
            facts: self.facts.clone(),
            recent,
            pending,
            locale: locale.revision,
            text: text.clone(),
        });
        text
    }

    pub(crate) fn can_tag(&self) -> bool {
        self.facts
            .as_ref()
            .filter(|facts| facts.path == self.path)
            .and_then(|facts| facts.tagable)
            != Some(false)
    }

    pub(crate) fn enter(&mut self, path: &str) {
        if self.path != path {
            self.path = path.into();
            self.listing = None;
            self.answered = false;
            self.system = false;
            if self
                .class
                .as_ref()
                .is_some_and(|(stored, _)| stored != path)
            {
                self.class = None;
            }
        }
    }

    pub(crate) fn commit(&mut self, path: &str, request: usize) {
        self.enter(path);
        if let Some((_, facts, class, system)) = self
            .early
            .take()
            .filter(|(staged, facts, _, _)| *staged == request && facts.path == path)
        {
            self.system = system;
            self.facts = Some(facts);
            if let Some(class) = class {
                self.class = Some((path.to_owned(), class));
            }
            self.answered = true;
        }
    }

    pub(crate) fn accepted_class(&self, path: &str) -> Option<&str> {
        self.class
            .as_ref()
            .filter(|(stored, _)| stored == path)
            .map(|(_, class)| class.as_str())
    }

    #[cfg(not(test))]
    pub(crate) fn note_requested(&mut self, pane: &crate::pane::Pane) {
        self.early = None;
        self.requested = Some((pane.list_requests, pane.place().to_owned()));
    }

    pub(crate) fn ask_for_listing(
        &mut self,
        pane: &crate::pane::Pane,
        backend: &crate::backend::Backend,
    ) {
        self.early = None;
        self.requested = None;
        if pane.place().starts_with('/')
            && !flea::ui_logic_picker_portal::is_recent(pane.place())
            && backend.fsinfo().is_ok()
        {
            self.requested = Some((pane.list_requests, pane.place().to_owned()));
        }
    }

    pub(crate) fn requested(&self, pane: &crate::pane::Pane) -> bool {
        self.requested
            .as_ref()
            .is_some_and(|(request, path)| *request == pane.list_requests && path == pane.path())
    }

    pub(crate) fn requested_for_place(&self, pane: &crate::pane::Pane) -> bool {
        self.requested
            .as_ref()
            .is_some_and(|(request, path)| *request == pane.list_requests && path == pane.place())
    }

    pub(crate) fn stage(
        &mut self,
        request: usize,
        facts: crate::backend::status::Filesystem,
        class: Option<String>,
        system: bool,
    ) {
        let class = class.or_else(|| {
            self.early
                .as_ref()
                .filter(|(staged, prev, _, _)| *staged == request && prev.path == facts.path)
                .and_then(|(_, _, prev_class, _)| prev_class.clone())
        });
        self.early = Some((request, facts, class, system));
    }

    pub(crate) fn show_waiting(&mut self, path: &str) {
        self.enter(path);
        self.facts = self.facts.take().filter(|facts| facts.path == path);
    }

    pub(crate) fn pending(&self, kind: crate::pane::Kind) -> bool {
        !self.answered && kind != crate::pane::Kind::Waiting
    }

    /// A refused listing or failed backend answers with no facts; retained facts stay.
    pub(crate) fn settle_without_facts(&mut self) {
        self.answered = true;
    }

    /// Lands an fsinfo answer on the shown folder, true when it says something new; an empty path is the backend's unmoved base.
    pub(crate) fn answer(
        &mut self,
        shown: &str,
        mut facts: crate::backend::status::Filesystem,
        class: Option<String>,
        system: bool,
    ) -> bool {
        if facts.path != shown && !facts.path.is_empty() {
            return false;
        }
        facts.path = shown.to_owned();
        self.enter(shown);
        if let Some(class) = class {
            self.class = Some((shown.to_owned(), class));
        }
        let said = (true, system, Some(facts));
        let changed = said != (self.answered, self.system, self.facts.take());
        (self.answered, self.system, self.facts) = said;
        changed
    }
}

#[cfg(test)]
impl Filesystem {
    /// A ready fixture can begin after the matching listing's filesystem answer has settled.
    pub(crate) fn settled_fixture(
        facts: crate::backend::status::Filesystem,
        listing: usize,
    ) -> Self {
        Self {
            path: facts.path.clone(),
            listing: Some(listing),
            answered: true,
            system: false,
            requested: None,
            early: None,
            facts: Some(facts),
            class: None,
            label: None,
        }
    }
}

#[cfg(test)]
#[test]
fn a_superseded_listing_cannot_reuse_its_early_filesystem_reply() {
    use crate::{backend::Backend, pane::Pane};

    let (backend, _requests) = Backend::test_channel();
    let mut filesystem = Filesystem::default();
    filesystem.enter("/old");
    let folder = Pane::new("/first".into(), 600.);
    filesystem.ask_for_listing(&folder, &backend);
    filesystem.stage(
        folder.list_requests,
        crate::backend::status::Filesystem {
            path: "/first".into(),
            name: "tmpfs".into(),
            class: "local".into(),
            free: Some(100),
            tagable: None,
        },
        Some(String::new()),
        true,
    );
    filesystem.ask_for_listing(&Pane::new("/second".into(), 600.), &backend);
    filesystem.ask_for_listing(&folder, &backend);
    filesystem.commit("/first", folder.list_requests);
    assert!(!filesystem.answered);
    assert!(filesystem.facts.is_none());
}
