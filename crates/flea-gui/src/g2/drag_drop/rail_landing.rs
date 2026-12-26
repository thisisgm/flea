//! The rail hands released drops to the existing transfer, Trash or Taildrop owner.
use super::{super::wide::Then, *};
use flea::ui_logic_file_clipboard::row_path;

impl Shell {
    /// Hands the rail's rows this window's drop receiver; the rows call it with no lease held.
    pub(crate) fn receive_rail_drops(&mut self, cx: &mut Context<Self>) {
        let Some(join) = &self.rail else {
            return;
        };
        let shell = cx.entity().downgrade();
        join.places.update(cx, |producer, _| {
            producer.drop_sink = Some(Rc::new(move |window, cx| {
                let _ = shell.update(cx, |shell, cx| shell.land_rail_drag(window, cx));
            }));
        });
    }

    /// This window's row drag was released on the rail: the row under the pointer takes it, or nothing happens.
    pub(crate) fn land_rail_drag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let key = window_key(window);
        let point = window.mouse_position();
        self.clear_rail_aim(window, cx);
        let Some(mut lift) = cx.default_global::<Drags>().take(key) else {
            return;
        };
        if !lift.travelled(at(point)) || self.jobs_card_at(point, cx) {
            return;
        }
        // Names still on their way: the held rows settle the place now, and the drop checks every name once it has them.
        let named = lift.paths.is_some();
        if !named {
            lift.paths = self.held_paths(&lift);
        }
        let target = self.rail_target(point, &lift, cx);
        if !named {
            lift.paths = None;
        }
        let Some((_, side, _, place)) = target else {
            return;
        };
        let modifiers = window.modifiers();
        let then = match place {
            Place::Trash => Then::Trash,
            Place::Taildrop(id) => Then::Taildrop(id),
            Place::Folder(dest) => Then::Into(dest),
        };
        let owned = Owned::Own {
            lift,
            ctrl: modifiers.control,
            shift: modifiers.shift,
        };
        self.land_then(side, then, owned, window, cx);
    }

    fn held_paths(&self, lift: &Lift) -> Option<Vec<String>> {
        let host = self.panes.get(lift.side)?.as_ref()?;
        let held = &host.pane.held;
        let rows = lift.rows.iter().filter_map(|row| held.row(*row));
        (held.listing == lift.listing)
            .then(|| rows.map(|row| row_path(&host.path, &row.name)).collect())
    }

    /// A rail Trash drop of a resolved lift.
    pub(in super::super) fn trash_lift(&mut self, lift: &Lift, cx: &mut Context<Self>) {
        let Some(paths) = lift.paths.clone() else {
            return;
        };
        let line = dropping::Request::Paths(paths).line();
        // dd's cursor anchor only while the source pane still lists the rows it lifted.
        let current = self.panes[lift.side]
            .as_ref()
            .is_some_and(|host| host.pane.held.listing == lift.listing);
        self.trash_dropped(lift.side, line, &lift.rows, current, cx);
    }
}
