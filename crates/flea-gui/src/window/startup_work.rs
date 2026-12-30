//! Begin the first live listings and the docked rail probe ahead of window creation.
use super::startup::{Launch, View};
use crate::{
    backend::Backend, g2::device_rail::source::seed, navigation::folder_state::Folders,
    navigation::Listing, state::Shell, tabs::transfer,
};
use gpui::Context;
use std::io;

pub const WINDOW_HEIGHT: f32 = 600.;
const ESTIMATED_ROW_HEIGHT: f32 = 16.;
// The first rows of a list cover a 3,000 px tall window of Compact rows; scrolling asks for the full window size.
const FIRST_LIST_ROWS: usize = 128;

#[derive(Default)]
pub struct StartupWork {
    panes: [Option<StartingPane>; 2],
    devices: Option<seed::ReadyProbe>,
    network: Option<super::network::seed::Probe>,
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
        let docked = launch.settings.rail_placement() == crate::rail::Mode::Docked;
        let network = docked && super::network::shown(&launch.settings.data);
        Self {
            panes,
            devices: docked.then(seed::start_ready),
            network: network.then(super::network::seed::Probe::start),
        }
    }

    // What each pane will list first; the pane a tear-off opens lists for itself, with what the hand-off carries.
    fn listings(launch: &Launch, tear_off: &transfer::Launch) -> [Option<Listing>; 2] {
        let folders = Folders::from_settings(&launch.settings.data, launch.settings.newest.clone());
        // A Grid draws many tiles a row, so only the row views take the shorter first window.
        let first = if launch.settings.view == View::Grid {
            crate::list::pane::window_size((WINDOW_HEIGHT / ESTIMATED_ROW_HEIGHT).ceil() as usize)
        } else {
            FIRST_LIST_ROWS
        };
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
                folder_size: folders.folder_size,
                select: launch.select[side].clone(),
                request: Some(crate::list::pane::FIRST_LIST_REQUEST),
            })
        })
    }

    pub(crate) fn mount_rail_seed(&mut self) {
        self.devices = self.devices.take().and_then(seed::ReadyProbe::mount_ready);
    }

    /// Hands the mounted rail what is still unread, which it takes before its first draw or as soon as it lands.
    pub(crate) fn follow_rail(&mut self, shell: &mut Shell, cx: &mut Context<Shell>) {
        let Some(join) = &mut shell.rail else {
            return;
        };
        join.network_seed = self.network.take();
        if let Some(probe) = self.devices.take() {
            join.devices
                .update(cx, |source, cx| source.follow_late(probe, cx));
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
    /// Any first window that fills the pane is valid; the pane records the count actually sent.
    pub(crate) fn adopt(mut self, listing: &mut Listing) -> Option<io::Result<Backend>> {
        let requested = listing.first;
        listing.first = self.listing.first;
        let visible = requested.saturating_sub(2 * crate::pane::requests::BUFFER);
        if listing.first >= visible && *listing == self.listing {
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
