use super::*;
use crate::row::marks::Mark;
fn icon(name: &str, folder: bool, t: Theme) -> impl IntoElement {
    let mark = if folder {
        Mark::Folder
    } else {
        match name
            .rsplit('.')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase()
            .as_str()
        {
            "jpg" | "png" | "jpeg" | "heic" | "svg" | "webp" => Mark::Image,
            "pdf" | "txt" | "md" | "docx" => Mark::FileText,
            "mp4" | "mov" | "mkv" => Mark::Film,
            "zip" | "tar" | "gz" => Mark::Archive,
            "mp3" | "flac" | "m4a" => Mark::Music,
            _ => Mark::File,
        }
    };
    gpui::canvas(
        |_, _, _| {},
        move |bounds, _, window, cx| {
            let (key, data) = mark.svg();
            let _ = window.paint_svg(
                bounds,
                key,
                Some(data),
                gpui::TransformationMatrix::unit(),
                if folder { t.foreground_bright } else { t.muted },
                cx,
            );
        },
    )
    .size(px(16.))
    .flex_none()
}
impl Browser {
    pub(super) fn files(&self, t: Theme, cx: &Context<Shell>) -> AnyElement {
        let mut list = div()
            .id(SharedString::from(format!(
                "cloud-files-{}-{}-{}",
                self.drive, self.path, self.page
            )))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .px_3();
        if self.rows().is_empty() {
            let msg = if self.failed {
                "Cloud service unavailable"
            } else if matches!(self.data, Json::Null) {
                "Opening…"
            } else if !self.query.is_empty() {
                "No matches in indexed folders"
            } else if !text(&self.data, "seen").is_empty() {
                "This folder is empty"
            } else if text(&self.data, "status") == "Refreshing" {
                "Loading this folder for the first time…"
            } else {
                "This folder hasn't been indexed yet. Reconnect and refresh."
            };
            list = list.child(div().p_5().text_color(t.muted).child(msg));
        }
        for (i, v) in self.rows().iter().enumerate() {
            let target = text(v, "path").to_owned();
            let right = target.clone();
            let folder = flag(v, "folder");
            let selected = self.selected == target;
            let name = if self.query.is_empty() {
                text(v, "name")
            } else {
                &target
            };
            list = list.child(
                line()
                    .id(("cloud-row", i))
                    .h(px(34.))
                    .px_2()
                    .rounded_md()
                    .when(selected, |d| d.bg(t.accent.opacity(0.18)))
                    .when(!selected, |d| d.hover(move |e| e.bg(t.muted.opacity(0.10))))
                    .child(if text(v, "thumb").is_empty() {
                        icon(name, folder, t).into_any_element()
                    } else {
                        gpui::img(std::path::PathBuf::from(text(v, "thumb")))
                            .size(px(19.))
                            .into_any_element()
                    })
                    .child(label(name.to_owned()).flex_1())
                    .when(self.selected.is_empty(), |d| {
                        d.child(
                            label(text(v, "date").to_owned())
                                .text_color(t.muted)
                                .text_size(px(12.)),
                        )
                    })
                    .child(
                        label(text(v, "size").to_owned())
                            .text_color(t.muted)
                            .text_size(px(12.)),
                    )
                    .child(state(v, t).w(px(114.)))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |shell, _, _, cx| {
                            if let Some(b) = shell.cloud.as_mut() {
                                b.act("Select", &right)
                            }
                            cx.notify()
                        }),
                    )
                    .on_click(cx.listener(move |shell, e, _, cx| {
                        let open = matches!(e,gpui::ClickEvent::Mouse(m) if m.down.click_count==2);
                        if let Some(b) = shell.cloud.as_mut() {
                            b.act(
                                if open {
                                    if folder {
                                        "Folder"
                                    } else {
                                        "Open"
                                    }
                                } else {
                                    "Select"
                                },
                                &target,
                            )
                        }
                        cx.notify()
                    })),
            );
        }
        list.into_any_element()
    }
}

impl Browser {
    pub(super) fn preview(&self, t: Theme, cx: &Context<Shell>) -> AnyElement {
        let mut pane = div()
            .id("cloud-preview")
            .w(px(250.))
            .overflow_y_scroll()
            .border_l_1()
            .border_color(t.muted.opacity(0.28))
            .p_2()
            .child(
                label(self.selected.rsplit('/').next().unwrap_or("").to_owned())
                    .p_2()
                    .text_color(t.foreground_bright),
            );
        let children = array(&self.data, "children");
        for child in children {
            let folder = flag(child, "folder");
            let name = text(child, "name");
            pane = pane.child(line().pl_2().child(icon(name, folder, t)).child(button(
                name,
                if folder { "Folder" } else { "Open" },
                text(child, "path"),
                t,
                cx,
            )));
        }
        let more = if children.is_empty() {
            "Open folder for details"
        } else {
            "View all"
        };
        pane.child(button(more, "Folder", &self.selected, t, cx))
            .into_any_element()
    }
}
