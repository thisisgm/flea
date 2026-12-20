use super::{key, matches, saved_settings, Env, Installed, Registry, RUNNING};
use std::collections::HashMap;
use std::sync::Mutex;

pub(in crate::backend) fn reconcile(env: &Env, generation: u64, installed: &[Installed]) {
    reconcile_at(&RUNNING, env, generation, installed);
}

pub(super) fn reconcile_at(registry: &Mutex<Registry>, env: &Env, generation: u64, installed: &[Installed]) {
    let enabled: HashMap<_, _> = installed
        .iter()
        .filter(|p| p.plugin.enabled && p.plugin.failure.is_none())
        .map(|p| (key(env, &p.plugin.manifest.id), p))
        .collect();
    let (removed, refresh) = {
        let mut held = registry.lock().unwrap_or_else(|p| p.into_inner());
        if held.closed {
            return;
        }
        let stale: Vec<_> = held.live
            .iter()
            .filter(|(key, runtime)| {
                key.parent() == Some(env.dir.as_path())
                    && held.epoch(key) <= generation
                    && !enabled.get(*key).is_some_and(|found| matches(runtime, found))
            })
            .map(|(key, _)| key.clone())
            .collect();
        let refresh = enabled
            .into_iter()
            .filter(|(key, _)| held.epoch(key) <= generation)
            .filter_map(|(key, found)| Some((held.live.get(&key)?.clone(), found)))
            .collect::<Vec<_>>();
        for found in installed {
            let Some(error) = found.plugin.failure.as_ref().filter(|e| e.code == "start") else {
                continue;
            };
            if held.epoch(&key(env, &found.plugin.manifest.id)) <= generation {
                held.record_start(env, found, Err(error.clone()));
            }
        }
        let removed = stale.into_iter().filter_map(|key| held.stop(&key)).collect::<Vec<_>>();
        (removed, refresh)
    };
    for runtime in removed {
        runtime.shutdown();
    }
    for (runtime, found) in refresh {
        let _ = runtime.refresh_settings(|| saved_settings(env, found));
    }
}
