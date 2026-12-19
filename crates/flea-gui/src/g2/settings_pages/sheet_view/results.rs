use super::*;
impl SheetView {
    /// The ranked rows at the card's full width: the keyboard hit with its run bold, a dead row dimmed with its reason.
    pub(super) fn results(
        &self,
        measured: &Measured,
        ink: &Ink,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let catalog = &self.sheet.catalog;
        let query = &self.sheet.query;
        let hover = crate::list::hover_wash::HoverWash::on(cx).then_some(ink.hover);
        let mut normal = *ink;
        let selected = if self.sheet.keyboard.is_some() {
            normal.wash14 = ink.surface.blend(ink.accent.opacity(0.22));
            let fill = ink.surface.blend(ink.accent.opacity(0.10));
            let mut on = *ink;
            let ground = crate::palette::color(fill).quantized();
            on.foreground = crate::palette::on_ground(on.foreground, ground, 7.1);
            on.muted = crate::palette::on_ground(on.muted, ground, 5.6);
            on.wash18 = fill;
            on.wash14 = fill.blend(ink.accent.opacity(0.25));
            on
        } else {
            *ink
        };
        // Leave spacers for offscreen rows. Only mounted rows need shaped text and input listeners.
        let mut top = 0.;
        let scroll = self.sheet.scroll;
        let rows = self.sheet.ranked.iter().enumerate().map(|(index, row)| {
            if self.sheet.result_head(index).is_some() {
                top += HEAD_SLOT;
            }
            top += KEY_ROW;
            if self.sheet.keyboard.is_some() && (top < scroll || top > scroll + SHEET_H + KEY_ROW) {
                return div().id(("sheet-spacer", index)).h(px(KEY_ROW)).flex_none();
            }
            let lifted = match self.edit.target() {
                Some(action) => action == row.action,
                None => index == self.sheet.cursor && self.sheet.chosen(),
            };
            let ink = if lifted { &selected } else { &normal };
            let label = row.label.resolve(catalog);
            let label_run = match_of(&label, query).map(|run| (run.start, run.length));
            let keys = self.sheet.result_keys(index);
            let key_run = if label_run.is_none() {
                match_of(keys, query).map(|run| (run.start, run.length))
            } else {
                None
            };
            let place = row.where_.resolve(catalog);
            let reason = row.reason.resolve(catalog);
            let dim = |piece: Div| {
                if row.disabled {
                    piece.opacity(0.55)
                } else {
                    piece
                }
            };
            let mut wording = div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .flex()
                .whitespace_nowrap()
                .child(washed(
                    &label,
                    label_run,
                    lifted && self.sheet.keyboard.is_none(),
                    ink.wash14,
                    0.,
                ));
            if !place.is_empty() {
                wording = wording.child(div().text_color(ink.muted).child(SharedString::from(
                    format!(" {}", catalog.tr_args("settings.sheet.in", &[&place])),
                )));
            }
            div()
                .id(("sheet-result", index))
                .debug_selector({
                    let action = row.action.clone();
                    move || format!("sheet-action-{action}")
                })
                .h(px(KEY_ROW))
                .flex_none()
                .flex()
                .items_center()
                .gap(px(GAP))
                .px(px(PAD))
                .whitespace_nowrap()
                .text_color(ink.foreground)
                .when(lifted, |line| line.bg(ink.wash18))
                .when_some(
                    hover.filter(|_| !lifted && !self.editing()),
                    |line, fill| line.hover(move |s| s.bg(fill)),
                )
                .on_mouse_move(cx.listener(move |view, _, _, cx| {
                    if view.sheet.keyboard.is_none() || view.editing() {
                        return;
                    }
                    if view.sheet.cursor != index || !view.sheet.chosen() {
                        view.sheet.point(index, false);
                        cx.notify();
                    }
                }))
                .on_click(cx.listener(move |view, _, _, cx| {
                    if view.editing() {
                        return;
                    }
                    view.sheet.click(index);
                    view.flush(cx);
                }))
                .child(dim(self.keys(&row.action, keys, key_run, lifted, ink)))
                .child(dim(wording))
                .children(self.edit_buttons(index, &row.action, ink, cx))
                .when(row.disabled && !reason.is_empty(), |line| {
                    line.child(
                        div()
                            .flex_none()
                            .text_color(ink.muted)
                            .child(SharedString::from(reason)),
                    )
                })
        });
        self.body(self.with_heads(rows, ink), cx)
            .when(measured.most - scroll > 1., |body| {
                body.child(Self::fade(0, measured.body, ink))
            })
            .mx(px(-PAD))
            .id("sheet-results")
    }
}
