//! The painted mark and the row's accessible value share one source of truth.
use super::*;
use gpui::accesskit::Toggled;

impl Line<'_> {
    pub(in crate::g2::settings_pages) fn checkbox_state(&self) -> Option<Master> {
        match self.row.kind {
            Kind::Check => Some(if self.row.on {
                Master::All
            } else {
                Master::None
            }),
            // Search group headers show the section name in place of the master.
            Kind::Group if self.row.master && self.section.is_none() => Some(self.row.state),
            _ => None,
        }
    }

    pub(super) fn toggled(&self) -> Option<Toggled> {
        self.checkbox_state().map(|state| match state {
            Master::All => Toggled::True,
            Master::Some => Toggled::Mixed,
            Master::None | Master::Absent => Toggled::False,
        })
    }
}
