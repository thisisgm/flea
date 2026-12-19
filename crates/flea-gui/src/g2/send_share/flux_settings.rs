//! Run explicit Flux settings actions off the UI thread and read back the daemon's current state.
use super::{
    flux::{status, timed_args},
    join::process::{exit_code, subprocess},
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
    process::Stdio,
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
        !subprocess(
            &timed_args(&program, STATUS_TIMEOUT_SECS, [action.into()]),
            true,
        )
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|exit| exit.success())
    });
    let read = subprocess(
        &timed_args(
            &program,
            STATUS_TIMEOUT_SECS,
            flux::STATUS_ARGS.map(String::from),
        ),
        true,
    )
    .stdin(Stdio::null())
    .output();
    let state = match read {
        Ok(out) => status(
            std::str::from_utf8(&out.stdout).unwrap_or_default(),
            exit_code(&out.status),
            &String::from_utf8_lossy(&out.stderr),
        ),
        Err(error) => status("", -1, &error.to_string()),
    };
    let failed = failed
        || match request {
            Command::On => !state.receiving(),
            Command::Off => state.receiving(),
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
