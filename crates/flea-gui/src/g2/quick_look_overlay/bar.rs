//! Quick Look and Compare bars with the kind mark, name, tail and chrome controls.
use super::{
    doc::Chrome,
    glyph::Glyph,
    look::{self, Look},
    Hit, QuickLook,
};
use gpui::{
    canvas, div, prelude::*, px, AnyElement, ClickEvent, Context, Hsla, MouseButton,
    MouseDownEvent, SharedString,
};

mod accessibility;
pub(super) use accessibility::accessible_control;

/// What the bar names after the mark.
pub struct Name<'a> {
    pub text: &'a str,
    pub hidden: bool,
    /// The muted count ("4 lines") or a link's target in metadata ink.
    pub tail: Option<(&'a str, Hsla)>,
}

pub fn mark(glyph: Glyph, size: f32, ink: Hsla) -> impl IntoElement {
    canvas(
        |_, _, _| {},
        move |bounds, _, window, cx| glyph.paint(bounds, ink, window, cx),
    )
    .size(px(size))
    .flex_none()
}

/// The bar's leading mark, tagged with the glyph it draws so a test reads the painted mark, not the model.
pub(super) fn bar_mark(glyph: Glyph, look: &Look, state: &QuickLook) -> impl IntoElement + use<> {
    let key = glyph.svg().0;
    let captured = state.observations.clone();
    let ink = look.foreground;
    div()
        .flex_none()
        .debug_selector(move || format!("pv1-bar-mark:{key}"))
        .child(
            canvas(
                |_, _, _| (),
                move |bounds, _, window, cx| {
                    glyph.paint(bounds, ink, window, cx);
                    captured.borrow_mut().bar_mark = Some((glyph.svg().0, ink, bounds));
                },
            )
            .size(state.scale.px(look::CHROME_MARK))
            .flex_none(),
        )
}

fn title_ink(hidden: bool, look: &Look) -> Hsla {
    if hidden {
        look.hidden_name
            .unwrap_or_else(|| crate::palette::hidden_name_ink(look.muted, look.surface))
    } else {
        look.foreground
    }
}

fn title_bounds(observations: &super::observations::Shared, _ink: Hsla) -> AnyElement {
    super::observations::bounds(observations, move |observed, bounds| {
        observed.title = Some(bounds);
        #[cfg(test)]
        {
            observed.title_ink = Some(_ink);
        }
    })
}

fn name_label(name: &Name, look: &Look, observations: &super::observations::Shared) -> gpui::Div {
    let ink = title_ink(name.hidden, look);
    let text = crate::row::shown_name(name.text).into_owned();
    let label = div()
        .relative()
        .child(title_bounds(observations, ink))
        .min_w_0()
        .overflow_hidden()
        .whitespace_nowrap()
        .text_ellipsis_middle()
        .text_color(ink);
    crate::row::filename::caption(label, text)
}

pub(super) fn name_parts(
    name: &Name,
    look: &Look,
    observations: &super::observations::Shared,
) -> Vec<AnyElement> {
    let mut parts = vec![name_label(name, look, observations).into_any_element()];
    if let Some((tail, ink)) = name.tail {
        parts.push(
            div()
                .flex_none()
                .whitespace_nowrap()
                .text_color(ink)
                .child(SharedString::from(
                    crate::row::filename::display_path(&crate::row::shown_name(tail)).into_owned(),
                ))
                .into_any_element(),
        );
    }
    parts
}

