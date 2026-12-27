//! The dialog shell, its scrim and every operations card, drawn from the model with theme roles only.
pub use super::activity::{block, jobs_card};
pub(super) use super::activity::{jobs_snapshot, small};
pub(crate) use super::confirmation::{delete_body, delete_title};
use super::geometry::Metrics;
use super::glyph::{Glyph, Paint};
use super::line::Line;
use super::model::{Dialog, Operations};
use super::palette::CardPalette;
use super::press::Press;
use crate::row::marks::Mark;
use flea::i18n::I18n;
use flea::ui_logic_file_ops::{
    card::{self, ButtonState, Kind},
    collide::{self, Choice},
};
use gpui::{
    div, prelude::*, px, relative, AnyElement, Div, ElementId, FontWeight, Hsla, SharedString,
    Stateful,
};
use std::time::Instant;

/// The pointer's state over the card's buttons, kept by the host and read by every button it draws.
#[derive(Clone, Copy, Debug, Default)]
pub struct Pointer {
    pub hovered: Option<Press>,
    pub pressed: Option<Press>,
    // The last press edge: which button, held or released, and when.
    pub motion: Option<(Press, bool, Instant)>,
}

/// What every draw call reads: the roles, the words, the pointer, and how a button is wired to its press.
pub struct Scene<'a> {
    pub copy_field: Option<gpui::Entity<super::host::Overlay>>,
    pub(crate) frame: Option<&'a super::measured::Frame>,
    pub typeface: &'a crate::list::Typeface,
    pub palette: &'a CardPalette,
    pub catalog: &'a I18n,
    pub pointer: &'a Pointer,
    pub wire: &'a dyn Fn(Press, Stateful<Div>) -> Stateful<Div>,
    // Fixed mode seconds for a capture; None animates.
    pub pinned: Option<f32>,
    pub feedback: Option<(u64, &'a crate::g2::status_feedback::observe::Paint)>,
}

impl Scene<'_> {
    pub(super) fn track<D: ParentElement>(&self, div: D, name: &str, text: String) -> D {
        match self.frame {
            Some(frame) => frame.track(div, name.into(), text),
            None => div,
        }
    }
}

// One button, with its look decided by the shared rule before any colour is picked.
pub fn button(scene: &Scene, press: Press, label: String, mut state: ButtonState) -> Stateful<Div> {
    let (palette, pointer) = (scene.palette, scene.pointer);
    let m = Metrics::new(scene.typeface);
    // A held press shows only while the pointer stays over its button, since only a release there activates.
    state.hovered = pointer.hovered == Some(press);
    state.pressed = state.hovered && pointer.pressed == Some(press);
    let out = div()
        .id(ElementId::NamedInteger(
            SharedString::new_static("op1-press"),
            press.code(),
        ))
        .relative()
        .flex_none()
        .h(px(m.button))
        .px(px(m.button_pad + card::BORDER))
        .flex()
        .items_center()
        .whitespace_nowrap()
        .text_size(px(m.body))
        .child(Line::new(label.clone()));
    let out = crate::controls::dialog_button(out, palette.controls, palette.radius, state);
    let out = crate::accessibility::button(out, label.clone(), None, !state.disabled)
        .when(state.focused && !state.disabled, |out| {
            out.aria_active_descendant()
        });
    let out = scene.track(out, &format!("button-{}", press.code()), label);
    (scene.wire)(press, out)
}

pub(super) fn rule(palette: &CardPalette) -> Div {
    div()
        .flex_none()
        .h(px(card::RULE))
        .bg(palette.muted_frame.opacity(card::RULE_ALPHA))
}

pub(super) fn mark(icon: &str, dir: bool, side: f32, ink: Hsla) -> Glyph {
    let (key, data) = Mark::for_row(if dir { "folder" } else { icon }, 0).svg();
    Glyph {
        paint: Paint::Svg(key, data),
        side,
        ink,
    }
}

// The shell every card shares: title and esc, the hairline inside the padding, the body, the right-aligned buttons.
// Title and buttons stay pinned; only the body scrolls when the window is too short for it.
pub fn shell(
    scene: &Scene,
    kind: Kind,
    window: (f32, f32),
    title: String,
    body: Vec<AnyElement>,
    buttons: Vec<Stateful<Div>>,
) -> Div {
    shell_described(scene, kind, window, title, "", body, buttons)
}

