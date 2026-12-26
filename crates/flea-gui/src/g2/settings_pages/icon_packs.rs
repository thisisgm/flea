use crate::{g2::plugins::custom_icons, state::Shell, window::navigate::Step};
use flea::custom_icons as disk;
use gpui::{Context, Window};
use std::sync::Arc;

impl Shell {
    pub(crate) fn sync_icon_pack_settings(&self, cx: &mut Context<Self>) {
        if !self.settings.opened {
            return;
        }
        let Some(panel) = self.settings.panel.as_ref() else {
            return;
        };
        let facts = &panel.read(cx).panel;
        if !facts.icon_packs_requested && (facts.section == "display" || facts.query.is_some()) {
            panel.update(cx, |view, _| view.panel.icon_packs_requested = true);
            custom_icons::catalog(cx, true);
        }
        let Some(options) = custom_icons::choices(cx) else {
            return;
        };
        if panel
            .read(cx)
            .panel
            .icon_packs
            .as_ref()
            .is_some_and(|seen| Arc::ptr_eq(seen, &options))
        {
            return;
        }
        panel.update(cx, |view, cx| {
            view.panel.icon_packs = Some(options);
            view.panel.rebuild();
            cx.notify();
        });
    }

    pub(crate) fn open_icons_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let side = self.focus_side;
        let work = cx.background_executor().spawn(async {
            disk::config()
                .inspect_err(|error| {
                    eprintln!("Custom icons: could not resolve icons folder: {error}")
                })
                .and_then(|config| disk::open_packs(&config))
        });
        cx.spawn_in(window, async move |shell, cx| {
            let result = work.await;
            let _ = cx.update(|window, cx| {
                let _ = shell.update(cx, |shell, cx| match result {
                    Ok(path) => {
                        custom_icons::catalog(cx, true);
                        shell.settle_settings_close(cx);
                        shell.sync_settings(window, cx);
                        shell.settings.opened = false;
                        window.focus(&shell.overlay_return_focus(cx), cx);
                        let _ = shell.step(
                            side,
                            Step::Open(flea::bytename::path_text(&path).into_owned()),
                            window,
                            cx,
                        );
                        cx.notify();
                    }
                    Err(_) => {
                        let text = shell.locale.catalog.tr("settings.icons.open_failed");
                        shell.opener_say(side, text, true, cx);
                    }
                });
            });
        })
        .detach();
    }
}
