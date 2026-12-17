mod activity;
mod rows;
use super::*;
use crate::palette::Theme;
use gpui::{div, prelude::*, px, relative, AnyElement, Div, MouseButton, SharedString};

fn line() -> Div {
    div().flex().flex_row().items_center().gap_2().min_w_0()
}
fn label(s: impl Into<SharedString>) -> Div {
    div()
        .min_w_0()
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis()
        .child(s.into())
}
fn button(
    title: impl Into<String>,
    op: &'static str,
    target: &str,
    t: Theme,
    cx: &Context<Shell>,
) -> AnyElement {
    let key = target.to_owned();
    line()
        .id(SharedString::from(format!("cloud-{op}-{target}")))
        .px_2()
        .h(px(28.))
        .rounded_md()
        .cursor_pointer()
        .text_size(px(13.))
        .text_color(t.foreground)
        .hover(move |e| e.bg(t.muted.opacity(0.18)))
        .child(label(title.into()))
        .on_click(cx.listener(move |shell, _, window, cx| {
            cx.stop_propagation();
            if op == "Live" {
                shell.show_live(window, cx);
                cx.notify();
                return;
            }
            if let Some(b) = shell.cloud.as_mut() {
                b.act(op, &key)
            }
            cx.notify();
        }))
        .into_any_element()
}
fn state(v: &Json, t: Theme) -> Div {
    let name = text(v, "state");
    let (mark, color) = match name {
        "Uploading" | "Uploaded" => ("↑", t.accent),
        "Downloading" | "Downloaded" => ("↓", t.accent),
        "Local" | "Saved" => ("✓", t.executable),
        "Pinned" => ("◆", t.executable),
        "Cloud" => ("☁", t.muted),
        "Conflict" | "Error" | "Older copy" => ("!", t.error),
        "Pending" | "Retrying" | "Paused" => ("◷", t.metadata),
        _ => ("", t.muted),
    };
    let mut status = line().justify_end().text_color(color).text_size(px(12.));
    if v.get("percent")
        .and_then(Json::as_f64)
        .is_some_and(|p| p >= 0.)
    {
        let n = num(v, "percent");
        status = status
            .child(
                div()
                    .w(px(46.))
                    .h(px(3.))
                    .rounded_full()
                    .bg(t.muted.opacity(0.2))
                    .child(
                        div()
                            .h_full()
                            .rounded_full()
                            .bg(color)
                            .w(relative(n as f32 / 100.)),
                    ),
            )
            .child(format!("{mark} {n}%"));
    } else {
        status = status.child(format!("{mark} {name}"));
    }
    status
}

impl Browser {
    fn tools(&self, t: Theme, cx: &Context<Shell>) -> Div {
        let mut bar = line()
            .px_3()
            .h(px(40.))
            .flex_shrink_0()
            .border_t_1()
            .border_color(t.muted.opacity(0.28));
        if !self.confirm.is_empty() {
            let (question, op) = match self.confirm.as_str() {
                "Remove" => (
                    "Remove local downloads? Cloud originals stay intact.",
                    "Remove",
                ),
                "Publish" => ("Upload the draft as a new file?", "Publish"),
                _ => (
                    "Clear this drive’s index? Downloads and drafts stay on disk.",
                    "Clear",
                ),
            };
            return bar
                .child(label(question).flex_1())
                .child(button("Cancel", "Dismiss", "", t, cx))
                .child(button("Confirm", op, &self.selected, t, cx));
        }
        if let Some(v) = self
            .rows()
            .iter()
            .find(|r| text(r, "path") == self.selected)
            .filter(|_| !self.activity)
        {
            let path = &self.selected;
            let folder = flag(v, "folder");
            bar = bar.child(button(
                "Open",
                if folder { "Folder" } else { "Open" },
                path,
                t,
                cx,
            ));
            if !folder {
                bar = bar
                    .child(button("Download", "Download", path, t, cx))
                    .child(button(
                        if flag(v, "draft") {
                            "Open draft"
                        } else {
                            "Edit copy"
                        },
                        "Edit",
                        path,
                        t,
                        cx,
                    ));
                if flag(v, "local") {
                    bar = bar.child(button("Save copy", "Save", path, t, cx))
                }
                if flag(v, "draft") {
                    bar = bar.child(button("Publish copy", "Publish", path, t, cx))
                }
            }
            if text(v, "state") != "Pinned" {
                bar = bar.child(button("Keep offline", "Pin", path, t, cx))
            }
            if flag(v, "local") || folder {
                bar = bar.child(button("Remove download", "Remove", path, t, cx))
            }
            return bar;
        }
        bar.child(
            label(format!(
                "{} offline   ·   {}",
                text(&self.data, "storage"),
                if flag(&self.data, "telemetry") {
                    "Transfer monitoring on"
                } else {
                    "Mount activity unavailable"
                }
            ))
            .text_size(px(12.))
            .text_color(t.muted)
            .flex_1(),
        )
        .child(button("Clear index", "Clear", "", t, cx))
    }
}

