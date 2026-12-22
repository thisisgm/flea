//! Begin the first live listings and the docked rail probe ahead of window creation.
use super::startup::{Launch, View};
use crate::{
    backend::Backend, g2::device_rail::source::seed, navigation::folder_state::Folders,
    navigation::Listing, tabs::transfer,
};
use std::{io, time::Instant};

pub const WINDOW_HEIGHT: f32 = 600.;
const ESTIMATED_ROW_HEIGHT: f32 = 16.;

#[derive(Default)]
pub struct StartupWork {
    panes: [Option<StartingPane>; 2],
    devices: Option<(seed::Probe, Instant)>,
}

impl StartupWork {
    pub fn start(launch: &Launch) -> Self {
        let tear_off =
            transfer::Launch::read(|key| std::env::var(key).ok(), &launch.paths[launch.focus]);
        let panes = Self::listings(launch, &tear_off).map(|listing| {
            listing.map(|listing| StartingPane {
                backend: Some(Backend::start_listing(&listing)),
                listing,
            })
        });
        let devices = (launch.settings.rail_placement() == crate::rail::Mode::Docked)
            .then(|| (seed::start(), Instant::now()));
        Self { panes, devices }
    }

    // What each pane will list first; the pane a tear-off opens lists for itself, with what the hand-off carries.
    fn listings(launch: &Launch, tear_off: &transfer::Launch) -> [Option<Listing>; 2] {
        let folders = Folders::from_settings(&launch.settings.data, launch.settings.newest.clone());
        let first =
            crate::list::pane::window_size((WINDOW_HEIGHT / ESTIMATED_ROW_HEIGHT).ceil() as usize);
        std::array::from_fn(|side| {
            if side == 1 && launch.settings.view != View::Dual
                || side == launch.focus && tear_off.changes_listing()
            {
                return None;
            }
            let path = launch.paths[side].clone();
            Some(Listing {
                order: folders.order_for(&path),
                path,
                first,
                hidden: folders.hidden,
                want_changed: false,
                folders_first: folders.folders_first,
                group_by_kind: folders.group_by_kind,
                hidden_last: folders.hidden_last,
                select: launch.select[side].clone(),
            })
        })
    }

    pub(crate) fn mount_rail_seed(&mut self) {
        if let Some((probe, started)) = self.devices.take() {
            seed::finish(probe, started);
        }
    }

    pub(crate) fn take(&mut self, side: usize) -> Option<StartingPane> {
        self.panes[side].take()
    }
}

pub(crate) struct StartingPane {
    listing: Listing,
    backend: Option<io::Result<Backend>>,
}

impl StartingPane {
    /// A larger first window is valid; the pane records the count actually sent.
    pub(crate) fn adopt(mut self, listing: &mut Listing) -> Option<io::Result<Backend>> {
        let requested = listing.first;
        listing.first = self.listing.first;
        if listing.first >= requested && *listing == self.listing {
            return self.backend.take();
        }
        listing.first = requested;
        None
    }
}

impl Drop for StartingPane {
    fn drop(&mut self) {
        if let Some(Ok(backend)) = self.backend.take() {
            backend.abort_startup();
        }
    }
}

#[cfg(test)]
#[path = "startup_work_tests.rs"]
mod tests;
