//! Batched viewport dispatch, window flush, host sync, and bounded retry timers.
use super::{
    ensure_close_listener, path_is_remote, DirtyReason, EmblemService, FetchState, FlushState,
    PluginSlot, Rerun,
};
use crate::g2::plugins::{file_icons, Host};
use flea::{
    jsondoc::Json,
    ui_logic_plugin_settings::{emblems::valid_path, schema::Value},
};
use gpui::{AnyWindowHandle, App, Entity, WindowId};
use std::{
    collections::{hash_map::DefaultHasher, HashMap, HashSet},
    hash::{Hash, Hasher},
    time::{Duration, Instant},
};

#[path = "batch.rs"]
mod batch;
use batch::batch_paths;
#[cfg(test)]
pub(super) use batch::{batch_paths_with_limits, json_reply_string_len, json_string_wire_len};

const GLOBAL_BUSY_LIMIT: usize = 16;
pub(super) const INVALIDATION_MIN_INTERVAL: Duration = Duration::from_millis(100);

fn plugin_fingerprint(
    identity: &str,
    version: &str,
    revision: u64,
    settings: &[(String, Value)],
) -> u64 {
    let mut hasher = DefaultHasher::new();
    identity.hash(&mut hasher);
    version.hash(&mut hasher);
    revision.hash(&mut hasher);
    for (key, value) in settings {
        key.hash(&mut hasher);
        match value {
            Value::Bool(v) => (1u8, v).hash(&mut hasher),
            Value::Int(v) => (2u8, v).hash(&mut hasher),
            Value::Text(v) => (3u8, v).hash(&mut hasher),
            Value::Choice(v) => (4u8, v).hash(&mut hasher),
        }
    }
    hasher.finish()
}

pub(super) fn window_closed(closed: WindowId, cx: &mut App) {
    let Some(service) = cx.try_global::<EmblemService>() else {
        return;
    };
    if !service.windows.keys().any(|h| h.window_id() == closed) {
        return;
    }
    let service = cx.default_global::<EmblemService>();
    service.windows.retain(|h, _| h.window_id() != closed);
    let live: HashSet<&str> = service
        .windows
        .values()
        .flat_map(|view| view.last_viewport.iter().map(String::as_str))
        .collect();
    for slot in &mut service.plugins {
        slot.pending_batches.retain_mut(|batch| {
            batch.retain(|path| live.contains(path.as_str()));
            !batch.is_empty()
        });
    }
}

pub(super) fn flush_window(handle: AnyWindowHandle, cx: &mut App) {
    let changed = {
        let Some(service) = cx.try_global::<EmblemService>() else {
            return;
        };
        if service.plugins.is_empty() {
            return;
        }
        let service = cx.default_global::<EmblemService>();
        let Some(view) = service.windows.get_mut(&handle) else {
            return;
        };
        view.flush = FlushState::Idle;
        if view.frame_paths != view.last_viewport {
            view.last_viewport = view.frame_paths.clone();
            true
        } else {
            false
        }
    };
    dispatch_viewport(changed, cx);
}

fn collect_all_viewport_paths(service: &EmblemService) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut paths = Vec::new();
    let mut windows: Vec<_> = service.windows.iter().collect();
    windows.sort_by_key(|(handle, _)| handle.window_id());
    for (_, view) in windows {
        for path in &view.last_viewport {
            if !valid_path(path) || path_is_remote(path, &service.remote_roots) {
                continue;
            }
            if seen.insert(path.as_str()) {
                paths.push(path.clone());
            }
        }
    }
    paths
}

pub(super) fn arm_slot_timer(plugin_id: &str, delay: Duration, cx: &mut App) {
    let id = plugin_id.to_owned();
    let task = cx.spawn(async move |cx| {
        cx.background_executor().timer(delay).await;
        cx.update(|cx| {
            let should_dispatch = {
                let Some(service) = cx.try_global::<EmblemService>() else {
                    return;
                };
                if !service.plugins.iter().any(|s| s.id == id) {
                    return;
                }
                let service = cx.default_global::<EmblemService>();
                if let Some(slot) = service.plugins.iter_mut().find(|s| s.id == id) {
                    slot.retry_task = None;
                    slot.next_invalidation_at = None;
                    matches!(slot.state, FetchState::Dirty(_))
                } else {
                    false
                }
            };
            if should_dispatch {
                dispatch_viewport(false, cx);
            }
        });
    });
    let service = cx.default_global::<EmblemService>();
    if let Some(slot) = service.plugins.iter_mut().find(|s| s.id == plugin_id) {
        slot.retry_task = Some(task);
    }
}

