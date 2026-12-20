use super::{Env, Installed};
use flea::ui_logic_plugin_settings::manifest::Invalid;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

// Keep one failed revision per plugin, and ignore it as soon as the checkout changes.
struct StartFailure {
    folder: Option<PathBuf>,
    identity: String,
    revision: String,
    error: Invalid,
}

static FAILED: Mutex<Option<HashMap<PathBuf, StartFailure>>> = Mutex::new(None);

impl StartFailure {
    fn matches(&self, folder: Option<&Path>, identity: &str, revision: &str) -> bool {
        self.folder.as_deref() == folder && self.identity == identity && self.revision == revision
    }
}

pub(in crate::backend) fn clear_start(env: &Env, id: &str) -> bool {
    FAILED
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .as_mut()
        .is_some_and(|map| map.remove(&env.dir.join(id)).is_some())
}

pub(in crate::backend) fn record_start(env: &Env, found: &Installed, error: Invalid) -> bool {
    let mut held = FAILED.lock().unwrap_or_else(|p| p.into_inner());
    let map = held.get_or_insert_with(HashMap::new);
    let key = env.dir.join(&found.plugin.manifest.id);
    if map.get(&key).is_some_and(|failed| {
        failed.matches(
            found.folder.as_deref(),
            &found.plugin.identity,
            &found.revision,
        ) && failed.error == error
    }) {
        return false;
    }
    map.insert(
        key,
        StartFailure {
            folder: found.folder.clone(),
            identity: found.plugin.identity.clone(),
            revision: found.revision.clone(),
            error,
        },
    );
    true
}

pub(super) fn start_failure(
    env: &Env,
    id: &str,
    folder: Option<&Path>,
    identity: &str,
    revision: &str,
) -> Option<Invalid> {
    let held = FAILED.lock().unwrap_or_else(|p| p.into_inner());
    let failed = held.as_ref()?.get(&env.dir.join(id))?;
    failed
        .matches(folder, identity, revision)
        .then(|| failed.error.clone())
}
