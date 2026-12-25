//! Off-thread volume membership resolution for device and share release so the GUI thread never reads mountinfo or symlinks.
use crate::backend::transfers::Kind;
use crate::state::Shell;
use flea::mount_table::{path_lexically_under, VolumeLookup};
use flea::ui_logic_device_rail::{Note, RailEntry as DeviceRow};
use flea::ui_logic_rail_places::rail::{Group, RailEntry};
use gpui::{Context, Task, Window};
use std::collections::HashSet;

const MAX_RECHECKS: usize = 2;

/// In-flight background volume lookups owned by the window so superseded requests cancel cleanly.
#[derive(Default)]
pub(crate) struct Pending {
    device: Option<Task<()>>,
    unmount: Option<Task<()>>,
    quiesce: Option<Task<()>>,
}

impl Shell {
    pub(super) fn resolve_release_device(
        &mut self,
        side: usize,
        path: String,
        system_volume: bool,
        entries: Vec<RailEntry>,
        cx: &mut Context<Self>,
    ) {
        let network_paths: Vec<String> = entries
            .iter()
            .filter(|row| row.group == Group::Network && !row.path.is_empty())
            .map(|row| row.path.clone())
            .collect();
        let device_paths: Vec<String> = entries
            .iter()
            .filter(|row| row.group == Group::Device && !row.path.is_empty() && row.path != "/")
            .map(|row| row.path.clone())
            .collect();
        if network_paths.is_empty() && device_paths.is_empty() {
            self.finish_release_device(side, &path, None, None, system_volume, cx);
            return;
        }
        if let Some(first) = network_paths
            .first()
            .filter(|vol| path_lexically_under(&path, vol))
        {
            self.finish_release_device(side, &path, Some(first.clone()), None, system_volume, cx);
            return;
        }
        let probe = path.clone();
        let lookup = cx.background_executor().spawn(async move {
            let mounts = VolumeLookup::new();
            let share = network_paths
                .into_iter()
                .find(|vol| mounts.contains(&probe, vol));
            let device = if share.is_some() {
                None
            } else {
                device_paths
                    .into_iter()
                    .filter(|vol| mounts.contains(&probe, vol))
                    .max_by_key(|vol| vol.len())
            };
            (share, device)
        });
        self.device_release.device = Some(cx.spawn(async move |this, cx| {
            let (share, device) = lookup.await;
            let _ = this.update(cx, |shell, cx| {
                shell.finish_release_device(side, &path, share, device, system_volume, cx);
            });
        }));
    }

    fn finish_release_device(
        &mut self,
        side: usize,
        path: &str,
        share: Option<String>,
        device: Option<String>,
        system_volume: bool,
        cx: &mut Context<Self>,
    ) {
        let still_here = self.panes[side]
            .as_ref()
            .is_some_and(|host| host.path == path);
        if !still_here || self.keyboard.context == flea::keys::Context::Rail {
            return;
        }
        let Some(join) = &self.rail else {
            return;
        };
        let entries = join.places.read(cx).entries();
        let cursor = join
            .places
            .read(cx)
            .cursor()
            .and_then(|index| entries.get(index).cloned());
        if let Some(share_path) = share {
            if let Some(row) = entries
                .iter()
                .find(|row| row.group == Group::Network && row.path == share_path)
                .cloned()
            {
                self.release_share(side, &row, cx);
            }
            return;
        }
        let release_path = device
            .filter(|vol| {
                entries
                    .iter()
                    .any(|row| row.group == Group::Device && row.path == *vol)
            })
            .unwrap_or_else(|| path.to_owned());
        let source = join.devices.clone();
        source.update(cx, |source, cx| {
            source.release(
                &release_path,
                false,
                cursor.as_ref(),
                system_volume,
                side,
                cx,
            )
        });
    }

