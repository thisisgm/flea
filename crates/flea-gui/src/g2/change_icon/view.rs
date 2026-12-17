use super::{Card, Host, Phase};
use crate::{
    g2::{
        context_menus::app_icons, file_ops::palette::CardPalette, settings_pages::input::Field,
        status_feedback::caption::Tracked,
    },
    list::Palette,
    palette::Theme,
    row::marks::Mark,
};
use flea::ui_logic_file_ops::card;
use gpui::{
    canvas, div, prelude::*, px, AnyElement, ClickEvent, Context, Div, ElementId, FocusHandle,
    FontWeight, Hsla, MouseButton, Stateful, TransformationMatrix, Window,
};

use super::keys::{Stop, PRESETS};

impl gpui::Render for Card {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_editor();
        let theme = cx.try_global::<Theme>().copied().unwrap_or_default();
        let palette = CardPalette::from_list(
            &Palette::inherited(&window.text_style(), theme),
            self.corner,
        );
        let editable = self.editable();
        let valid = flea::custom_icons::valid_value(&self.draft);
        let is_dir = self.directory.is_some();
        let preview = valid.then(|| {
            app_icons::load_for(
                [self.draft.clone()],
                40.,
                Some((window.window_handle(), cx.entity_id())),
                window,
                cx,
            );
            preview_mark(self.draft.clone(), is_dir, 40., palette.muted)
        });
        let label = self.catalog.tr("dialogs.change_icon.input");
        let field_label = div()
            .text_size(self.typeface.caption)
            .line_height(px(card::FIELD_LABEL_LINE))
            .text_color(palette.muted)
            .child(Tracked::caption(
                &label,
                &self.catalog.locale().code,
                self.typeface.font.clone(),
                self.typeface.caption,
                px(card::FIELD_LABEL_LINE),
                palette.muted,
            ));
        let field = div()
            .flex()
            .w_full()
            .h(px(36.))
            .items_center()
            .px(px(8.))
            .bg(palette.background)
            .border_1()
            .border_color(focus_ink(
                &self.focus.input,
                window,
                palette,
                palette.accent_frame,
            ))
            .track_focus(&self.focus.input)
            .rounded(px(self.corner))
            .child(Field::mount(cx.entity(), &self.typeface, editable));
        let checkbox = self.directory.map(|checked| {
            let label = self.catalog.tr("dialogs.change_icon.also_directory");
            let focus = self.focus.at(Stop::Directory);
            let focused = focus.is_focused(window);
            let check_box = div()
                .size(px(15.))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .border_2()
                .rounded(px(self.corner / 2.))
                .border_color(if checked || focused {
                    palette.foreground
                } else {
                    palette.muted_frame
                })
                .when(checked, |mark| {
                    mark.bg(palette.foreground)
                        .child(crate::g2::settings_pages::marks::mark(
                            "checkmark-bold",
                            12.,
                            palette.surface,
                        ))
                });
            // A focused filled box takes an outer ring 2px outside it, matching Permissions/Settings.
            let check_slot = if focused && checked {
                div()
                    .relative()
                    .flex_none()
                    .child(check_box)
                    .child(
                        div()
                            .absolute()
                            .top(px(-2.))
                            .left(px(-2.))
                            .right(px(-2.))
                            .bottom(px(-2.))
                            .border_1()
                            .border_color(palette.foreground)
                            .rounded(px(self.corner / 2.)),
                    )
                    .into_any_element()
            } else {
                check_box.into_any_element()
            };
            crate::accessibility::checkbox(
                div().id("change-icon-directory").track_focus(focus),
                label.clone(),
                if checked {
                    gpui::accesskit::Toggled::True
                } else {
                    gpui::accesskit::Toggled::False
                },
                editable,
            )
            .flex()
            .items_center()
            .gap(px(8.))
            .child(check_slot)
            .child(label)
            .when(editable, |row| {
                row.on_click(cx.listener(|card, event: &ClickEvent, window, cx| {
                    if !matches!(event, ClickEvent::Keyboard(_)) {
                        card.activate(Stop::Directory, window, cx);
                    }
                }))
            })
        });
        let presets = PRESETS.into_iter().enumerate().map(|(index, preset)| {
            self.button(
                ("change-icon-preset", index),
                preset.to_owned(),
                Stop::Preset(index),
                palette,
                editable,
                window,
                cx,
            )
        });
        let reset = self.button(
            "change-icon-reset",
            self.catalog.tr("dialogs.change_icon.reset"),
            Stop::Reset,
            palette,
            editable,
            window,
            cx,
        );
        let cancel = self.button(
            "change-icon-cancel",
            self.catalog.tr("dialogs.output.cancel"),
            Stop::Cancel,
            palette,
            self.phase != Phase::Saving,
            window,
            cx,
        );
        let apply = self.button(
            "change-icon-apply",
            self.catalog.tr("dialogs.change_icon.apply"),
            Stop::Apply,
            palette,
            editable && valid,
            window,
            cx,
        );
        let width = (f32::from(window.viewport_size().width) - 24.).clamp(0., 540.);
        let header = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap(px(card::NAME_GAP))
            .child(
                div()
                    .text_size(px(card::TITLE_SIZE))
                    .font_weight(FontWeight::BOLD)
                    .text_color(palette.foreground)
                    .child(self.catalog.tr("dialogs.change_icon.title")),
            )
            .child(
                div()
                    .flex_none()
                    .text_size(self.typeface.caption)
                    .text_color(palette.muted)
                    .child(self.catalog.tr("jobs.esc")),
            );
        let rule = div()
            .flex_none()
            .h(px(1.))
            .bg(palette.muted_frame.opacity(card::RULE_ALPHA));
        let card = div()
            .id("change-icon-card")
            .debug_selector(|| "change-icon-card".into())
            .w(px(width))
            .flex()
            .flex_col()
            .gap(px(card::GAP))
            .p(px(card::PADDING))
            .bg(palette.surface)
            .border_1()
            .border_color(palette.muted_frame)
            .rounded(px(self.corner))
            .text_color(palette.foreground)
            .font_family(self.typeface.font.family.clone())
            .text_size(self.typeface.body)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(header)
            .child(rule)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(card::GAP))
                    .child(
                        div()
                            .size(px(55.))
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .border_1()
                            .border_color(palette.muted_frame)
                            .rounded(px(self.corner))
                            .children(preview),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(card::FIELD_LABEL_GAP))
                            .child(field_label)
                            .child(field),
                    ),
            )
            .child(div().flex().flex_wrap().gap(px(5.)).children(presets))
            .children(checkbox)
            .when(self.phase == Phase::Failed, |card| {
                card.child(
                    div()
                        .text_color(palette.error_on_surface)
                        .child(self.catalog.tr("dialogs.change_icon.failed"))
                        .child(div().child(self.error.clone())),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .justify_end()
                    .gap(px(card::BUTTON_GAP))
                    .mt(px(card::BUTTONS_MARGIN))
                    .child(reset)
                    .child(cancel)
                    .child(apply),
            );
        crate::g2::file_ops::view::scrim(&palette, 0, div().child(card))
            .track_focus(&self.scrim_focus)
            .on_key_down(cx.listener(Self::key))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|card, _, window, cx| {
                    if card.phase != Phase::Saving {
                        card.close(window, cx);
                    }
                }),
            )
    }
}

