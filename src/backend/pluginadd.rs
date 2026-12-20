// Add from a Git URL or a local folder, and update a Git checkout in place.
use super::plugins::{self, checkout, Env};
use super::{pluginfs, plugingit};
use flea::ui_logic_plugin_settings::manifest::{self, Invalid, Manifest};
use flea::ui_logic_plugin_settings::wire::Source;
use flea::ui_logic_plugin_settings::{builtin, store};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::{fs, io};

static NEXT: AtomicUsize = AtomicUsize::new(0);

enum From {
    Git(String),
    Folder(PathBuf),
}

// Sample input: "https://github.com/mtorvik/flea-checksums", "git@host:me/p.git", "/home/me/p" or "~/p".
fn classify(source: &str) -> Result<From, Invalid> {
    let source = source.trim();
    let missing = || Invalid::new("not_found", source);
    if source.contains("://") || source.starts_with("git@") {
        return Ok(From::Git(source.to_string()));
    }
    let path = match source.strip_prefix("~/") {
        Some(rest) => crate::userfile::home()
            .map_err(|_| missing())?
            .join(flea::bytename::view(rest)),
        None => flea::bytename::exact(source),
    };
    if !path.is_absolute() || !path.is_dir() {
        return Err(missing());
    }
    Ok(From::Folder(path))
}

fn staged(env: &Env, source: &str, from: &From, staging: &Path) -> Result<Manifest, Invalid> {
    match from {
        From::Git(url) => {
            plugingit::clone(url, staging, env.git_deadline)
                .map_err(|_| Invalid::new("git", source))?;
            // A clone is held to a folder add's bounds before it can land, its own .git aside.
            pluginfs::measure_clone(staging).map_err(|e| Invalid::new("write", e))?
        }
        From::Folder(path) => {
            pluginfs::copy_tree(path, staging).map_err(|e| Invalid::new("write", e))?
        }
    }
    let text =
        plugins::read_manifest(staging).ok_or_else(|| Invalid::new("no_manifest", source))?;
    manifest::parse(&text, false)
}

fn publish(
    env: &Env,
    id: &str,
    from: &From,
    staging: &Path,
    rename: impl FnOnce(&Path, &Path) -> io::Result<()>,
) -> Result<(), Invalid> {
    let _checkout = checkout::lock(env, id)?;
    let destination = env.dir.join(id);
    let taken = builtin::is_builtin(id)
        || destination.symlink_metadata().is_ok()
        || plugins::find(env, id)
            .is_ok_and(|installed| installed.plugin.source != Source::Bundled);
    if taken {
        return Err(Invalid::new("exists", id));
    }

    let write = |e| Invalid::new("write", e);
    match from {
        From::Folder(path) => pluginfs::write_source(&env.dir, id, &path.display().to_string()),
        From::Git(_) => pluginfs::forget_source(&env.dir, id),
    }.map_err(write)?;

    let landed = (|| {
        let setting_error = |e| Invalid::new("setting", e);
        let prior = {
            // Save disabled consent before a lockless reader can discover the new folder.
            let locked = env.store.locked().map_err(setting_error)?;
            let prior = locked.read();
            let forget = checkout::state_patch(&store::forget_patch(id)).map_err(setting_error)?;
            let disable = checkout::state_patch(&store::enable_patch(id, false)).map_err(setting_error)?;
            let cleared = crate::uistate::patched(&prior, &forget).map_err(setting_error)?;
            let disabled = crate::uistate::patched(&cleared, &disable).map_err(setting_error)?;
            locked.write(&disabled).map_err(setting_error)?;
            prior
        };
        super::pluginruntime::stop(env, id);
        if let Err(error) = rename(staging, &destination) {
            let mut detail = error.to_string();
            if let Err(restore) = checkout::restore_state(env, id, &prior) {
                detail.push_str(&format!(". Could not restore plugin settings: {restore}"));
            }
            return Err(write(detail));
        }
        plugins::clear_start(env, id);
        Ok(())
    })();
    if let Err(mut error) = landed {
        if let From::Folder(_) = from
            && let Err(cleanup) = pluginfs::forget_source(&env.dir, id)
        {
            error.detail.push_str(&format!(". Could not clear the plugin source: {cleanup}"));
        }
        return Err(error);
    }
    Ok(())
}

// An added plugin arrives switched off, as `omarchy plugin add` leaves one without --enable.
pub fn add(env: &Env, source: &str) -> Result<Manifest, Invalid> {
    add_with(env, source, |staging, destination| {
        fs::rename(staging, destination)
    })
}

