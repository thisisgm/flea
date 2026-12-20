// The plugins request's smaller changes: a switch, a setting, a removal and a validation.
use super::{pluginfs, pluginruntime};
use super::plugins::checkout;
use super::plugins::{check_start, clear_start, read_manifest, Env, Installed};
use flea::jsondoc::Json;
use flea::ui_logic_plugin_settings::manifest::{self, Invalid};
use flea::ui_logic_plugin_settings::wire::Source;
use flea::ui_logic_plugin_settings::{builtin, schema, shelf, store};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::{fs, io};

static NEXT_REMOVAL: AtomicUsize = AtomicUsize::new(0);

fn setting_error(error: String) -> Invalid {
    Invalid::new("setting", error)
}

fn patch(state: &crate::jsondoc::Json, change: &Json) -> Result<crate::jsondoc::Json, Invalid> {
    let change = checkout::state_patch(change).map_err(setting_error)?;
    crate::uistate::patched(state, &change).map_err(setting_error)
}

pub(super) fn mutate(
    env: &Env,
    id: &str,
    op: &str,
    request: &Json,
) -> Result<(String, String), Invalid> {
    let displayed = super::plugins::displayed(env, id, request)?;
    let checkout = checkout::lock(env, id)?;
    let found = super::plugins::same_copy(env, id, &displayed.plugin.identity)?;
    match op {
        "enable" | "disable" => {
            let on = op == "enable";
            let locked = env.store.locked().map_err(setting_error)?;
            let next = patch(&locked.read(), &store::enable_patch(id, on))?;
            locked.write(&next).map_err(setting_error)?;
            drop(locked);
            let start = switched(env, &found, on);
            drop(checkout);
            if let Some(epoch) = start {
                check_start(env, &found, epoch);
            }
        }
        "set" => {
            let key = request.get("key").and_then(Json::as_str).unwrap_or("");
            let raw = request.get("value").unwrap_or(&Json::Null);
            let value = setting(&found, key, raw)?;
            let locked = env.store.locked().map_err(setting_error)?;
            let next = patch(&locked.read(), &store::setting_patch(id, key, &value))?;
            locked.write(&next).map_err(setting_error)?;
            drop(locked);
            drop(checkout);
            pluginruntime::settings(env, id);
        }
        "remove" => {
            remove(env, &found)?;
            return Ok((id.to_owned(), String::new()));
        }
        _ => unreachable!(),
    }
    Ok((id.to_owned(), found.plugin.manifest.version))
}

fn switched(env: &Env, found: &Installed, on: bool) -> Option<u64> {
    let plugin = &found.plugin.manifest.id;
    let failure = found.plugin.failure.as_ref();
    let switch_shelf = found.plugin.manifest.block("shelf").is_some()
        && (found.plugin.enabled != on || failure.is_some());
    let start = on && failure.is_none_or(|f| f.code == "start");
    if switch_shelf || start || !on {
        pluginruntime::stop(env, plugin);
    }
    let epoch = clear_start(env, plugin);
    if switch_shelf && let Err(error) = super::pluginshelf::switch(env, found, on) {
        // Keep the saved switch and report that the bar could not follow it.
        pluginruntime::record_start(env, found, epoch, Err(error));
        return None;
    }
    start.then_some(epoch)
}

fn setting(found: &Installed, key: &str, raw: &Json) -> Result<schema::Value, Invalid> {
    let refused = || Invalid::new("setting", key);
    if found.plugin.manifest.id == builtin::SHELF {
        return shelf::value(key, raw).ok_or_else(refused);
    }
    let field = found
        .plugin
        .manifest
        .schema
        .iter()
        .find(|f| f.key == key)
        .ok_or_else(refused)?;
    Ok(schema::clamp(field, Some(raw)))
}

