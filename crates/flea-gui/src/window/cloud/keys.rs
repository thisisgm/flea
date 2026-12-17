use super::*;
impl Shell {
    pub(super) fn cloud_key(
        &mut self,
        event: &KeyDownEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(b) = self.cloud.as_mut() else { return };
        cx.stop_propagation();
        let k = &event.keystroke;
        let selected = b.selected.clone();
        let rows = b.rows();
        let pos = rows.iter().position(|v| text(v, "path") == selected);
        if k.key == "escape" {
            if !b.confirm.is_empty() {
                b.confirm.clear()
            } else if b.search || !b.query.is_empty() {
                b.act("Reset", "")
            } else if b.activity {
                b.activity = false
            } else {
                b.visible = false
            }
        } else if b.activity {
            if k.key == "f5" {
                b.send("Refresh", "")
            }
        } else if b.search {
            match k.key.as_str() {
                "enter" => b.search = false,
                "backspace" => {
                    b.query.pop();
                }
                _ => {
                    if let Some(s) = &k.key_char {
                        b.query.push_str(s)
                    }
                }
            }
            b.page = 0;
            b.selected.clear();
            b.send("View", "");
        } else {
            match k.key.as_str() {
                "up" | "down" if !rows.is_empty() => {
                    let i = pos.map_or(0, |p| {
                        if k.key == "up" {
                            p.saturating_sub(1)
                        } else {
                            (p + 1).min(rows.len() - 1)
                        }
                    });
                    let path = text(&rows[i], "path").to_owned();
                    b.scroll.scroll_to_item(i);
                    b.act("Select", &path)
                }
                "enter" | "right" if pos.is_some() => {
                    let folder = flag(&rows[pos.unwrap()], "folder");
                    b.act(if folder { "Folder" } else { "Open" }, &selected)
                }
                "left" | "backspace" => b.act("Up", ""),
                "f5" => b.act("Refresh", ""),
                "/" | "f" if k.key == "/" || k.modifiers.control => b.act("Search", ""),
                _ => (),
            }
        }
        cx.notify();
    }
}
