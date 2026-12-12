use crate::state::Shell;
use flea::ui_logic_settings_pages::{about, update};
use flea::update_local::Layout;
use gpui::Context;
use std::path::Path;
use std::process::Command;

#[cfg(test)]
#[path = "provenance_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "package_tests.rs"]
mod package_tests;

// Sample input: /usr/bin/flea, which pacman reports as owned by flea.
fn owner(binary: &Path) -> String {
    Command::new("pacman")
        .arg("-Qqo")
        .arg(binary)
        .output()
        .ok()
        .filter(|out| out.status.success())
        .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_owned())
        .unwrap_or_default()
}

// Both pacman queries and the standalone layout check run on the background executor.
pub(super) fn probe() -> (String, about::PackageFacts, bool) {
    let binary = crate::window::startup::binary();
    let owner = owner(&binary);
    let standalone = owner.is_empty()
        && binary
            .parent()
            .is_some_and(|path| !path.as_os_str().is_empty())
        && binary
            .canonicalize()
            .ok()
            .and_then(|path| Layout::detect(&path))
            .is_some();
    let package = if owner.is_empty() {
        about::PackageFacts::default()
    } else {
        Command::new("pacman")
            .args(["-Qi", &owner])
            .env("LC_ALL", "C")
            .output()
            .ok()
            .filter(|out| out.status.success())
            .map(|out| about::package_facts(&String::from_utf8_lossy(&out.stdout)))
            .unwrap_or_default()
    };
    (owner, package, standalone)
}

// Failed package queries leave package and build facts unknown, as v0.3.12 AboutFacts does.
pub(super) fn apply(about: &mut about::Facts, owner: &str, package: &about::PackageFacts) {
    about.source = about::installed_from(owner, package.signed);
    if owner.is_empty() {
        about.package = Some(String::new());
        return;
    }
    if !package.package.is_empty() {
        about.package = Some(package.package.clone());
    }
    if !package.built.is_empty() {
        about.built.clone_from(&package.built);
    }
}

impl Shell {
    /// Apply the About probe while preserving package and standalone update answers.
    pub(super) fn settings_owner(
        &mut self,
        owner: &str,
        package: &about::PackageFacts,
        standalone: bool,
        cx: &mut Context<Self>,
    ) {
        if owner.is_empty() && !standalone && self.settings.update.kind != "standalone" {
            self.settings.update = update::Status {
                state: update::State::Unchecked,
                kind: "unowned".to_owned(),
                ..Default::default()
            };
            self.sync_settings_update(cx);
        }
        if let Some(view) = &self.settings.panel {
            view.update(cx, |view, cx| {
                apply(&mut view.panel.facts.about, owner, package);
                view.panel.rebuild();
                cx.notify();
            });
        }
    }
}
