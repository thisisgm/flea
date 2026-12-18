//! A `goto` user key: the focused pane moves to the bound folder, checked off the UI thread so a hung mount cannot freeze the window.
use crate::{path::Said, state::Shell, window::navigate::Step};
use gpui::{Context, Window};

#[cfg(test)]
#[path = "user_keys_goto_tests.rs"]
mod tests;

impl Shell {
    /// `written` is the entry's path as keys.toml has it; `~` expands against the home folder now.
    pub(crate) fn goto_key(&mut self, written: &str, window: &mut Window, cx: &mut Context<Self>) {
        let side = self.focus_side;
        // Without a home folder `~` names nothing, so it is said missing as written rather than read as "/~".
        if self.strip.home.is_empty() && written.starts_with('~') {
            self.goto_checked(side, written.to_owned(), None, window, cx);
            return;
        }
        // Expanded without the typed bar's trimming, so a quoted trailing space names its own folder.
        let path = match written.strip_prefix('~') {
            Some(rest) => crate::path::normalize(&format!("{}{rest}", self.strip.home)),
            None => crate::path::normalize(written),
        };
        let probe = path.clone();
        let is_dir = cx
            .background_executor()
            .spawn(async move { std::fs::metadata(probe).map(|meta| meta.is_dir()) });
        let Some(host) = self.panes[side].as_mut() else {
            return;
        };
        let from = host.pane.place().to_owned();
        let task = cx.spawn_in(window, async move |this, cx| {
            let is_dir = is_dir.await;
            let _ = this.update_in(cx, |shell, window, cx| {
                // A pane that moved by other means while the check ran stays where it went.
                let here = shell.panes[side].as_ref().map(|host| host.pane.place());
                if here == Some(from.as_str()) {
                    shell.goto_checked(side, path, is_dir.ok(), window, cx)
                }
            });
        });
        host.goto = Some(task);
    }

    // A folder opens through the rail's own step, which keeps history and ignores the folder already shown.
    fn goto_checked(
        &mut self,
        side: usize,
        path: String,
        is_dir: Option<bool>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let said = match is_dir {
            Some(true) => {
                let _ = self.step(side, Step::OpenPlace(path), window, cx);
                return;
            }
            Some(false) => Said::NotFolder(path),
            None => Said::Missing(path),
        };
        let text = said.text(&self.locale.catalog);
        self.say_path(side, &text, true, cx);
    }
}
