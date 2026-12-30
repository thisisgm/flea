//! The frame's input: the wheel and keys scroll the document, or a wide table under the wheel, and a click opens an allowed link.
use super::super::{MarkdownView, View};
use super::{Hit, Pointer};
use flea::ui_logic_doc_preview::markdown::{
    markdown_keys::{across, sideways},
    markdown_layout::Metrics,
    markdown_resolve::is_external_link,
};
use gpui::{
    point, px, size, Bounds, Context, Hitbox, HitboxBehavior, MouseUpEvent, Pixels, ScrollEvent,
    TouchPhase, Window,
};

fn inside(rect: (f32, f32, f32, f32), (x, y): (f32, f32)) -> bool {
    x >= rect.0 && y >= rect.1 && x < rect.0 + rect.2 && y < rect.1 + rect.3
}

fn visible_link(hit: &Hit) -> Option<(Bounds<Pixels>, &str)> {
    let Hit::Link { rect, clip, url } = hit else {
        return None;
    };
    let (x, y, w, h) = *rect;
    let visible = Bounds::new(point(px(x), px(y)), size(px(w), px(h))).intersect(clip);
    (visible.size.width > px(0.) && visible.size.height > px(0.) && is_external_link(url))
        .then_some((visible, url))
}

fn link_at(hit: &Hit, (x, y): (f32, f32)) -> Option<&str> {
    let (visible, url) = visible_link(hit)?;
    (px(x) >= visible.left()
        && px(x) < visible.right()
        && px(y) >= visible.top()
        && px(y) < visible.bottom())
    .then_some(url)
}

impl MarkdownView {
    pub(super) fn link_hitboxes(&self, bounds: Bounds<Pixels>, window: &mut Window) -> Vec<Hitbox> {
        if self.selection.dragging() {
            return Vec::new();
        }
        self.hits
            .iter()
            .filter_map(visible_link)
            .map(|(link, _)| {
                let zone = Bounds::new(bounds.origin + link.origin, link.size);
                window.insert_hitbox(zone, HitboxBehavior::Normal)
            })
            .collect()
    }

    fn local(&self, at: gpui::Point<Pixels>) -> (f32, f32) {
        (
            f32::from(at.x) - self.bounds.0,
            f32::from(at.y) - self.bounds.1,
        )
    }

    pub(super) fn wheel(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        let page = size(px(self.frame.0), px(self.frame.1));
        if self.shown_view() == View::Source {
            let dy = f32::from(event.delta.pixel_delta(px(self.source.frame.line), page).y);
            self.source.scroll_by(-dy);
            self.source_pump(cx);
            cx.notify();
            return;
        }
        let delta = crate::input::scroll::wheel_delta(&event.delta, page);
        let (dx, dy) = (f32::from(delta.x), f32::from(delta.y));
        let at = self.local(event.position);
        let table = self.hits.iter().find_map(|hit| match hit {
            Hit::Table { rect, id, most, .. } if *most > 0. && inside(*rect, at) => {
                Some((*id, *most))
            }
            _ => None,
        });
        let (shift, control) = (event.modifiers.shift, event.modifiers.control);
        let touchpad = matches!(event.delta, gpui::ScrollDelta::Pixels(_));
        let taker = if !touchpad {
            table.filter(|_| sideways(dx, dy, shift, control))
        } else {
            match event.touch_phase {
                TouchPhase::Started => {
                    self.pointer = Pointer::default();
                    None
                }
                phase => {
                    if self.pointer.held.is_none()
                        && !self.pointer.document
                        && phase != TouchPhase::Ended
                    {
                        match table.filter(|_| sideways(dx, dy, shift, control)) {
                            Some(found) => self.pointer.held = Some(found),
                            None => self.pointer.document = dx != 0. || dy != 0.,
                        }
                    }
                    let held = self.pointer.held;
                    if phase == TouchPhase::Ended {
                        self.pointer = Pointer::default();
                    }
                    held
                }
            }
        };
        match taker {
            Some((id, most)) => {
                let x = self.tables.entry(id).or_insert(0.);
                *x = (*x - across(dx, dy, shift)).clamp(0., most);
                cx.notify();
            }
            None => {
                let line = px(Metrics::line(self.tokens.body));
                let dy = f32::from(event.delta.pixel_delta(line, page).y);
                self.scroll_to(self.scroll - dy, cx);
            }
        }
    }