    pub(super) fn resolve_network_unmount(
        &mut self,
        row: DeviceRow,
        origin: u64,
        attempt: usize,
        cx: &mut Context<Self>,
    ) {
        if row.path.is_empty() {
            self.finish_network_unmount(&row, origin, cx);
            return;
        }
        let transfers = self.transfer_paths();
        if transfers.is_empty() {
            self.finish_network_unmount(&row, origin, cx);
            return;
        }
        if let Some(kind) = transfers.iter().find_map(|(kind, paths)| {
            paths
                .iter()
                .any(|path| path_lexically_under(path, &row.path))
                .then_some(*kind)
        }) {
            self.refuse_network_unmount(&row, kind, cx);
            return;
        }
        let checked: HashSet<String> = transfers.into_iter().flat_map(|(_, paths)| paths).collect();
        let probes: Vec<String> = checked.iter().cloned().collect();
        let volume = row.path.clone();
        let lookup = cx.background_executor().spawn(async move {
            let mounts = VolumeLookup::new();
            probes
                .into_iter()
                .filter(|path| mounts.contains(path, &volume))
                .collect::<HashSet<String>>()
        });
        self.device_release.unmount = Some(cx.spawn(async move |this, cx| {
            let matched = lookup.await;
            let _ = this.update(cx, |shell, cx| {
                shell.complete_network_unmount(row, origin, attempt, &checked, &matched, cx);
            });
        }));
    }

    fn complete_network_unmount(
        &mut self,
        row: DeviceRow,
        origin: u64,
        attempt: usize,
        checked: &HashSet<String>,
        matched: &HashSet<String>,
        cx: &mut Context<Self>,
    ) {
        let Some(network) = self.network() else {
            return;
        };
        if network
            .rows
            .iter()
            .find(|live| live.uri == row.uri && live.path == row.path)
            .is_some_and(|live| !live.mounted)
        {
            return;
        }
        let live = self.transfer_paths();
        if let Some(kind) = live.iter().find_map(|(kind, paths)| {
            paths
                .iter()
                .any(|path| path_lexically_under(path, &row.path) || matched.contains(path))
                .then_some(*kind)
        }) {
            self.refuse_network_unmount(&row, kind, cx);
            return;
        }
        let unseen = live
            .iter()
            .any(|(_, paths)| paths.iter().any(|path| !checked.contains(path)));
        if unseen && attempt < MAX_RECHECKS {
            self.resolve_network_unmount(row, origin, attempt + 1, cx);
            return;
        }
        self.finish_network_unmount(&row, origin, cx);
    }

    pub(super) fn resolve_quiesce_volume(
        &mut self,
        side: usize,
        volume: String,
        attempt: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let volumes = self.release_volumes(&volume, cx);
        let transfers = self.transfer_paths();
        let empty = HashSet::new();
        if let Some((label, kind)) = self.matched_transfer_on(&volumes, &transfers, &empty, cx) {
            self.refuse_quiesce(label, kind, cx);
            return;
        }
        let checked_transfers: HashSet<String> = if volumes.is_empty() {
            HashSet::new()
        } else {
            transfers.into_iter().flat_map(|(_, paths)| paths).collect()
        };
        let checked_panes = self.unresolved_pane_paths(&volume);
        if checked_transfers.is_empty() && checked_panes.is_empty() {
            self.finish_quiesce_volume(side, &volume, &empty, window, cx);
            return;
        }
        let awaiting = self
            .rail
            .as_ref()
            .is_some_and(|join| join.devices.read(cx).awaiting_quiesce());
        let t_probes: Vec<String> = checked_transfers.iter().cloned().collect();
        let p_probes: Vec<String> = checked_panes.iter().cloned().collect();
        let vol_arg = volume.clone();
        let vols_arg = volumes;
        let lookup = cx.background_executor().spawn(async move {
            let mounts = VolumeLookup::new();
            let mut matched = HashSet::<(String, String)>::new();
            for vol in &vols_arg {
                for path in &t_probes {
                    if mounts.contains(path, vol) {
                        matched.insert((path.clone(), vol.clone()));
                    }
                }
            }
            if !vol_arg.is_empty() {
                for path in &p_probes {
                    if mounts.contains(path, &vol_arg) {
                        matched.insert((path.clone(), vol_arg.clone()));
                    }
                }
            }
            matched
        });
        self.device_release.quiesce = Some(cx.spawn_in(window, async move |this, cx| {
            let matched = lookup.await;
            let _ = this.update_in(cx, |shell, window, cx| {
                shell.complete_quiesce_volume(
                    side,
                    volume,
                    attempt,
                    awaiting,
                    &checked_transfers,
                    &checked_panes,
                    &matched,
                    window,
                    cx,
                );
            });
        }));
    }