pub fn shell_described(
    scene: &Scene,
    kind: Kind,
    window: (f32, f32),
    title: String,
    description: &str,
    body: Vec<AnyElement>,
    buttons: Vec<Stateful<Div>>,
) -> Div {
    let palette = scene.palette;
    let m = Metrics::new(scene.typeface);
    let header = div()
        .debug_selector(|| "op1-title".into())
        .flex()
        .flex_row()
        .items_center()
        .gap(px(card::NAME_GAP))
        .line_height(relative(card::LINE))
        .child(
            scene.track(
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(m.title))
                    .font_weight(FontWeight::BOLD)
                    .text_color(palette.foreground)
                    .child(Line::new(title.clone())),
                "title",
                title.clone(),
            ),
        )
        .child(
            div()
                .flex_none()
                .text_size(px(m.caption))
                .text_color(palette.muted)
                .child(Line::new(scene.catalog.tr("jobs.esc"))),
        );
    let row = buttons.into_iter().enumerate().fold(
        div()
            .debug_selector(|| "op1-buttons".into())
            .flex()
            .flex_row()
            .items_center()
            .justify_end()
            .gap(px(m.button_gap))
            .mt(px(m.buttons_margin)),
        |row, (at, b)| row.child(b.debug_selector(move || format!("op1-button-{at}"))),
    );
    let row = scene.track(row.relative(), "buttons", String::new());
    let room = m.body_room(window.1);
    let body = div()
        .id("op1-body")
        .debug_selector(|| "op1-body".into())
        .flex()
        .flex_col()
        .gap(px(m.gap))
        .max_h(px(room))
        .overflow_y_scroll()
        .children(body);
    let body = scene.track(body.relative(), "body", String::new());
    let card = crate::accessibility::dialog(div().relative().id("op1-dialog"), title, description)
        .debug_selector(|| "op1-card".into())
        .min_w(px(m.width(kind, window.0)))
        .max_w(px(m.widest(kind, window.0)))
        .p(px(m.padding))
        .flex()
        .flex_col()
        .gap(px(m.gap))
        .bg(palette.surface)
        .border_1()
        .border_color(palette.muted_frame)
        .rounded(px(palette.radius))
        .font_family(scene.typeface.font.family.clone())
        .text_size(px(m.body))
        .line_height(relative(card::LINE))
        .text_color(palette.foreground)
        .child(yields(header))
        .child(yields(rule(palette).debug_selector(|| "op1-rule".into())))
        .child(yields(body))
        .child(row);
    scene.track(div().relative().child(card), "card", String::new())
}

// A part that fills the card's width but asks none of its own, so only the button row can widen the card.
fn yields<E: Styled>(part: E) -> E {
    part.w_0().min_w_full()
}

// The scrim dims the window once and takes hover, both buttons and the wheel; the card sits centred on it.
pub fn scrim(palette: &CardPalette, cards_below: usize, card: Div) -> Stateful<Div> {
    div()
        .id("op1-scrim")
        .debug_selector(|| "op1-scrim".into())
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .occlude()
        .bg(palette.background.opacity(card::scrim_alpha(cards_below)))
        .flex()
        .items_center()
        .justify_center()
        .child(card)
}

pub(super) fn state(
    primary: bool,
    focused: bool,
    destructive: bool,
    disabled: bool,
) -> ButtonState {
    ButtonState {
        primary,
        focused,
        destructive,
        disabled,
        ..ButtonState::default()
    }
}

// The Delete card's sentence keeps the shell's live body size, the buttons' size, and wraps (EY-350).
pub(super) fn sentence(text: String) -> Div {
    div()
        .line_height(relative(card::BODY_LINE / card::BODY_SIZE))
        .child(text)
}

pub(super) fn caption(scene: &Scene, text: String, ink: Hsla) -> Div {
    let m = Metrics::new(scene.typeface);
    div()
        .text_size(px(m.caption))
        .line_height(relative(card::EXPLAIN_LINE / card::EXPLAIN_SIZE))
        .text_color(ink)
        .child(text)
}

