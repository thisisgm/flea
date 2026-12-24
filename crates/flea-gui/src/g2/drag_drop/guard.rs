//! Settings > View "Drag files" decides whether a row press that travels may lift its rows (#534).
use super::*;
use flea::ui_logic_drag_drop::FileDragMode;

impl Shell {
    /// Whether the stored mode takes a file drag that starts with the keys held now.
    pub(crate) fn file_drag_allowed(&self, window: &Window) -> bool {
        let modifiers = window.modifiers();
        FileDragMode::stored(&self.launch.settings.data).lifts(modifiers.control, modifiers.shift)
    }

    /// Ends the drag GPUI is starting and gives a neighbour column's press back the click GPUI cancelled for it.
    pub(super) fn refuse_file_drag(&mut self, side: usize, window: &Window, cx: &mut App) {
        if let Some(columns) = self.panes[side]
            .as_mut()
            .and_then(|host| host.columns.as_mut())
        {
            columns.drag_refused(window.mouse_position());
        }
        end(window, cx);
    }
}

/// GPUI holds the drag as soon as its start handler returns; ending it in the same dispatch keeps the listing's
/// focus look, edge scroll and tap as they are for a press that never travelled.
fn end(window: &Window, cx: &mut App) {
    window.defer(cx, |window, cx| {
        cx.stop_active_drag(window);
    });
}
