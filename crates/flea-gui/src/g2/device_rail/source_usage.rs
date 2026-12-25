//! Off-thread storage usage tracking for mounted drive rows; runs only when enabled and on device refresh events.
use super::Source;
#[cfg(test)]
use flea::drive_usage::MountProbe;
use flea::drive_usage::{MountIdentity, ProbeOutcome};
use flea::ui_logic_device_rail::usage::DriveUsage;
use flea::ui_logic_device_rail::{Kind, RailEntry};
use flea::ui_logic_rail_places::rail as places;
use gpui::{Context, Task};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Mode {
    #[default]
    Off,
    On,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct UsageKey {
    path: String,
    device: String,
    uuid: String,
    fstype: String,
    size: Option<u64>,
}

impl UsageKey {
    fn from_entry(entry: &RailEntry) -> Self {
        Self {
            path: entry.path.clone(),
            device: entry.device.clone(),
            uuid: entry.uuid.clone(),
            fstype: entry.fstype.clone(),
            size: entry.size,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct CachedUsage {
    mount: Option<MountIdentity>,
    usage: DriveUsage,
}

#[cfg(test)]
pub(crate) type UsageReader =
    std::sync::Arc<dyn Fn(&[String]) -> Vec<(String, ProbeOutcome)> + Send + Sync>;

#[cfg(test)]
pub(crate) type MountProbeReader =
    std::sync::Arc<dyn Fn(&[String]) -> Vec<MountProbe> + Send + Sync>;

#[derive(Default)]
pub(super) struct Tracker {
    mode: Mode,
    generation: u64,
    last_revision: u64,
    values: HashMap<UsageKey, CachedUsage>,
    task: Option<Task<()>>,
    #[cfg(test)]
    reader: Option<MountProbeReader>,
}

impl Tracker {
    pub(super) fn is_enabled(&self) -> bool {
        self.mode == Mode::On
    }

    pub(super) fn generation(&self) -> u64 {
        self.generation
    }

    pub(super) fn set_enabled(&mut self, enabled: bool) -> bool {
        let next = if enabled { Mode::On } else { Mode::Off };
        if self.mode == next {
            return false;
        }
        self.mode = next;
        if next == Mode::Off {
            self.generation = self.generation.wrapping_add(1);
            self.task = None;
            self.values.clear();
        }
        true
    }

    pub(super) fn cancel(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.task = None;
    }

    pub(super) fn for_entry(&self, entry: &RailEntry) -> Option<DriveUsage> {
        if self.mode != Mode::On
            || !entry.mounted
            || !matches!(entry.kind, Kind::Disk | Kind::Volume)
        {
            return None;
        }
        self.values
            .get(&UsageKey::from_entry(entry))
            .map(|cached| cached.usage)
    }
}

pub(super) fn rail_row(entry: &RailEntry, usage: Option<DriveUsage>) -> places::RailEntry {
    places::RailEntry {
        group: places::Group::Device,
        kind: match entry.kind {
            Kind::Disk => places::Kind::Disk,
            Kind::Phone => places::Kind::Phone,
            _ => places::Kind::Volume,
        },
        label: entry.label.clone(),
        path: entry.path.clone(),
        uri: entry.uri.clone(),
        device: entry.device.clone(),
        mounted: Some(entry.mounted),
        releasable: flea::ui_logic_device_rail::eject::releasable(entry),
        cannot_unlock: entry.locked
            && flea::ui_logic_device_rail::encrypted::cannot_unlock(&entry.fstype),
        size: entry.size,
        usage,
        glyph: match entry.glyph.as_str() {
            "lock" => "lock",
            "smartphone" => "smartphone",
            "camera" => "camera",
            _ => "drive",
        },
        ..places::RailEntry::default()
    }
}

impl Source {
    #[cfg(test)]
    pub(crate) fn set_usage_reader(&mut self, reader: UsageReader) {
        self.usage.reader = Some(std::sync::Arc::new(move |paths: &[String]| {
            reader(paths)
                .into_iter()
                .map(|(path, outcome)| MountProbe {
                    path,
                    mount: None,
                    outcome,
                })
                .collect()
        }));
    }

    #[cfg(test)]
    pub(crate) fn set_mount_probe_reader(&mut self, reader: MountProbeReader) {
        self.usage.reader = Some(reader);
    }

    pub(super) fn sync_usage_revision(&mut self, cx: &mut Context<Self>) {
        if !self.usage.is_enabled() {
            return;
        }
        if self.devices.revision != self.usage.last_revision {
            self.refresh_usage(cx);
        }
    }

    /// Trigger one off-UI-thread statfs batch for mounted drives only; zero timers or idle loops.
    pub(super) fn refresh_usage(&mut self, cx: &mut Context<Self>) {
        if !self.usage.is_enabled() {
            return;
        }
        self.usage.last_revision = self.devices.revision;
        let mut active_keys = HashSet::new();
        let mut keys_by_path: HashMap<String, Vec<UsageKey>> = HashMap::new();
        let mut paths = Vec::new();
        for entry in &self.devices.entries {
            if !entry.mounted
                || !matches!(entry.kind, Kind::Disk | Kind::Volume)
                || !entry.path.starts_with('/')
            {
                continue;
            }
            let key = UsageKey::from_entry(entry);
            if active_keys.insert(key.clone()) {
                let bucket = keys_by_path.entry(entry.path.clone()).or_default();
                if bucket.is_empty() {
                    paths.push(entry.path.clone());
                }
                bucket.push(key);
            }
        }
        self.usage.values.retain(|key, _| active_keys.contains(key));
        if paths.is_empty() {
            self.usage.cancel();
            return;
        }
        self.usage.generation = self.usage.generation.wrapping_add(1);
        let generation = self.usage.generation;
        #[cfg(test)]
        let reader = self.usage.reader.clone();
        let read = cx.background_executor().spawn(async move {
            #[cfg(test)]
            if let Some(reader) = reader {
                return reader(&paths);
            }
            flea::drive_usage::read_mounted_usages(&paths)
        });
        self.usage.task = Some(cx.spawn(async move |this, cx| {
            let outcomes = read.await;
            let _ = this.update(cx, |source, cx| {
                if !source.usage.is_enabled() || source.usage.generation != generation {
                    return;
                }
                source.usage.task = None;
                let mut next = source.usage.values.clone();
                next.retain(|key, _| active_keys.contains(key));
                for probe in outcomes {
                    let Some(keys) = keys_by_path.get(&probe.path) else {
                        continue;
                    };
                    for key in keys {
                        match probe.outcome {
                            ProbeOutcome::Usage(usage) => {
                                next.insert(
                                    key.clone(),
                                    CachedUsage {
                                        mount: probe.mount.clone(),
                                        usage,
                                    },
                                );
                            }
                            ProbeOutcome::Unavailable => {
                                next.remove(key);
                            }
                            ProbeOutcome::Pending => {
                                if let Some(current) = &probe.mount
                                    && let Some(cached) = next.get(key)
                                    && cached.mount.as_ref().is_some_and(|prev| prev != current)
                                {
                                    next.remove(key);
                                }
                            }
                        }
                    }
                }
                if source.usage.values != next {
                    source.usage.values = next;
                    source.publish(cx);
                }
            });
        }));
    }
}

#[cfg(test)]
#[path = "source_usage_tests.rs"]
mod tests;
