use super::*;

impl Draw<'_> {
    pub(super) fn grid(&self, columns: &[String], rows: &[(String, [Check; 3])]) -> Div {
        let cell = || div().flex_1().flex().justify_center();
        let mut head = self
            .text(CAPTION)
            .h(self.px(GRID_HEAD))
            .flex()
            .items_center()
            .text_color(self.t.fg)
            .child(div().w(self.px(LABEL_COLUMN)).flex_none());
        for name in columns {
            head = head.child(cell().child(self.caption(name, GRID_HEAD_LINE, self.t.fg)));
        }
        let mut grid = div().flex().flex_col().child(head);
        for (row, (name, checks)) in rows.iter().enumerate() {
            let mut line = self
                .text(BOARD_BODY)
                .h(self.px(LINE_40))
                .flex()
                .items_center()
                .text_color(self.t.fg)
                .child(
                    div()
                        .w(self.px(LABEL_COLUMN))
                        .flex_none()
                        .child(name.clone()),
                );
            for (column, check) in checks.iter().enumerate() {
                let at = row * 3 + column;
                line = line.child(
                    cell().child(
                        self.wired(
                            Control::Check(at),
                            self.check_target(
                                div()
                                    .id(("op3-check", at))
                                    .debug_selector(move || format!("op3-check-{at}"))
                                    .px(px(10.))
                                    .child(self.check(*check)),
                                *check,
                                columns.get(column).map_or_else(
                                    || name.clone(),
                                    |label| format!("{name} {label}"),
                                ),
                                false,
                            ),
                        ),
                    ),
                );
            }
            grid = grid.child(line);
        }
        grid
    }
}