fn add_with(
    env: &Env,
    source: &str,
    rename: impl FnOnce(&Path, &Path) -> io::Result<()>,
) -> Result<Manifest, Invalid> {
    let from = classify(source)?;
    if let From::Folder(path) = &from {
        pluginfs::measure(path).map_err(|e| Invalid::new("write", e))?;
    }
    fs::create_dir_all(&env.dir).map_err(|e| Invalid::new("write", e.to_string()))?;
    let staging = env.dir.join(format!(
        ".adding-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let mut landed = staged(env, source.trim(), &from, &staging).and_then(|found| {
        publish(env, &found.id, &from, &staging, rename)?;
        Ok(found)
    });
    if staging.exists()
        && let Err(cleanup) = pluginfs::remove(&env.dir, &staging)
        && let Err(error) = &mut landed
    {
        error.detail.push_str(&format!(". Could not clear the staged plugin: {cleanup}"));
    }
    landed
}

pub fn update(env: &Env, id: &str, request: &flea::jsondoc::Json) -> Result<(String, String), Invalid> {
    update_with(env, id, request, || {})
}

pub(super) fn update_with(
    env: &Env,
    id: &str,
    request: &flea::jsondoc::Json,
    fetched: impl FnOnce(),
) -> Result<(String, String), Invalid> {
    let found = plugins::displayed(env, id, request)?;
    let folder = found.folder.as_ref().filter(|_| found.plugin.source != Source::Bundled)
        .ok_or_else(|| Invalid::new("builtin", id))?;
    let Source::Git(origin) = &found.plugin.source else {
        return Err(Invalid::new("git", id));
    };
    let git = || Invalid::new("git", origin);
    let update = {
        let _checkout = checkout::lock(env, id)?;
        plugins::same_copy(env, id, &found.plugin.identity)?;
        super::pluginruntime::stop(env, id);
        plugingit::fetch(folder, env.git_deadline).map_err(|_| git())?
    };
    fetched();
    let held = checkout::lock(env, id)?;
    plugins::same_copy(env, id, &found.plugin.identity)?;
    if let Some(update) = update {
        if update.manifest.id != id {
            return Err(git());
        }
        update.merge(folder, env.git_deadline).map_err(|_| git())?;
    }
    super::pluginruntime::stop(env, id);
    let epoch = plugins::clear_start(env, id);
    let fresh = plugins::same_copy(env, id, &found.plugin.identity)?;
    drop(held);
    if let Some(why) = fresh.plugin.failure.clone() {
        return Err(why);
    }
    if fresh.plugin.enabled {
        plugins::check_start(env, &fresh, epoch);
    }
    Ok((id.to_owned(), fresh.plugin.manifest.version))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::plugins_tests::{env, plugin, READY};
    use crate::backend::testdir::TestDir;
    use flea::ui_logic_plugin_settings::schema::Value;

    fn assert_rollback(
        dir: &TestDir,
        id: &str,
        attempt: impl FnOnce(&Env, &Path) -> Result<Manifest, Invalid>,
    ) {
        let mut env = env(dir);
        env.bundled_dir = Some(dir.join("bundled"));
        let bundled = plugin(dir, "bundled/tool", id, READY);
        let user = plugin(dir, "local/tool", id, READY);
        plugins::write(&env, &store::enable_patch(id, true)).unwrap();
        plugins::write(&env, &store::setting_patch(id, "n", &Value::Int(8))).unwrap();
        let prior = env.store.read();

        assert_eq!(attempt(&env, &user).err().unwrap().code, "write");
        assert!(!env.dir.join(id).exists());
        assert!(!env.dir.join(".sources").join(id).exists());
        assert!(fs::read_dir(&env.dir)
            .unwrap()
            .all(|entry| matches!(entry.unwrap().file_name().to_str(), Some(".sources" | ".locks"))));
        assert_eq!(env.store.read(), prior);
        let found = plugins::find(&env, id).unwrap();
        assert_eq!(found.folder, Some(bundled));
        assert_eq!(found.plugin.source, Source::Bundled);
        assert!(found.plugin.enabled);
        assert_eq!(found.plugin.settings, [("n".into(), Value::Int(8))]);
    }

    #[test]
    fn write_source_failure_restores_bundled_consent_and_settings() {
        let dir = TestDir::new("add-source-rollback");
        dir.dir("config/flea/plugins");
        let blocker = dir.file("config/flea/plugins/.sources", "source store is blocked");
        assert_rollback(&dir, "example.source-rollback", |env, user| {
            add(env, user.to_str().unwrap())
        });
        assert_eq!(fs::read_to_string(blocker).unwrap(), "source store is blocked");
    }

    #[test]
    fn rename_failure_restores_bundled_consent_and_settings() {
        let dir = TestDir::new("add-rename-rollback");
        let id = "example.rename-rollback";
        assert_rollback(&dir, id, |env, user| {
            add_with(env, user.to_str().unwrap(), |staging, _| {
                assert_eq!(pluginfs::read_source(&env.dir, id).as_deref(), user.to_str());
                assert!(!plugins::find(env, id).unwrap().plugin.enabled);
                let lock = fs::File::open(env.store.lock_file()).unwrap();
                assert!(crate::uistore::try_lock_exclusive(&lock).unwrap());
                // The kernel refuses to move a directory into itself.
                fs::rename(staging, staging.join("child"))
            })
        });
    }
}
