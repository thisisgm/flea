//! Plugin pages use the PDF pager while the document or picture draws its own body.
use super::{
    doc::{self, Chrome},
    Command, Context, Event, Hit, QuickLook,
};
use flea::ui_logic_doc_preview::viewer::{self, Action, Control, Effect, Viewer};
use gpui::{div, prelude::*, px, AnyElement, Pixels, SharedString, Window};
use std::{fs::File, sync::Arc};

pub(crate) struct PluginPage {
    pub index: u32,
    pub total: u32,
    // The backend's bounded cache may unlink this PNG while the card still needs it.
    pub picture: Option<Arc<File>>,
}

impl PluginPage {
    pub(crate) fn has_pager(&self) -> bool {
        self.total > 1
    }

    fn items(&self) -> impl Iterator<Item = viewer::Item> {
        Viewer::default()
            .strip(self.index as usize, self.total as usize)
            .into_iter()
            .take(2)
    }

    fn chrome(&self, catalog: &flea::i18n::I18n) -> Chrome {
        let index = self.index as usize;
        let mut bar = crate::g2::doc_preview::Bar::pages(
            &Viewer::default(),
            index,
            index,
            self.total as usize,
            None,
            catalog,
        );
        bar.items.truncate(2);
        doc::pdf_chrome(Some(bar))
    }

    pub(super) fn bar_min(
        &self,
        catalog: &flea::i18n::I18n,
        scale: crate::g2::type_scale::TypeScale,
        window: &Window,
    ) -> f64 {
        let counter = self.chrome(catalog).counter.unwrap_or_default();
        let controls = controls_width(counter.into(), scale, window);
        // In a compact picture the header sets the minimum. Reserve room for the name.
        f64::from(controls + px(scale.caption * 4.))
    }
}

impl QuickLook {
    pub(super) fn plugin_pager(&self) -> Option<&PluginPage> {
        self.plugin_page.as_ref().filter(|page| page.has_pager())
    }

    pub(super) fn plugin_chrome(&self) -> Option<Chrome> {
        Some(self.plugin_pager()?.chrome(&self.i18n))
    }

    pub(super) fn measure_plugin_bar(&self, window: &Window) -> f64 {
        self.plugin_pager()
            .filter(|page| page.picture.is_some())
            .map_or(0., |page| page.bar_min(&self.i18n, self.scale, window))
    }

    pub(super) fn plugin_tail_fits(
        &self,
        counter: &str,
        tail: &str,
        width: Pixels,
        window: &Window,
    ) -> bool {
        let controls = controls_width(SharedString::from(counter.to_owned()), self.scale, window);
        let tail = caption_width(super::bar::tail_text(tail), self.scale, window);
        controls + self.scale.px(super::look::GAP) + tail <= width
    }

    pub(crate) fn show_plugin_turn_failure(&mut self, cx: &mut Context<Self>) -> bool {
        if !self.expanded {
            return false;
        }
        let timer = cx.background_executor().timer(super::Duration::from_millis(
            crate::strips::status_host::NOTICE_MS,
        ));
        self.plugin_turn_failure = Some(cx.spawn(async move |this, cx| {
            timer.await;
            let _ = this.update(cx, |look, cx| {
                look.clear_plugin_turn_failure();
                cx.notify();
            });
        }));
        cx.notify();
        true
    }

    pub(super) fn clear_plugin_turn_failure(&mut self) {
        self.plugin_turn_failure = None;
    }

    pub(crate) fn clear_plugin_paging(&mut self) {
        self.plugin_page = None;
        self.plugin_bar_min = 0.;
        self.clear_plugin_turn_failure();
        if matches!(self.focused, Some(Hit::Strip(_))) {
            self.focused = None;
        }
        if matches!(self.hovered, Some(Hit::Strip(_))) {
            self.hovered = None;
        }
        if matches!(self.pressed, Some(Hit::Strip(_))) {
            self.pressed = None;
        }
    }

    #[cfg(test)]
    pub(crate) fn has_plugin_turn_failure(&self) -> bool {
        self.plugin_turn_failure.is_some()
    }