fn remove(env: &Env, found: &Installed) -> Result<(), Invalid> {
    let id = &found.plugin.manifest.id;
    let folder = found
        .folder
        .as_ref()
        .filter(|_| found.plugin.source != Source::Bundled)
        .ok_or_else(|| Invalid::new("builtin", id))?;
    if !folder.is_absolute() || folder.parent() != Some(env.dir.as_path()) {
        return Err(Invalid::new("write", folder.display().to_string()));
    }

    let write_error = |e: io::Error| Invalid::new("write", e.to_string());
    let staging = loop {
        let path = env.dir.join(format!(
            ".removing-{}-{}",
            std::process::id(),
            NEXT_REMOVAL.fetch_add(1, Ordering::Relaxed)
        ));
        match fs::create_dir(&path) {
            Ok(()) => break path,
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(write_error(e)),
        }
    };
    let staged = staging.join("plugin");
    let result = (|| {
        // Clear consent before a lockless reader can see the bundled copy.
        let prior = if manifest::is_id(id) {
            let locked = env.store.locked().map_err(setting_error)?;
            let prior = locked.read();
            let cleared = patch(&prior, &store::forget_patch(id))?;
            locked.write(&cleared).map_err(setting_error)?;
            Some(prior)
        } else {
            None
        };
        if let Err(e) = fs::rename(folder, &staged) {
            let mut error = e.to_string();
            if let Some(prior) = &prior
                && let Err(restore) = checkout::restore_state(env, id, prior)
            {
                error.push_str(&format!(". Could not restore plugin settings: {restore}"));
            }
            return Err(Invalid::new("write", error));
        }
        Ok(())
    })();
    if let Err(error) = result {
        let _ = fs::remove_dir(&staging);
        return Err(error);
    }

    let source = pluginfs::forget_source(&env.dir, id).map_err(|e| Invalid::new("write", e));
    pluginruntime::stop(env, id);
    clear_start(env, id);
    let cleanup = pluginfs::remove(&staging, &staged)
        .map_err(|e| Invalid::new("write", e))
        .and_then(|()| fs::remove_dir(&staging).map_err(write_error));
    let shelf = if found.plugin.enabled {
        super::pluginshelf::switch(env, found, false)
    } else {
        Ok(())
    };
    source.and(cleanup).and(shelf)
}

pub(super) fn validate(folder: &Path) -> Result<(String, String), Invalid> {
    let text = read_manifest(folder)
        .ok_or_else(|| Invalid::new("no_manifest", folder.to_string_lossy()))?;
    let m = manifest::parse(&text, false)?;
    pluginfs::entry(folder, &m.run)?;
    Ok((m.id, m.version))
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::plugins::{self, find};
    use crate::backend::plugins_tests::{env, plugin, READY};
    use crate::backend::testdir::TestDir;
    use flea::ui_logic_plugin_settings::wire;

    #[test]
    fn pluginops_removes_a_listed_malformed_folder() {
        use crate::backend::plugins_tests::{ask, code, get};

        let dir = TestDir::new("remove-malformed");
        let env = env(&dir);
        dir.dir("config/flea/plugins/broken");
        dir.file("config/flea/plugins/broken/manifest.json", "{");
        plugins::write(&env, &store::enable_patch("example.other", true)).unwrap();
        plugins::write(&env, &store::setting_patch("example.other", "n", &schema::Value::Int(8))).unwrap();
        let prior = env.store.read();

        let (_, listing) = ask(&env, &wire::request_line(1, "list", "", Vec::new()));
        let broken = get(&listing, "broken");
        assert!(broken.failure.is_some());
        let remove = wire::request_line(2, "remove", "broken", vec![
            ("expectedIdentity", Json::Str(broken.identity.clone())),
        ]);
        let (outcome, listing) = ask(&env, &remove);
        assert_eq!(code(outcome), "");
        assert!(listing.plugins.iter().all(|copy| copy.manifest.id != "broken"));
        assert!(!env.dir.join("broken").exists());
        assert_eq!(env.store.read(), prior);
    }

    #[test]
    fn pluginops_pending_enable_does_not_greet_a_disabled_replacement() {
        let dir = TestDir::new("enable-replaced");
        let env = env(&dir);
        let id = "example.enable-replaced";
        let relative = format!("config/flea/plugins/{id}");
        let folder = plugin(&dir, &relative, id, READY);
        let original = find(&env, id).unwrap();
        plugins::write(&env, &store::enable_patch(id, true)).unwrap();
        assert!(find(&env, id).unwrap().plugin.enabled);

        // Another host removes and reinstalls the id after the enable write.
        fs::rename(folder, dir.join("retired")).unwrap();
        plugins::write(&env, &store::forget_patch(id)).unwrap();
        plugin(&dir, &relative, id, &format!(
            "#!/bin/sh\nread hello\ntouch '{}'\necho '{{\"op\":\"ready\"}}'\ncat >/dev/null\n",
            dir.join("replacement-hello").display()
        ));
        if let Some(epoch) = switched(&env, &original, true) {
            check_start(&env, &original, epoch);
        }

        let replacement = find(&env, id).unwrap();
        assert_ne!(replacement.plugin.identity, original.plugin.identity);
        assert!(!replacement.plugin.enabled);
        assert!(!dir.join("replacement-hello").exists());
        super::super::pluginruntime::stop(&env, id);
    }
}
