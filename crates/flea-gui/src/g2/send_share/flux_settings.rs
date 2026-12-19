//! Run explicit Flux settings actions off the UI thread and read back the daemon's current state.
use super::{
    flux::argv,
    flux_process::{self, SHORT_BYTES},
    picker::STATUS_TIMEOUT_SECS,
};
use crate::state::Shell;
use flea::bytename::ExactText;
use flea::ui_logic_plugin_settings::flux::{Command, Page};
use flea::ui_logic_send_share::flux;
use gpui::{Context, Window};
use std::{
    ffi::OsStr,
    path::{Path, PathBuf},
};

fn fallback_folder() -> String {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|home| home.is_absolute())
        .map(|home| home.join("Downloads").exact_text().into_owned())
        .unwrap_or_default()
}

fn checked_page(program: Option<&Path>, request: Command, fallback: String) -> Page {
    let Some(program) = program else {
        return Page {
            folder: fallback,
            ..Page::default()
        };
    };
    let program = program.exact_text();
    let failed = request.args().is_some_and(|action| {
        !flux_process::capture(
            &argv(&program, [action.into()]),
            STATUS_TIMEOUT_SECS,
            Some(SHORT_BYTES),
        )
        .is_ok_and(|out| out.status.success())
    });
    let state = flux_process::read_status(&argv(&program, flux::STATUS_ARGS.map(String::from)));
    let failed = failed
        || match request {
            Command::On => !state.running(),
            Command::Off => state.running(),
            Command::Refresh | Command::Discover => false,
        };
    let folder = if state.download_dir.is_empty() {
        fallback
    } else {
        state.download_dir.clone()
    };
    Page {
        installed: true,
        busy: false,
        status: Some(state),
        folder,
        failed,
    }
}

impl Shell {
    pub(crate) fn flux_settings(
        &mut self,
        request: Command,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pane) = self.settings.plugins.pane.clone() else {
            return;
        };
        if !pane.update(cx, |view, cx| view.begin_flux(request, cx)) {
            return;
        }
        cx.spawn_in(window, async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let program = flea::runtime_program::find(OsStr::new(flux::COMMAND));
                    checked_page(program.as_deref(), request, fallback_folder())
                })
                .await;
            let _ = this.update(cx, |_, cx| {
                pane.update(cx, |view, cx| view.set_flux(result, cx));
            });
        })
        .detach();
    }
}

#[cfg(test)]
#[path = "flux_settings_tests.rs"]
mod tests;
