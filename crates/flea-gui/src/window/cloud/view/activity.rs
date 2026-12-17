use super::*;
impl Browser {
    pub(super) fn activity_view(&self, t: Theme, cx: &Context<Shell>) -> AnyElement {
        let jobs = array(&self.data, "activity");
        let mut list = div()
            .id("cloud-jobs")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px_4();
        if jobs.is_empty() {
            list = list.child(
                div()
                    .py_5()
                    .text_color(t.muted)
                    .child("No recent transfers"),
            )
        }
        for (i, v) in jobs.iter().enumerate() {
            let name = text(v, "path");
            let mut row = line()
                .id(("transfer", i))
                .py_2()
                .border_b_1()
                .border_color(t.muted_frame.opacity(0.4))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(label(name.to_owned()))
                        .child(
                            label(format!("{}   ·   {}", text(v, "drive"), text(v, "detail")))
                                .text_color(t.muted)
                                .text_size(px(12.)),
                        ),
                )
                .child(state(v, t));
            if flag(v, "owned") && text(v, "drive") == self.drive {
                if flag(v, "queued") && (flag(v, "recent") || text(v, "state") == "Waiting") {
                    row = row.child(button("Discard", "Discard", name, t, cx));
                }
                if text(v, "state") == "Error" {
                    row = row.child(button("Retry", "Retry", name, t, cx))
                } else if !flag(v, "recent") && text(v, "state") != "Waiting" {
                    let op = if text(v, "state") == "Paused" {
                        "Resume"
                    } else {
                        "Pause"
                    };
                    row = row
                        .child(button(op, op, name, t, cx))
                        .child(button("Cancel", "Cancel", name, t, cx))
                }
            }
            list = list.child(row);
        }
        list.into_any_element()
    }
}
