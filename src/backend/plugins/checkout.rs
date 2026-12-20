// One checkout lock per plugin ID, acquired before the settings lock when both are needed.
use super::{Env, Installed, discovery, settings_json};
use crate::uistore::{self, LockError};
use flea::jsondoc::{self, Json};
use flea::ui_logic_plugin_settings::{manifest::Invalid, schema, store, wire};
use std::ffi::OsStr;
use std::fs::{self, File};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

pub(in crate::backend) const BUSY: &str = "plugin busy";
pub(in crate::backend) const COPY_CHANGED: &str = "plugin copy changed";

pub(in crate::backend) fn retryable(error: &str) -> bool {
    matches!(error, BUSY | COPY_CHANGED)
}

pub(in crate::backend) fn lock(env: &Env, id: &str) -> Result<File, Invalid> {
    let lock_dir = env.dir.join(".locks");
    let write = |e| Invalid::new("write", e);
    // Malformed folders can still be removed by their displayed basename.
    if Path::new(id).file_name() != Some(OsStr::new(id)) {
        return Err(Invalid::new("request", id));
    }
    uistore::make_dir(&lock_dir).map_err(write)?;
    if !lock_dir.symlink_metadata().is_ok_and(|meta| meta.is_dir()) {
        return Err(write(lock_dir.display().to_string()));
    }
    let file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(crate::oflags::O_NOFOLLOW | crate::oflags::O_NONBLOCK)
        .open(lock_dir.join(id))
        .map_err(|e| write(e.to_string()))?;
    if !file.metadata().is_ok_and(|meta| meta.is_file()) {
        return Err(write(lock_dir.join(id).display().to_string()));
    }
    if !uistore::wait_for_lock(&file).map_err(|e| write(e.to_string()))? {
        return Err(Invalid::new("busy", id));
    }
    Ok(file)
}

pub(in crate::backend) fn runtime_lock(env: &Env, id: &str) -> Result<File, String> {
    lock(env, id).map_err(|e| if e.code == "busy" { BUSY.into() } else { e.detail })
}

// The checkout guard held by the caller keeps this copy and its consent together.
pub(in crate::backend) fn check_copy(env: &Env, found: &Installed) -> Result<(), String> {
    let active = discovery::active(env, &found.plugin.manifest.id).is_some_and(|copy| {
        found.folder.as_ref() == Some(&copy.folder)
            && found.plugin.identity == copy.identity
            && found.revision == copy.revision
    });
    active.then_some(()).ok_or_else(|| COPY_CHANGED.into())
}

pub(in crate::backend) fn settings(env: &Env, found: &Installed) -> Result<Json, String> {
    check_copy(env, found)?;
    let m = &found.plugin.manifest;
    let state = env.store.locked_with_status().map_err(|error| match error {
        LockError::Busy(_) => BUSY.into(),
        LockError::Other(detail) => detail,
    })?.read();
    let state = jsondoc::parse(&crate::jsondoc::render(&state))?;
    if !store::enabled(&state, &m.id, false) {
        return Err(COPY_CHANGED.into());
    }
    Ok(settings_json(schema::settings(&m.schema, store::stored_settings(&state, &m.id))))
}

// Roll back only this plugin's saved entry. Another window may have saved other preferences.
pub(in crate::backend) fn restore_state(env: &Env, id: &str, prior: &crate::jsondoc::Json) -> Result<(), String> {
    let entry = prior.get(store::KEY).and_then(|map| map.get(id)).cloned();
    env.store.transform(|state| {
        let cleared = crate::uistate::patched(state, &state_patch(&store::forget_patch(id))?)?;
        let Some(entry) = entry else { return Ok(cleared); };
        let change = crate::jsondoc::Json::Obj(vec![
            (store::KEY.into(), crate::jsondoc::Json::Obj(vec![(id.into(), entry)])),
        ]);
        crate::uistate::patched(&cleared, &change)
    }).map(|_| ())
}

pub(in crate::backend) fn state_patch(change: &Json) -> Result<crate::jsondoc::Json, String> {
    crate::jsondoc::parse(&wire::compact(change))
}