    pub(super) fn plugin_turn_notice(&self, look: &super::Look) -> Option<AnyElement> {
        (self.plugin_turn_failure.is_some() && self.expanded).then(|| {
            let message = self.i18n.tr("actions.preview.failed");
            let selector = format!("pv1-turn-error:{message}");
            let pad = self.scale.px(super::look::PAD);
            div()
                .absolute()
                .bottom_0()
                .left_0()
                .right_0()
                .px(pad)
                .py(self.scale.px(super::look::GAP))
                .bg(look.surface)
                .text_size(px(self.scale.caption))
                .text_color(look.error)
                .child(
                    div()
                        .debug_selector(move || selector.clone())
                        .child(SharedString::from(message.clone())),
                )
                .child(crate::accessibility::announcement(
                    "pv1-turn-error",
                    message,
                    true,
                ))
                .into_any_element()
        })
    }

    #[cfg(test)]
    pub(crate) fn plugin_counter(&self) -> Option<String> {
        self.plugin_chrome()?.counter
    }

    fn plugin_walk(&self) -> Option<[(Hit, bool); 3]> {
        let page = self.plugin_pager()?;
        let mut walk = [
            (Hit::Strip(0), false),
            (Hit::Strip(1), false),
            (Hit::Close, true),
        ];
        for (slot, item) in walk.iter_mut().zip(page.items()) {
            slot.1 = item.enabled;
        }
        Some(walk)
    }

    pub(super) fn plugin_focus(&self, previous: Option<Hit>) -> Option<Hit> {
        let walk = self.plugin_walk()?;
        previous.map(|hit| {
            if walk.iter().any(|&(item, enabled)| item == hit && enabled) {
                hit
            } else {
                walk.into_iter()
                    .find_map(|(item, enabled)| enabled.then_some(item))
                    .unwrap_or(Hit::Close)
            }
        })
    }

    pub(super) fn plugin_control(&self, index: usize, cx: &mut Context<Self>) -> bool {
        let Some(page) = self.plugin_pager() else {
            return false;
        };
        if let Some(item) = page.items().nth(index).filter(|item| item.enabled) {
            let step = match item.control {
                Control::Previous => -1,
                Control::Next => 1,
                _ => return false,
            };
            cx.emit(Event::PluginPage(step));
        }
        true
    }

    pub(super) fn plugin_page_action(
        &mut self,
        name: &str,
        cx: &mut Context<Self>,
    ) -> Option<Command> {
        let walk = self.plugin_walk()?;
        if let Some(Effect::Turn(step)) = Action::from_name(name).map(viewer::column_action) {
            if viewer::page_direction(name).is_some()
                && let Some(doc) = self.subject.as_ref().and_then(|subject| subject.body.doc())
                && let doc::View::Code(code) = &doc.view
                && code.update(cx, |code, cx| code.page_if_scrollable(step, cx))
            {
                return Some(Command::Nothing);
            }
            cx.emit(Event::PluginPage(step as i32));
            return Some(Command::Nothing);
        }
        match name {
            "focusNext" | "focusPrevious" | "open" | "preview" | "escape" | "focusPreview" => {
                Some(self.strip_action(&walk, name, cx))
            }
            _ => None,
        }
    }
}

fn controls_width(
    counter: SharedString,
    scale: crate::g2::type_scale::TypeScale,
    window: &Window,
) -> Pixels {
    use super::look::{CHROME_MARK, GAP, PAD};
    // Four gaps between header children plus two inside the pager.
    scale.px(PAD) * 2.
        + scale.px(CHROME_MARK)
        + super::bar::slot_width(scale) * 3.
        + scale.px(GAP) * 6.
        + caption_width(counter, scale, window)
}

fn caption_width(
    text: SharedString,
    scale: crate::g2::type_scale::TypeScale,
    window: &Window,
) -> Pixels {
    let width = crate::g2::status_feedback::caption::measure(
        text,
        window.text_style().font(),
        px(scale.caption),
        px(0.),
        window,
    );
    px(width.ceil())
}