    pub(super) fn click(&mut self, event: &MouseUpEvent, cx: &mut Context<Self>) {
        let at = self.local(event.position);
        self.open_link_at(at, cx);
    }

    /// Opens the link under a point of the frame in the default application, true when one opened.
    /// Only a link that names an allowed scheme opens.
    pub fn open_link_at(&mut self, at: (f32, f32), cx: &mut Context<Self>) -> bool {
        let Some(url) = self.hits.iter().find_map(|hit| link_at(hit, at)) else {
            return false;
        };
        cx.open_url(url);
        true
    }

    /// The last frame's links: each one's rect in the frame and its address.
    pub fn links(&self) -> Vec<((f32, f32, f32, f32), String)> {
        self.hits
            .iter()
            .filter_map(|hit| match hit {
                Hit::Link { rect, url, .. } => Some((*rect, url.clone())),
                Hit::Table { .. } => None,
            })
            .collect()
    }

    /// IpcPreviewState.previewTable: the first sideways table's shift, its rect and its first body row's, in window pixels, or `{}`.
    pub fn table_state(&self) -> String {
        use flea::jsondoc::Json;
        let (ox, oy) = self.bounds;
        let rect = |(x, y, w, h): (f32, f32, f32, f32)| {
            let r = |n: f32| n.round();
            Json::Str(format!("{} {} {} {}", r(ox + x), r(oy + y), r(w), r(h)))
        };
        let table = (self.shown_view() == View::Rendered)
            .then(|| {
                self.hits.iter().find_map(|hit| match hit {
                    Hit::Table {
                        rect,
                        id,
                        most,
                        row,
                    } if *most > 0. => Some((rect, id, most, row)),
                    _ => None,
                })
            })
            .flatten();
        let fields = table.map_or_else(Vec::new, |(view, id, most, row)| {
            let shift = self.tables.get(id).copied().unwrap_or(0.).clamp(0., *most);
            vec![
                ("scrollX".into(), Json::Num(shift.round().to_string())),
                ("view".into(), rect(*view)),
                ("row".into(), row.map_or(Json::Str(String::new()), rect)),
            ]
        });
        flea::jsondoc::render(&Json::Obj(fields))
            .trim_end()
            .to_owned()
    }

    fn scroll_to(&mut self, top: f32, cx: &mut Context<Self>) {
        let most = (self.content_height() - self.frame.1).max(0.);
        let top = top.clamp(0., most);
        if top != self.scroll {
            self.scroll = top;
            self.pump(cx);
            cx.notify();
        }
    }

    pub(in crate::g2::doc_preview::markdown) fn scroll_rows(
        &mut self,
        rows: i64,
        cx: &mut Context<Self>,
    ) {
        self.scroll_by(rows as f32 * Metrics::line(self.tokens.body), cx);
    }

    /// Moves the shown view, rendered or Source, by `pixels`, never past either end.
    pub fn scroll_by(&mut self, pixels: f32, cx: &mut Context<Self>) {
        if self.shown_view() == View::Source {
            self.source.scroll_by(pixels);
            self.source_pump(cx);
            cx.notify();
        } else {
            self.scroll_to(self.scroll + pixels, cx);
        }
    }
}

#[test]
fn markdown_hand_covers_only_visible_external_links() {
    let clip = Bounds::new(point(px(8.), px(4.)), size(px(20.), px(12.)));
    let link = |x, url: &str| Hit::Link {
        rect: (x, 0., 40., 20.),
        clip,
        url: url.to_owned(),
    };
    for url in ["https://example.org", "mailto:reader@example.org"] {
        let hit = link(0., url);
        assert_eq!(visible_link(&hit), Some((clip, url)));
        assert_eq!(link_at(&hit, (8., 4.)), Some(url));
        for at in [(7., 5.), (9., 3.), (28., 5.), (9., 16.)] {
            assert_eq!(link_at(&hit, at), None);
        }
        assert_eq!(visible_link(&link(28., url)), None);
    }
    for url in ["notes.md", "#section", "file:///tmp/notes.md"] {
        assert_eq!(visible_link(&link(0., url)), None);
    }
}