    #[allow(clippy::too_many_arguments)]
    fn complete_quiesce_volume(
        &mut self,
        side: usize,
        volume: String,
        attempt: usize,
        awaiting: bool,
        checked_transfers: &HashSet<String>,
        checked_panes: &HashSet<String>,
        matched: &HashSet<(String, String)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if awaiting
            && !self
                .rail
                .as_ref()
                .is_some_and(|join| join.devices.read(cx).awaiting_quiesce())
        {
            return;
        }
        let volumes = self.release_volumes(&volume, cx);
        let live = self.transfer_paths();
        if let Some((label, kind)) = self.matched_transfer_on(&volumes, &live, matched, cx) {
            self.refuse_quiesce(label, kind, cx);
            return;
        }
        let unseen_transfer = !volumes.is_empty()
            && live
                .iter()
                .any(|(_, paths)| paths.iter().any(|p| !checked_transfers.contains(p)));
        let unseen_pane = self
            .unresolved_pane_paths(&volume)
            .iter()
            .any(|p| !checked_panes.contains(p));
        if (unseen_transfer || unseen_pane) && attempt < MAX_RECHECKS {
            self.resolve_quiesce_volume(side, volume, attempt + 1, window, cx);
            return;
        }
        self.finish_quiesce_volume(side, &volume, matched, window, cx);
    }

    fn release_volumes(&self, volume: &str, cx: &Context<Self>) -> Vec<String> {
        let Some(join) = &self.rail else {
            return Vec::new();
        };
        join.devices
            .read(cx)
            .devices
            .release_volumes(volume)
            .into_iter()
            .filter(|vol| !vol.is_empty())
            .collect()
    }

    fn unresolved_pane_paths(&self, volume: &str) -> HashSet<String> {
        let mut out = HashSet::new();
        if volume.is_empty() {
            return out;
        }
        for host in self.panes.iter().flatten() {
            let place = host.pane.place();
            if path_lexically_under(&host.path, volume) || path_lexically_under(place, volume) {
                continue;
            }
            if !host.path.is_empty() {
                out.insert(host.path.clone());
            }
            if !place.is_empty() {
                out.insert(place.to_owned());
            }
        }
        out
    }

    fn matched_transfer_on(
        &self,
        volumes: &[String],
        transfers: &[(Kind, Vec<String>)],
        matched: &HashSet<(String, String)>,
        cx: &Context<Self>,
    ) -> Option<(String, Kind)> {
        let devices = &self.rail.as_ref()?.devices.read(cx).devices;
        let (busy, kind) = volumes.iter().find_map(|vol| {
            let kind = transfers.iter().find_map(|(kind, paths)| {
                paths
                    .iter()
                    .any(|p| {
                        path_lexically_under(p, vol) || matched.contains(&(p.clone(), vol.clone()))
                    })
                    .then_some(*kind)
            })?;
            Some((vol, kind))
        })?;
        let label = devices
            .entries
            .iter()
            .find(|entry| entry.path == *busy)
            .map(|entry| entry.label.clone());
        Some((label.unwrap_or_else(|| busy.clone()), kind))
    }

    fn refuse_quiesce(&mut self, label: String, kind: Kind, cx: &mut Context<Self>) {
        let note = Note::new(kind.refusal(), &[&label]);
        if let Some(source) = self.rail.as_ref().map(|join| join.devices.clone()) {
            source.update(cx, |source, cx| source.refused(note, cx));
        }
    }
}
