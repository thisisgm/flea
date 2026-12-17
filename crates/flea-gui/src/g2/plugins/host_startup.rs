// The GUI can advertise shipped providers without launching their settings and runtime host.
#[cfg(not(test))]
use super::{Context, Host};
use flea::{
    jsondoc::Json,
    ui_logic_plugin_settings::{builtin, store},
};
use std::{fs, path::Path};

fn configured(state: &Json) -> bool {
    store::enabled(state, builtin::SHELF, false)
        || state
            .get(store::KEY)
            .and_then(Json::as_object)
            .is_some_and(|plugins| {
                plugins
                    .iter()
                    .any(|(id, _)| store::enabled(state, id, false))
            })
}

fn has_manifest(dir: &Path) -> bool {
    fs::read_dir(dir).is_ok_and(|entries| {
        entries.flatten().any(|entry| {
            entry
                .file_name()
                .to_str()
                .is_some_and(|name| !name.starts_with('.'))
                && entry.path().join("manifest.json").is_file()
        })
    })
}

#[cfg(not(test))]
impl Host {
    pub(super) fn startup(&mut self, cx: &mut Context<Self>) {
        // Seed stock built-in providers without touching the filesystem on the GUI thread.
        self.plugins = builtin::plugins(&Json::Null).collect();
        cx.spawn(async move |this, cx| {
            let (plugins, start_host) = cx
                .background_executor()
                .spawn(async {
                    let state =
                        flea::uistore::Store::user().map_or(Json::Null, |store| store.read());
                    let plugins: Vec<_> = builtin::plugins(&state).collect();
                    let start_host = configured(&state)
                        || flea::userfile::config_home()
                            .is_ok_and(|home| has_manifest(&home.join("flea/plugins")));
                    (plugins, start_host)
                })
                .await;
            let _ = this.update(cx, |host, cx| {
                if host.backend.is_none() {
                    host.plugins = plugins;
                    if start_host {
                        host.ensure_started(cx);
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shipped_providers_are_available_without_an_explicit_enable() {
        let stock = Json::Null;
        assert!(!configured(&stock));
        assert_eq!(
            builtin::plugins(&stock)
                .filter(|plugin| plugin.enabled)
                .count(),
            3
        );
        let saved = flea::jsondoc::parse(
            r#"{"plugins":{"flea.dropbox":{"enabled":false},"flea.airdrop":{"enabled":true}}}"#,
        )
        .unwrap();
        assert!(configured(&saved));
        assert!(builtin::plugins(&saved)
            .any(|plugin| plugin.manifest.id == "flea.dropbox" && !plugin.enabled));
        assert!(configured(
            &flea::jsondoc::parse(r#"{"shelf":{"enabled":true}}"#).unwrap()
        ));
    }

    #[test]
    fn only_visible_plugin_folders_with_manifests_start_the_host() {
        let dir = crate::dirwake::tests::scratch("plugin-startup");
        for folder in [".sources", "unfinished"] {
            fs::create_dir(dir.path().join(folder)).unwrap();
        }
        fs::write(dir.path().join(".sources/manifest.json"), "{}").unwrap();
        assert!(!has_manifest(dir.path()));
        fs::write(dir.path().join("unfinished/manifest.json"), "{}").unwrap();
        assert!(has_manifest(dir.path()));
    }
}