pub fn dialog(model: &Operations, scene: &Scene, window: (f32, f32)) -> Option<Div> {
    dialog_snapshot(
        model.dialog.as_ref(),
        true,
        model.emptying.running,
        scene,
        window,
    )
}

pub(super) fn dialog_snapshot(
    dialog: Option<&Dialog>,
    active: bool,
    emptying: bool,
    scene: &Scene,
    window: (f32, f32),
) -> Option<Div> {
    let (palette, catalog) = (scene.palette, scene.catalog);
    let dialog = dialog?;
    let card = match dialog {
        Dialog::Collide { .. } => super::collision::draw(dialog, active, scene, window),
        Dialog::Fat {
            title,
            renames,
            note,
            focus,
        } => {
            let m = Metrics::new(scene.typeface);
            let list = renames.iter().fold(div().flex().flex_col(), |list, r| {
                list.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(m.name_gap))
                        .child(mark(&r.icon, r.dir, m.name_mark, palette.foreground))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_row()
                                .whitespace_nowrap()
                                .child(
                                    div()
                                        .flex_shrink(1.)
                                        .min_w_0()
                                        .truncate()
                                        .text_color(palette.muted)
                                        .child(crate::locale_geometry::isolate_auto(
                                            &crate::row::shown_name(&r.old),
                                        )),
                                )
                                .child(div().flex_none().child(catalog.tr("jobs.fat.arrow")))
                                .child(div().flex_1().min_w_0().truncate().child(
                                    crate::locale_geometry::isolate_auto(&crate::row::shown_name(
                                        &r.new,
                                    )),
                                )),
                        ),
                )
            });
            let body = vec![
                list.into_any_element(),
                caption(scene, note.clone(), palette.foreground).into_any_element(),
            ];
            let buttons = collide::FAT_BUTTONS
                .iter()
                .map(|b| {
                    button(
                        scene,
                        Press::Fat(*b),
                        catalog.tr(b.label_key()),
                        state(*b == collide::FAT_START, active && b == focus, false, false),
                    )
                })
                .collect();
            shell_described(
                scene,
                Kind::Collide,
                window,
                title.clone(),
                note,
                body,
                buttons,
            )
        }
        Dialog::Delete { .. } => super::confirmation::draw(dialog, active, emptying, scene, window),
        Dialog::CopyTo {
            moving,
            path,
            focus,
            busy,
            error,
            ..
        } => super::copy_to::card(
            scene,
            window,
            *moving,
            path,
            active.then_some(*focus),
            *busy,
            error,
            None,
        ),
        Dialog::SendTo {
            path,
            focus,
            busy,
            card,
            ..
        } => {
            let mut card = card.clone();
            let refusal = flea::ui_logic_rclone_send::folder_check(path).err();
            card.can_submit = !busy && refusal.is_none();
            if refusal.is_some() || card.value != *path {
                card.error =
                    flea::ui_logic_rclone_send::present::card_error(scene.catalog, refusal, None);
            }
            super::copy_to::card(
                scene,
                window,
                false,
                path,
                active.then_some(*focus),
                *busy,
                "",
                Some(&card),
            )
        }
        Dialog::NewFile {
            name,
            focus,
            busy,
            error,
            ..
        } => super::new_file::card(scene, window, name, active.then_some(*focus), *busy, error),
        Dialog::CancelJob {
            headline, focus, ..
        } => {
            let mut body = Vec::new();
            if !headline.is_empty() {
                body.push(sentence(headline.clone()).into_any_element());
            }
            let buttons = super::model::CANCEL_JOB_BUTTONS
                .iter()
                .map(|b| {
                    button(
                        scene,
                        Press::CancelJob(*b),
                        catalog.tr(b.label_key()),
                        state(
                            *b == super::model::CancelJobButton::Stop,
                            active && b == focus,
                            false,
                            false,
                        ),
                    )
                })
                .collect();
            shell(
                scene,
                Kind::Delete,
                window,
                catalog.tr("jobs.cancel_confirm.title"),
                body,
                buttons,
            )
        }
    };
    Some(card)
}

pub fn choice_label(catalog: &I18n, choice: Choice) -> String {
    catalog.tr(choice.label_key())
}