pub(crate) fn dispatch_viewport(viewport_changed: bool, cx: &mut App) {
    ensure_close_listener(cx);
    let Some(host) = cx
        .try_global::<EmblemService>()
        .and_then(|s| s.host.clone())
    else {
        return;
    };
    let now = Instant::now();
    let (targets, deferred) = {
        let service = cx.default_global::<EmblemService>();
        if service.plugins.is_empty() {
            return;
        }
        let all_paths = collect_all_viewport_paths(service);
        if all_paths.is_empty() {
            if viewport_changed {
                for slot in &mut service.plugins {
                    slot.busy_retries = 0;
                    slot.retry_task = None;
                    slot.pending_batches.clear();
                    if matches!(slot.state, FetchState::Dirty(_)) {
                        slot.state = FetchState::Idle;
                    }
                }
            }
            return;
        }
        let mut targets = Vec::new();
        let mut deferred = Vec::new();
        for slot in &mut service.plugins {
            if viewport_changed {
                slot.busy_retries = 0;
                slot.retry_task = None;
                slot.pending_batches.clear();
                match &mut slot.state {
                    FetchState::Idle | FetchState::Dirty(_) => {
                        let batches = batch_paths(&all_paths, &slot.id);
                        if let Some(front) = batches.front().cloned() {
                            slot.pending_batches = batches;
                            slot.state = FetchState::Dirty(DirtyReason::Immediate);
                            targets.push((slot.id.clone(), DirtyReason::Immediate, front));
                        } else {
                            slot.state = FetchState::Idle;
                        }
                    }
                    FetchState::InFlight { rerun, .. } => {
                        *rerun = rerun.merge(Rerun::Viewport);
                    }
                }
            } else if let FetchState::Dirty(reason) = slot.state {
                if slot.retry_task.is_some() {
                    continue;
                }
                if reason == DirtyReason::Invalidated
                    && let Some(until) = slot.next_invalidation_at
                    && until > now
                {
                    deferred.push((slot.id.clone(), until.saturating_duration_since(now)));
                    continue;
                }
                if slot.pending_batches.is_empty() {
                    if reason == DirtyReason::BatchContinue {
                        slot.state = FetchState::Idle;
                        continue;
                    }
                    slot.pending_batches = batch_paths(&all_paths, &slot.id);
                } else if reason == DirtyReason::Invalidated {
                    // Batches not yet asked keep their turn, so constant invalidations cannot starve them.
                    let queued: HashSet<&String> = slot.pending_batches.iter().flatten().collect();
                    let asked: Vec<String> = all_paths
                        .iter()
                        .filter(|path| !queued.contains(path))
                        .cloned()
                        .collect();
                    slot.pending_batches.extend(batch_paths(&asked, &slot.id));
                }
                if let Some(front) = slot.pending_batches.front().cloned() {
                    targets.push((slot.id.clone(), reason, front));
                } else {
                    slot.state = FetchState::Idle;
                }
            }
        }
        (targets, deferred)
    };
    for (id, delay) in deferred {
        arm_slot_timer(&id, delay, cx);
    }
    if targets.is_empty() {
        return;
    }
    let mut dispatched = Vec::new();
    host.update(cx, |host, cx| {
        for (id, reason, batch) in targets {
            if host.pending_count() >= GLOBAL_BUSY_LIMIT {
                break;
            }
            if host.has_pending(&id) {
                continue;
            }
            let request = Json::Obj(vec![
                ("op".into(), Json::Str("emblems".into())),
                (
                    "paths".into(),
                    Json::Arr(batch.into_iter().map(Json::Str).collect()),
                ),
            ]);
            if let Some(request_id) = host.request(&id, request, cx) {
                dispatched.push((id, request_id, reason));
            }
        }
    });
    if dispatched.is_empty() {
        return;
    }
    let service = cx.default_global::<EmblemService>();
    for (id, request_id, reason) in dispatched {
        if let Some(slot) = service.plugins.iter_mut().find(|s| s.id == id)
            && let Some(batch) = slot.pending_batches.pop_front()
        {
            if reason == DirtyReason::Invalidated {
                slot.next_invalidation_at = Some(now + INVALIDATION_MIN_INTERVAL);
            }
            slot.state = FetchState::InFlight {
                request_id,
                paths: batch.into_iter().collect(),
                rerun: Rerun::No,
            };
        }
    }
}

pub(crate) fn sync_host(host: &Entity<Host>, cx: &mut App) {
    ensure_close_listener(cx);
    host.update(cx, |host, cx| host.prepare("emblems", cx));
    let wanted: Vec<(String, u64)> = {
        let host = host.read(cx);
        host.plugins
            .iter()
            .filter(|p| host.healthy(p) && p.manifest.block("emblems").is_some())
            .map(|p| {
                (
                    p.manifest.id.clone(),
                    plugin_fingerprint(
                        &p.identity,
                        &p.manifest.version,
                        host.revision(&p.manifest.id),
                        &p.settings,
                    ),
                )
            })
            .collect()
    };
    let (changed, needs_dispatch) = {
        let service = cx.default_global::<EmblemService>();
        service.host = Some(host.clone());
        let old_ids: Vec<(String, u64)> = service
            .plugins
            .iter()
            .map(|s| (s.id.clone(), s.fingerprint))
            .collect();
        if old_ids == wanted {
            let ready_dirty = service
                .plugins
                .iter()
                .any(|s| matches!(s.state, FetchState::Dirty(_)) && s.retry_task.is_none());
            (false, ready_dirty)
        } else {
            let mut existing: HashMap<String, PluginSlot> = service
                .plugins
                .drain(..)
                .map(|slot| (slot.id.clone(), slot))
                .collect();
            let mut any_dirty = false;
            for (id, fp) in wanted {
                if let Some(slot) = existing.remove(&id)
                    && slot.fingerprint == fp
                {
                    if matches!(slot.state, FetchState::Dirty(_)) && slot.retry_task.is_none() {
                        any_dirty = true;
                    }
                    service.plugins.push(slot);
                } else {
                    any_dirty = true;
                    service.plugins.push(PluginSlot::new(
                        id,
                        fp,
                        FetchState::Dirty(DirtyReason::Immediate),
                    ));
                }
            }
            (true, any_dirty)
        }
    };
    if changed {
        file_icons::notify_owners(cx);
    }
    if needs_dispatch {
        dispatch_viewport(false, cx);
    }
}
