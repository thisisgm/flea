//! One detached `flea --icons sync` per launch, started by the window's first presented frame.
use gpui::{App, Window};
use std::{
    ffi::OsStr,
    os::unix::process::CommandExt,
    path::Path,
    process::{Command, Stdio},
};

const HELPER: &str = "omarchy-theme-set-icons";

/// Only the ordinary window arms this; the picker, headless commands and non-Omarchy desktops never do.
pub fn after_first_frame(window: &mut Window, cx: &App) {
    if !std::env::var_os("PATH").is_some_and(|path| on_path(&path)) {
        return;
    }
    once_presented(window, cx, || {
        let started = std::thread::Builder::new()
            .name("flea-icon-sync".into())
            .spawn(run);
        if let Err(error) = started {
            eprintln!("flea-gui: icon sync could not start: {error}");
        }
    });
}

fn once_presented(window: &mut Window, cx: &App, start: impl FnOnce() + 'static) {
    let mut start = Some(start);
    window
        .observe_frame_presented(cx, move |_, _| {
            if let Some(start) = start.take() {
                start();
            }
        })
        .detach();
}

fn run() {
    // Off Omarchy there is nothing to sync, so no process starts either.
    if !std::env::var_os("PATH").is_some_and(|path| on_path(&path)) {
        return;
    }
    match command(&super::startup::binary()).status() {
        Ok(status) if status.success() => {}
        Ok(status) => eprintln!("flea-gui: icon sync could not finish ({status})"),
        Err(error) => eprintln!("flea-gui: icon sync could not start: {error}"),
    }
}

fn on_path(path: &OsStr) -> bool {
    std::env::split_paths(path).any(|dir| dir.join(HELPER).is_file())
}

/// Its own process group and no shared stdio, so closing the window or its terminal leaves a redraw to finish.
fn command(binary: &Path) -> Command {
    let mut command = Command::new(binary);
    command
        .args(["--icons", "sync"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0);
    command
}

#[cfg(test)]
#[path = "icon_sync_tests.rs"]
mod tests;