/// The bar includes its bottom hairline and fills the ground above a bare pane.
pub fn bar(
    glyph: Glyph,
    name: Name,
    copy: Option<&str>,
    filled: bool,
    look: &Look,
    state: &QuickLook,
    cx: &mut Context<QuickLook>,
) -> AnyElement {
    let mut row = div()
        .id(("pv1-bar", state.chrome_generation as usize))
        .debug_selector(|| "pv1-bar".into())
        .h(px(state.scale.bar))
        .flex_none()
        .flex()
        .items_center()
        .gap(state.scale.px(look::GAP))
        .px(state.scale.px(look::PAD))
        .border_b_1()
        .border_color(look.hair())
        .text_size(px(state.scale.caption))
        .whitespace_nowrap()
        .child(bar_mark(glyph, look, state))
        .children(name_parts(&name, look, &state.observations))
        .child(div().flex_1());
    if filled {
        row = row.bg(look.surface);
    }
    let controls = state
        .subject
        .as_ref()
        .map(|s| s.body.controls().to_vec())
        .unwrap_or_default();
    let mut group = div()
        .flex()
        .flex_none()
        .items_center()
        .gap(state.scale.px(look::GAP));
    if let Some(copy) = copy {
        group = group.child(word(copy, look, state, cx));
    }
    for (index, control) in controls.iter().enumerate() {
        let hit = control.enabled.then_some(Hit::Control(index));
        group = group.child(slot(control.glyph, hit, look, state, cx));
    }
    group = group.child(slot(Glyph::Close, Some(Hit::Close), look, state, cx));
    row.child(group).into_any_element()
}

/// Compare's refusal bar keeps its narrower side padding.
pub fn refusal_bar(
    glyph: Glyph,
    title: &str,
    look: &Look,
    state: &QuickLook,
    cx: &mut Context<QuickLook>,
) -> AnyElement {
    let ink = title_ink(state.subject().is_some_and(|subject| subject.hidden), look);
    div()
        .id(("pv1-bar", state.chrome_generation as usize))
        .debug_selector(|| "pv1-bar".into())
        .h(px(state.scale.bar))
        .flex_none()
        .flex()
        .items_center()
        .px(state.scale.px(look::REFUSAL_PAD))
        .border_b_1()
        .border_color(look.hair())
        .text_size(px(state.scale.caption))
        .child(bar_mark(glyph, look, state))
        .child(
            div()
                .relative()
                .child(title_bounds(&state.observations, ink))
                .ml(state.scale.px(look::GAP))
                .text_color(ink)
                .child(SharedString::from(title.to_owned())),
        )
        .child(div().flex_1())
        .child(slot(Glyph::Close, Some(Hit::Close), look, state, cx))
        .into_any_element()
}

pub(super) fn press(
    hit: Hit,
) -> impl Fn(&mut QuickLook, &MouseDownEvent, &mut gpui::Window, &mut Context<QuickLook>) {
    move |look, _, _, cx| {
        look.chrome_armed = look.is_revealed();
        if !look.is_revealed() {
            return;
        }
        look.pressed = Some(hit);
        cx.notify();
    }
}

pub(super) fn click(
    hit: Hit,
) -> impl Fn(&mut QuickLook, &ClickEvent, &mut gpui::Window, &mut Context<QuickLook>) {
    move |look, _, _, cx| {
        if !std::mem::take(&mut look.chrome_armed) || !look.is_revealed() {
            return;
        }
        look.pressed = None;
        look.activate(hit, cx);
    }
}

/// ChromeButton: a foreground mark, a 20 px foreground ring when focused, 0.96 of its size pressed, muted frame at 0.55 disabled.
fn slot(
    glyph: Glyph,
    hit: Option<Hit>,
    look: &Look,
    state: &QuickLook,
    cx: &mut Context<QuickLook>,
) -> AnyElement {
    let ring = hit.is_some() && state.focused == hit;
    ring_slot((glyph, None), hit, ring, look, state, cx)
}