impl Shell {
    pub(crate) fn cloud_view(&self, window: &Window, cx: &Context<Self>) -> Div {
        let b = self.cloud.as_ref().unwrap();
        let data = &b.data;
        let t = cx.try_global::<Theme>().copied().unwrap_or_default();
        let compact = window.viewport_size().width < px(760.);
        let active = array(data, "activity")
            .iter()
            .filter(|v| !flag(v, "recent"))
            .count();
        let header = line()
            .h(px(46.))
            .flex_shrink_0()
            .px_3()
            .border_b_1()
            .border_color(t.muted.opacity(0.28))
            .child(button("←", "Back", "", t, cx))
            .child(button("↑", "Up", "", t, cx))
            .child(
                label(if b.activity {
                    "Cloud activity".into()
                } else if b.path.is_empty() {
                    if b.drive == "Apple" {
                        "iCloud Drive".to_owned()
                    } else {
                        "Google Drive".to_owned()
                    }
                } else {
                    b.path.replace('/', "  /  ")
                })
                .flex_1(),
            )
            .when(!b.activity, |d| {
                d.child(button("↑  Upload", "Upload", "", t, cx))
            })
            .child(button("↻", "Refresh", "", t, cx))
            .child(button(
                if b.activity {
                    "Files".into()
                } else if active > 0 {
                    format!("⇅  {active}")
                } else {
                    "⇅  Activity".into()
                },
                "Activity",
                "",
                t,
                cx,
            ))
            .child(button("×", "Close", "", t, cx));
        let mut rail = div()
            .flex()
            .flex_col()
            .gap_2()
            .p_2()
            .w(px(if compact { 116. } else { 170. }))
            .flex_shrink_0()
            .bg(t.surface)
            .border_r_1()
            .border_color(t.muted.opacity(0.28))
            .child(label("CLOUD").p_2().text_size(px(11.)).text_color(t.muted));
        for (drive, title) in [("Apple", "iCloud"), ("Google", "Google Drive")] {
            let status = if b.drive == drive {
                text(data, "status")
            } else {
                data.get("providers").map_or("", |v| text(v, drive))
            };
            rail = rail.child(
                div()
                    .rounded_md()
                    .when(b.drive == drive, |e| e.bg(t.accent.opacity(0.14)))
                    .child(button(title, "Drive", drive, t, cx))
                    .child(
                        label(format!("●  {status}"))
                            .text_size(px(11.))
                            .px_2()
                            .pb_2()
                            .text_color(match status {
                                "Connected" => t.executable,
                                "Offline" | "Sign in required" => t.error,
                                _ => t.muted,
                            }),
                    ),
            );
        }
        rail = rail
            .child(div().flex_1())
            .when(text(data, "status") == "Connected", |d| {
                d.child(button("Live folder", "Live", "", t, cx))
            })
            .child(button("Reconnect", "Reconnect", "", t, cx))
            .child(button("Back to files", "Close", "", t, cx));
        let mut main = div().flex().flex_col().flex_1().min_w_0().min_h_0();
        if b.activity {
            main = main.child(b.activity_view(t, cx))
        } else {
            let search = if b.search {
                format!("{}│", b.query)
            } else if b.query.is_empty() {
                "Search indexed folders   /".to_owned()
            } else {
                b.query.clone()
            };
            let mut options = line()
                .px_3()
                .h(px(44.))
                .flex_shrink_0()
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .rounded_md()
                        .bg(t.muted.opacity(0.1))
                        .child(button(search, "Search", "", t, cx)),
                )
                .when(!b.query.is_empty(), |d| {
                    d.child(button("×", "Reset", "", t, cx))
                })
                .child(button(
                    format!("{} {}", b.order, if b.order == "Name" { "↑" } else { "↓" }),
                    "Sort",
                    "",
                    t,
                    cx,
                ))
                .child(button(
                    if b.hidden {
                        "Hide dotfiles"
                    } else {
                        "Show hidden"
                    },
                    "Hidden",
                    "",
                    t,
                    cx,
                ));
            if b.page > 0 {
                options = options.child(button("‹", "Previous", "", t, cx))
            }
            if b.page + 1 < num(data, "pages") {
                options = options.child(button("›", "Next", "", t, cx))
            }
            let content = line()
                .gap_0()
                .items_stretch()
                .flex_1()
                .min_h_0()
                .child(b.files(t, cx))
                .when(
                    !compact && !b.selected.is_empty() && b.selected == text(data, "preview"),
                    |d| d.child(b.preview(t, cx)),
                );
            main = main.child(options).child(content);
        }
        let status = text(data, "status");
        let note = text(data, "note");
        let seen = text(data, "seen");
        let info = if b.failed {
            "Cloud service stopped · reopen Flea".to_owned()
        } else if !note.is_empty() {
            note.to_owned()
        } else {
            format!(
                "{}   ·   {} items   {}{}",
                status,
                num(data, "count"),
                if seen.is_empty() {
                    ""
                } else {
                    "·   Last read  "
                },
                seen
            )
        };
        main = main.child(
            line()
                .px_4()
                .h(px(32.))
                .flex_shrink_0()
                .text_size(px(12.))
                .text_color(if matches!(status, "Offline" | "Sign in required") {
                    t.error
                } else {
                    t.muted
                })
                .child(label(info).flex_1())
                .when(status == "Sign in required", |d| {
                    d.child(button("Sign in", "Reconnect", "", t, cx))
                }),
        );
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(t.background)
            .text_color(t.foreground)
            .text_size(px(14.))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::cloud_key))
            .child(header)
            .child(
                line()
                    .gap_0()
                    .items_stretch()
                    .flex_1()
                    .min_h_0()
                    .child(rail)
                    .child(main),
            )
            .child(b.tools(t, cx))
    }
}
