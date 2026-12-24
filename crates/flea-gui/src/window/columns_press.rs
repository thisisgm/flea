//! The left press on the drawn columns. GPUI cancels its click once a drag starts, so a drag that "Drag files" refuses
//! hands that click back when the press is released inside the slop (#534).
use super::gestures::Hover;
use crate::{input::past_slop, state::Shell};
use gpui::{
    ClickEvent, Context, MouseClickEvent, MouseDownEvent, MouseUpEvent, Pixels, Point, Window,
};

pub(crate) struct Pressed {
    /// The row it went down on. A double click's second press may find none once the first has promoted its folder.
    pub hover: Option<Hover>,
    pub down: MouseDownEvent,
    /// Its drag was refused and it has stayed inside the slop, so its release is still a click.
    click_owed: bool,
}

impl Pressed {
    pub(super) fn new(hover: Option<Hover>, down: &MouseDownEvent) -> Self {
        Self {
            hover,
            down: down.clone(),
            click_owed: false,
        }
    }
}

impl super::Columns {
    pub(crate) fn drag_refused(&mut self, at: Point<Pixels>) {
        if let Some(pressed) = &mut self.pressed {
            pressed.click_owed = !past_slop(pressed.down.position, at);
        }
    }

    /// A press that ever left the slop is no click, even when it comes back.
    pub(crate) fn pointer_travelled(&mut self, at: Point<Pixels>) {
        if let Some(pressed) = &mut self.pressed {
            pressed.click_owed &= !past_slop(pressed.down.position, at);
        }
    }

    /// The down event of a press that is still owed its click, handed out once.
    fn take_owed(&mut self, up: Point<Pixels>) -> Option<MouseDownEvent> {
        self.pointer_travelled(up);
        let pressed = self.pressed.as_mut()?;
        std::mem::take(&mut pressed.click_owed).then(|| pressed.down.clone())
    }
}

impl Shell {
    /// Runs the owed click as a still one: a first tap must end on its own row, a second opens what the first selected.
    pub(super) fn columns_refused_release(
        &mut self,
        side: usize,
        up: &MouseUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let down = self.panes[side]
            .as_mut()
            .and_then(|host| host.columns.as_mut())
            .and_then(|columns| columns.take_owed(up.position));
        if let Some(down) = down {
            let up = up.clone();
            let click = ClickEvent::Mouse(MouseClickEvent { down, up });
            self.columns_clicked_row(side, &click, window, cx);
        }
    }

    /// GPUI gives no click to a press released off the columns, so nothing is owed either.
    pub(super) fn columns_released_outside(&mut self, side: usize) {
        if let Some(columns) = self.panes[side]
            .as_mut()
            .and_then(|host| host.columns.as_mut())
        {
            columns.pressed = None;
        }
    }
}