impl Card {
    #[allow(clippy::too_many_arguments)]
    fn button(
        &self,
        id: impl Into<ElementId>,
        label: String,
        stop: Stop,
        palette: CardPalette,
        enabled: bool,
        window: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let focus = self.focus.at(stop);
        let focused = focus.is_focused(window);
        let primary = matches!(stop, Stop::Apply) && enabled;
        let selected_preset = matches!(stop, Stop::Preset(index) if self.draft == PRESETS[index]);
        let accented = primary || selected_preset;
        let frame = match (focused, accented) {
            (true, _) => palette.foreground,
            (false, true) => palette.accent_frame,
            (false, false) => palette.muted_frame,
        };
        crate::accessibility::button(
            div().id(id).track_focus(focus),
            label.clone(),
            selected_preset.then_some(true),
            enabled,
        )
        .h(px(card::BUTTON_HEIGHT))
        .px(px(card::BUTTON_PAD_X))
        .flex()
        .items_center()
        .border_1()
        .border_color(frame)
        .rounded(px(palette.radius))
        .text_color(palette.foreground)
        .when(accented, |button| {
            button.bg(palette.accent.opacity(card::PRIMARY_WASH))
        })
        .when(!enabled, |button| button.opacity(card::DISABLED_ALPHA))
        .when(enabled, |button| {
            button
                .hover(move |style| style.bg(palette.foreground.opacity(card::HOVER_WASH)))
                .active(move |style| style.bg(palette.foreground.opacity(card::PRESS_WASH)))
                .on_click(cx.listener(move |card, event: &ClickEvent, window, cx| {
                    if matches!(event, ClickEvent::Keyboard(_)) {
                        return;
                    }
                    card.activate(stop, window, cx);
                    if matches!(stop, Stop::Preset(_)) {
                        window.focus(&card.focus.input, cx);
                    }
                }))
        })
        .child(label)
    }
}

fn preview_mark(path: String, is_dir: bool, logical: f32, ink: Hsla) -> AnyElement {
    let fallback = if is_dir || path.starts_with("folder") {
        "folder"
    } else {
        "file"
    };
    canvas(
        |_, _, _| (),
        move |at, _, window, cx| {
            if !app_icons::paint(&path, logical, at, window, cx) {
                let (key, data) = Mark::for_row(fallback, 0).svg();
                let _ =
                    window.paint_svg(at, key, Some(data), TransformationMatrix::unit(), ink, cx);
            }
        },
    )
    .size(px(logical))
    .flex_none()
    .into_any_element()
}

fn focus_ink(focus: &FocusHandle, window: &Window, palette: CardPalette, focused: Hsla) -> Hsla {
    if focus.is_focused(window) {
        focused
    } else {
        palette.muted_frame
    }
}
