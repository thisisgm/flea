//! A `goto` user key: the focused pane moves to the bound folder, checked off the UI thread so a hung mount cannot freeze the window.
use crate::{state::Shell, window::navigate::Step};
use flea::ui_logic_status_feedback::status::Hint;
use gpui::{Context, Window};

#[cfg(test)]
#[path = "user_keys_goto_tests.rs"]
mod tests;

impl Shell {
    /// `written` is the entry's path as keys.toml has it; `~` expands against the home folder now.
    pub(crate) fn goto_key(&mut self, written: &str, window: &mut Window, cx: &mut Context<Self>) {
        let path = crate::path::resolve(written, "/", &self.strip.home);
        let side = self.focus_side;
        let probe = path.clone();
        let is_dir = cx
            .background_executor()
            .spawn(async move { std::fs::metadata(probe).map(|meta| meta.is_dir()) });
        cx.spawn_in(window, async move |this, cx| {
            let is_dir = is_dir.await;
            let _ = this.update_in(cx, |shell, window, cx| {
                shell.goto_checked(side, path, is_dir.ok(), window, cx)
            });
        })
        .detach();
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
        let key = match is_dir {
            Some(true) => {
                let _ = self.step(side, Step::OpenPlace(path), window, cx);
                return;
            }
            Some(false) => "path.not_folder",
            None => "path.missing",
        };
        let text = self.locale.catalog.tr_args(key, &[&path]);
        let Some(host) = self.panes.get_mut(side).and_then(Option::as_mut) else {
            return;
        };
        host.status = text.clone().into();
        self.status_messages(cx, |messages, now| {
            messages.say(&text, true, "", Hint::None, now)
        });
        cx.notify();
    }
}