/// A chrome slot whose focus ring the caller decides, for a strip whose view keeps its own focus.
pub(super) fn ring_slot(
    (glyph, document): (Glyph, Option<(&str, &Chrome)>),
    hit: Option<Hit>,
    ring: bool,
    look: &Look,
    state: &QuickLook,
    cx: &mut Context<QuickLook>,
) -> AnyElement {
    // GPUI advertises Click for pointer listeners too.
    let hit = hit.filter(|&hit| {
        !matches!(hit, Hit::Control(_) | Hit::OpenWith)
            || !state.is_revealed()
            || state.accessible_chrome_clickable(hit, "", None)
    });
    let id = match hit {
        Some(Hit::Close) => "pv1-close".to_owned(),
        Some(Hit::Control(i)) => format!("pv1-control-{i}"),
        Some(Hit::Strip(i)) => format!("pv1-strip-{i}"),
        _ => format!("pv1-disabled-{}", glyph.svg().0),
    };
    let selector = id.clone();
    let pressed = hit.is_some() && state.pressed == hit;
    let size = if pressed {
        state.scale.of(look::CHROME_MARK) * look::PRESS_SCALE
    } else {
        state.scale.of(look::CHROME_MARK)
    };
    let mut slot = div()
        .id(SharedString::from(id))
        .debug_selector(move || selector.clone())
        .relative()
        .w(state.scale.px(look::SLOT_W))
        .h(px(state.scale.bar - 1.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center();
    let (label, chrome) = match document {
        Some((label, chrome)) => (Some(label.to_owned()), Some(chrome)),
        None => (glyph.access_key().map(|key| state.i18n.tr(key)), None),
    };
    if let Some(label) = label {
        slot = accessible_control(slot, hit, label, ring, chrome, state, cx);
    }
    match hit {
        Some(hit) => {
            if ring {
                slot = slot.child(
                    div()
                        .debug_selector(|| "pv1-ring".into())
                        .absolute()
                        .left(px((state.scale.of(look::SLOT_W)
                            - state.scale.of(look::RING))
                            / 2.))
                        .top(px(((state.scale.bar - 1. - state.scale.of(look::RING))
                            / 2.)
                            .ceil()))
                        .size(state.scale.px(look::RING))
                        .border_1()
                        .border_color(look.foreground)
                        .rounded(look.control_corner / 2.),
                );
            }
            slot = slot
                .child(mark(glyph, size, look.foreground))
                .on_mouse_down(MouseButton::Left, cx.listener(press(hit)))
                .on_click(cx.listener(click(hit)));
        }
        None => {
            slot = slot.child(div().opacity(look::DISABLED).child(mark(
                glyph,
                size,
                look.muted_frame,
            )));
        }
    }
    if hit == Some(Hit::Close) {
        super::observations::close_slot(slot, &state.observations).into_any_element()
    } else {
        slot.into_any_element()
    }
}

/// Copy Patch: a bare caption word in the foreground, as the bar's marks are bare (CHANGES compare).
fn word(text: &str, look: &Look, state: &QuickLook, cx: &mut Context<QuickLook>) -> AnyElement {
    let focused = state.focused == Some(Hit::CopyPatch);
    let observed = state.observations.clone();
    let mut word = div()
        .id("pv1-copy-patch")
        .debug_selector(|| "pv1-copy-patch".into())
        .relative()
        .flex_none()
        .whitespace_nowrap()
        .text_size(px(state.scale.caption))
        .text_color(look.foreground)
        .on_hover(move |hovered, _, _| observed.borrow_mut().copy_hovered = *hovered)
        .child(SharedString::from(text.to_owned()))
        .child(super::observations::bounds(
            &state.observations,
            |observed, bounds| observed.copy = Some(bounds),
        ))
        .on_mouse_down(MouseButton::Left, cx.listener(press(Hit::CopyPatch)))
        .on_click(cx.listener(click(Hit::CopyPatch)));
    if focused {
        word = word.child(
            div()
                .absolute()
                .inset_0()
                .border_1()
                .border_color(look.foreground)
                .rounded(look.control_corner / 2.),
        );
    }
    accessible_control(
        word,
        Some(Hit::CopyPatch),
        text.to_owned(),
        focused,
        None,
        state,
        cx,
    )
    .into_any_element()
}

#[test]
fn quick_look_bar_shades_only_a_hidden_name() {
    let look = Look::of_text(
        &gpui::TextStyle::default(),
        crate::palette::Theme::default(),
    );
    let quiet = crate::palette::hidden_name_ink(look.muted, look.surface);
    assert_ne!(quiet, look.foreground);
    for (hidden, expected) in [(false, look.foreground), (true, quiet)] {
        let name = Name {
            text: "document.txt",
            hidden,
            tail: None,
        };
        let mut label = name_label(&name, &look, &Default::default());
        assert_eq!(label.text_style().color, Some(expected));
    }
}
