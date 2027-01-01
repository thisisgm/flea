// The GUI can advertise shipped providers without launching their settings and runtime host.
use super::{super::tailnet, Context, Host};
use flea::{
    jsondoc::Json,
    ui_logic_plugin_settings::{builtin, store, wire::Plugin},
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

fn scan_startup(state: &Json, user_plugins_dir: Option<&Path>) -> (Vec<Plugin>, bool) {
    let plugins = builtin::plugins(state).collect();
    // The package directory is discovered only by the host, after a startup or on-demand launch.
    let start_host = configured(state) || user_plugins_dir.is_some_and(has_manifest);
    (plugins, start_host)
}

/// The built-in providers as the settings already in memory leave them; stock when none are loaded yet.
fn seed(state: Option<&Json>) -> Vec<Plugin> {
    builtin::plugins(state.unwrap_or(&Json::Null)).collect()
}

impl Host {
    #[cfg(not(test))]
    pub(super) fn startup(&mut self, state: Option<Json>, cx: &mut Context<Self>) {
        let seed = seed(state.as_ref());
        let scan = cx.background_executor().spawn(async move {
            let state = state.unwrap_or_else(|| {
                flea::uistore::Store::user().map_or(Json::Null, |store| store.read())
            });
            let dir = flea::userfile::config_home()
                .ok()
                .map(|home| home.join("flea/plugins"));
            scan_startup(&state, dir.as_deref())
        });
        self.apply_startup(cx, seed, scan, tailnet::installed);
    }

    #[cfg(test)]
    pub(super) fn startup_with<F>(&mut self, cx: &mut Context<Self>, scan: F)
    where
        F: FnOnce() -> (Vec<Plugin>, bool) + Send + 'static,
    {
        let scan = cx.background_executor().spawn(async move { scan() });
        let seed = seed(None);
        self.apply_startup(cx, seed, scan, || false);
    }

    #[cfg(test)]
    pub(crate) fn test_start_configured(
        &mut self,
        cx: &mut Context<Self>,
    ) -> async_channel::Sender<crate::backend::Event> {
        let (backend, _lines) = crate::backend::Backend::test_lines();
        let tx = backend.test_output();
        let mut once = Some(backend);
        self.restart.launch = Some(Box::new(move || once.take()));
        self.startup_with(cx, || (Vec::new(), true));
        tx
    }

    fn apply_startup(
        &mut self,
        cx: &mut Context<Self>,
        seed: Vec<Plugin>,
        scan: gpui::Task<(Vec<Plugin>, bool)>,
        installed: fn() -> bool,
    ) {
        // The settings already in memory seed the built-in providers, so a switched-off one never shows before the scan.
        self.plugins = seed;
        self.startup_done = false;
        self.tailnet.rest();
        let epoch = self.tailnet.epoch();
        let scan = cx.background_executor().spawn(async move {
            let (plugins, start_host) = scan.await;
            let tailnet = tailnet::wanted(&plugins, installed);
            (plugins, start_host, tailnet)
        });
        cx.spawn(async move |this, cx| {
            let (plugins, start_host, tailnet) = scan.await;
            let _ = this.update(cx, |host, cx| {
                host.startup_done = true;
                if host.backend.is_none() && host.restart.is_current(0) {
                    host.plugins = plugins;
                    // A settings change while the scan ran has already woken the section.
                    if tailnet && host.tailnet.epoch() == epoch {
                        host.wake_tailnet();
                    }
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
    use gpui::{AppContext, TestAppContext};
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };

    #[test]
    fn shipped_providers_are_available_without_an_explicit_enable() {
        let stock = Json::Null;
        assert!(!configured(&stock));
        assert_eq!(
            builtin::plugins(&stock)
                .filter(|plugin| plugin.enabled)
                .count(),
            4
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

    #[gpui::test]
    fn startup_defers_host_launch_for_stock_sessions_and_launches_when_configured(
        cx: &mut TestAppContext,
    ) {
        let empty_dir = crate::dirwake::tests::scratch("plugin-startup-stock");
        let stock_dir = empty_dir.path().to_path_buf();
        let launches = Arc::new(AtomicUsize::new(0));
        let count = launches.clone();
        let host = cx.new(|cx| {
            let mut host = Host::new(cx);
            host.restart.launch = Some(Box::new(move || {
                count.fetch_add(1, Ordering::Relaxed);
                None
            }));
            host.startup_with(cx, move || scan_startup(&Json::Null, Some(&stock_dir)));
            host
        });
        cx.run_until_parked();
        assert_eq!(launches.load(Ordering::Relaxed), 0);
        assert_eq!(
            host.read_with(cx, |host, _| host
                .plugins
                .iter()
                .filter(|p| p.enabled)
                .count()),
            4
        );

        let user_dir = crate::dirwake::tests::scratch("plugin-startup-user");
        fs::create_dir(user_dir.path().join("custom")).unwrap();
        fs::write(user_dir.path().join("custom/manifest.json"), "{}").unwrap();
        let active_dir = user_dir.path().to_path_buf();
        let user_launches = Arc::new(AtomicUsize::new(0));
        let user_count = user_launches.clone();
        let _active = cx.new(|cx| {
            let mut host = Host::new(cx);
            host.restart.launch = Some(Box::new(move || {
                user_count.fetch_add(1, Ordering::Relaxed);
                None
            }));
            host.startup_with(cx, move || scan_startup(&Json::Null, Some(&active_dir)));
            host
        });
        cx.run_until_parked();
        assert_eq!(user_launches.load(Ordering::Relaxed), 1);

        let saved =
            flea::jsondoc::parse(r#"{"plugins":{"example.file-icons":{"enabled":true}}}"#).unwrap();
        let saved_dir = empty_dir.path().to_path_buf();
        let saved_launches = Arc::new(AtomicUsize::new(0));
        let saved_count = saved_launches.clone();
        let _saved = cx.new(|cx| {
            let mut host = Host::new(cx);
            host.restart.launch = Some(Box::new(move || {
                saved_count.fetch_add(1, Ordering::Relaxed);
                None
            }));
            host.startup_with(cx, move || scan_startup(&saved, Some(&saved_dir)));
            host
        });
        cx.run_until_parked();
        assert_eq!(saved_launches.load(Ordering::Relaxed), 1);
    }

    #[gpui::test]
    fn stock_startup_wakes_the_tailnet_section_only_where_tailscale_is_installed(
        cx: &mut TestAppContext,
    ) {
        for (installed, idle) in [
            ((|| true) as fn() -> bool, false),
            ((|| false) as fn() -> bool, true),
        ] {
            let host = cx.new(|cx| {
                let mut host = Host::new(cx);
                let scan = gpui::Task::ready((builtin::plugins(&Json::Null).collect(), false));
                host.apply_startup(cx, Vec::new(), scan, installed);
                assert!(host.tailnet.idle(), "nothing is asked before the scan");
                host
            });
            cx.run_until_parked();
            assert_eq!(host.read_with(cx, |host, _| host.tailnet.idle()), idle);
        }
    }

    #[gpui::test]
    fn l8_a_provider_switched_off_in_the_loaded_settings_never_shows_before_the_scan(
        cx: &mut TestAppContext,
    ) {
        let saved =
            flea::jsondoc::parse(r#"{"plugins":{"flea.airdrop":{"enabled":false}}}"#).unwrap();
        let host = cx.new(|cx| {
            let mut host = Host::new(cx);
            let scan = gpui::Task::ready((Vec::new(), false));
            host.apply_startup(cx, seed(Some(&saved)), scan, || false);
            host
        });
        host.read_with(cx, |host, _| {
            let airdrop = host
                .plugins
                .iter()
                .find(|p| p.manifest.id == builtin::AIRDROP);
            assert!(!airdrop.unwrap().enabled);
        });
        assert_eq!(
            seed(None),
            builtin::plugins(&Json::Null).collect::<Vec<_>>()
        );
    }

    #[gpui::test]
    fn delayed_startup_scan_ignores_host_after_attach_generation_advances(cx: &mut TestAppContext) {
        let launches = Arc::new(AtomicUsize::new(0));
        let count = launches.clone();
        let host = cx.new(|cx| {
            let mut host = Host::new(cx);
            host.restart.launch = Some(Box::new(move || {
                count.fetch_add(1, Ordering::Relaxed);
                None
            }));
            let _ = host.restart.attached();
            host.startup_with(cx, || (builtin::plugins(&Json::Null).collect(), true));
            host.plugins.clear();
            host
        });
        cx.run_until_parked();
        assert_eq!(launches.load(Ordering::Relaxed), 0);
        assert!(host.read_with(cx, |host, _| host.plugins.is_empty()));
    }

    #[gpui::test]
    fn a_host_attached_before_the_scan_ends_wakes_the_tailnet_itself_and_only_once(
        cx: &mut TestAppContext,
    ) {
        let host = cx.new(|cx| {
            let mut host = Host::new(cx);
            let scan = gpui::Task::ready((builtin::plugins(&Json::Null).collect(), false));
            host.apply_startup(cx, Vec::new(), scan, || true);
            let epoch = host.tailnet.epoch();
            let (backend, _requests) = crate::backend::Backend::test_lines();
            host.test_attach(backend, cx);
            assert!(!host.tailnet.idle(), "the dropped scan strands no section");
            assert_eq!(host.tailnet.epoch(), epoch + 1);
            host
        });
        let epoch = host.read_with(cx, |host, _| host.tailnet.epoch());
        cx.run_until_parked();
        assert_eq!(host.read_with(cx, |host, _| host.tailnet.epoch()), epoch);
    }
}
