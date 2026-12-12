//! The footer shares space with the message line that currently owns it.
use super::Footer;
use crate::g2::status_feedback::line::Drawn;
use crate::state::Shell;
use flea::ui_logic_status_feedback::status::Hint;
use gpui::Context;

impl Footer {
    pub(super) fn disk_zone(&self, measured: f32, available: f32, cx: &gpui::App) -> f32 {
        // Only the local line wakes this footer on every notice change. Keep
        // the centre reserved while an external producer owns it.
        if measured <= self.zone_width
            || self.external_line.is_some()
            || self.line.read(cx).drawn() != &Drawn::default()
        {
            return self.zone_width;
        }
        self.zone_width.max(measured.ceil().min(available.floor()))
    }
}

pub(super) fn note(shell: &mut Shell, text: &str, cx: &mut Context<Shell>) {
    shell.sync_footer_owner(cx);
    let footer = shell.footer(cx);
    let line = footer.read_with(cx, |footer, _| footer.message_line());
    line.update(cx, |line, cx| {
        line.update(cx, |messages, now| {
            messages.say(text, false, "", Hint::None, now)
        });
    });
}
