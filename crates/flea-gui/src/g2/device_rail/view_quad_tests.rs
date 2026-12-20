//! The unlock buttons' painted quads from the real UnlockView in a test window: rest, hover, press, press held off, focus.
use super::ink::CardInk;
use super::process::{Handle, Job, Runner};
use super::unlock::{Part, Phase};
use super::view::UnlockView;
use crate::list::Palette;
use flea::i18n::{I18n, Paths};
use gpui::{
    point, px, Bounds, Entity, Hsla, Modifiers, MouseButton, Point, Quad, ScaledPixels,
    TestAppContext, VisualTestContext,
};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

struct Idle;

/// Records each job's argv and answers nothing, so a click's child start is visible to the test.
#[derive(Default)]
struct Starts(RefCell<Vec<Vec<String>>>);

impl Runner for Starts {
    fn start(&self, job: Job) -> Handle {
        self.0.borrow_mut().push(job.argv);
        Handle::detached().0
    }
}

impl Runner for Idle {
    fn start(&self, _: Job) -> Handle {
        Handle::detached().0
    }
}

pub(super) struct Drawn {
    ink: CardInk,
    pub(super) scale: f32,
}

impl Drawn {
    fn at(&self, p: Point<ScaledPixels>) -> Point<gpui::Pixels> {
        point(px(p.x.0 / self.scale), px(p.y.0 / self.scale))
    }
}

fn same(a: Hsla, b: Hsla) -> bool {
    (a.h - b.h).abs() < 1e-3
        && (a.s - b.s).abs() < 1e-3
        && (a.l - b.l).abs() < 1e-3
        && (a.a - b.a).abs() < 1e-3
}

pub(super) fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-3
}

fn filled(quads: &[Quad], colour: Hsla) -> Vec<Bounds<ScaledPixels>> {
    quads
        .iter()
        .filter(|q| q.background.as_solid().is_some_and(|b| same(b, colour)))
        .map(|q| q.bounds)
        .collect()
}

pub(super) fn paint(cx: &mut VisualTestContext) -> Vec<Quad> {
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.painted_quads()
    })
}

/// An open card with one typed character, so Unlock is available, and an optional focused part.
pub(super) fn card(
    cx: &mut TestAppContext,
    focus: Option<Part>,
) -> (Entity<UnlockView>, &mut VisualTestContext, Drawn) {
    opened(cx, "x", focus)
}

/// An open card with `typed` in its field and an optional focused part.
fn opened<'a>(
    cx: &'a mut TestAppContext,
    typed: &str,
    focus: Option<Part>,
) -> (Entity<UnlockView>, &'a mut VisualTestContext, Drawn) {
    let catalog = Arc::new(I18n::load(Paths {
        omarchy: PathBuf::from("/nonexistent/omarchy"),
        language_file: PathBuf::from("/nonexistent/language"),
        catalogs: Vec::new(),
    }));
    let runner: Rc<dyn Runner> = Rc::new(Idle);
    let (view, cx) = cx.add_window_view(|_, cx| UnlockView::new(catalog, runner, cx));
    cx.update(|window, cx| {
        view.update(cx, |v, cx| {
            v.open_for("/dev/sdb1", "sdb1", 0, "crypto_LUKS", window, cx);
            let card = v.host.card.as_mut().unwrap();
            card.type_text(typed);
            if focus.is_some() {
                card.focus = focus;
            }
            cx.notify();
        })
    });
    let drawn = cx.update(|window, cx| {
        let theme = cx
            .try_global::<crate::palette::Theme>()
            .copied()
            .unwrap_or_default();
        Drawn {
            ink: CardInk::inherited(&Palette::inherited(&window.text_style(), theme)),
            scale: window.scale_factor(),
        }
    });
    (view, cx, drawn)
}

fn quad_has_fill(quads: &[Quad], bounds: Bounds<ScaledPixels>, fill: Hsla) -> bool {
    filled(quads, fill).contains(&bounds)
}

fn button_bounds(
    view: &Entity<UnlockView>,
    cx: &VisualTestContext,
    scale: f32,
) -> (Bounds<ScaledPixels>, Bounds<ScaledPixels>) {
    view.read_with(cx, |v, _| {
        (
            v.probes.cancel.painted.get().unwrap().scale(scale),
            v.probes.unlock.painted.get().unwrap().scale(scale),
        )
    })
}

#[gpui::test]
fn pointer_washes_replace_the_resting_fill_and_release_outside(cx: &mut TestAppContext) {
    let (view, cx, d) = card(cx, None);
    paint(cx);
    let (cancel, unlock) = button_bounds(&view, cx, d.scale);
    let [rest, hover, press, _] = d.ink.controls.secondary;
    for (bounds, [rest, hover, press]) in [
        (cancel, [rest, hover, press]),
        (unlock, d.ink.controls.primary),
    ] {
        assert!(quad_has_fill(&paint(cx), bounds, rest));
        cx.simulate_mouse_move(d.at(bounds.center()), None, Modifiers::default());
        assert!(quad_has_fill(&paint(cx), bounds, hover));
        cx.simulate_mouse_down(
            d.at(bounds.center()),
            MouseButton::Left,
            Modifiers::default(),
        );
        assert!(quad_has_fill(&paint(cx), bounds, press));
        let outside = point(px(0.), px(0.));
        cx.simulate_mouse_move(outside, MouseButton::Left, Modifiers::default());
        assert!(quad_has_fill(&paint(cx), bounds, rest));
        cx.simulate_mouse_move(
            d.at(bounds.center()),
            MouseButton::Left,
            Modifiers::default(),
        );
        assert!(quad_has_fill(&paint(cx), bounds, press));
        cx.simulate_mouse_up(outside, MouseButton::Left, Modifiers::default());
    }
}

#[gpui::test]
fn focused_buttons_keep_their_focus_indicator_on_hover(cx: &mut TestAppContext) {
    for focus in [Part::Cancel, Part::Unlock] {
        let (view, cx, d) = card(cx, Some(focus));
        paint(cx);
        let (cancel, unlock) = button_bounds(&view, cx, d.scale);
        let colors = d.ink.controls;
        let (bounds, fill) = if focus == Part::Cancel {
            (cancel, colors.secondary[1])
        } else {
            (unlock, colors.primary[1])
        };
        cx.simulate_mouse_move(d.at(bounds.center()), None, Modifiers::default());
        let quads = paint(cx);
        assert!(quad_has_fill(&quads, bounds, fill));
        let primary = focus == Part::Unlock;
        let paint = crate::controls::button_paint(
            colors,
            flea::ui_logic_file_ops::card::ButtonState {
                primary,
                focused: true,
                hovered: true,
                ..Default::default()
            },
        );
        if primary {
            assert!(quads.iter().any(|q| {
                q.bounds == bounds
                    && q.border_widths.top.0 > 0.
                    && q.border_widths.left == q.border_widths.right
                    && Some(q.border_color) == paint.edge
            }));
        } else {
            assert_eq!(paint.edge, Some(colors.focus));
            assert!(quads.iter().any(|q| {
                q.bounds.left() == bounds.left()
                    && q.bounds.top() == bounds.top()
                    && q.bounds.size.width.0 <= 2.5 * d.scale
                    && q.bounds.size.height == bounds.size.height
                    && q.background.as_solid() == paint.edge
            }));
        }
    }
}

#[gpui::test]
fn unavailable_unlock_keeps_its_neutral_fill_under_the_pointer(cx: &mut TestAppContext) {
    let (view, cx, d) = opened(cx, "", None);
    paint(cx);
    let (_, bounds) = button_bounds(&view, cx, d.scale);
    let ink = d.ink.controls.fg.opacity(0.04 * 0.55);
    assert!(quad_has_fill(&paint(cx), bounds, ink));
    cx.simulate_mouse_move(d.at(bounds.center()), None, Modifiers::default());
    cx.simulate_mouse_down(
        d.at(bounds.center()),
        MouseButton::Left,
        Modifiers::default(),
    );
    assert!(quad_has_fill(&paint(cx), bounds, ink));
}

/// An open card on a recording runner, with `typed` in its field.
fn clickable<'a>(
    cx: &'a mut TestAppContext,
    typed: &str,
) -> (
    Rc<Starts>,
    Entity<UnlockView>,
    &'a mut VisualTestContext,
    Drawn,
) {
    let catalog = Arc::new(I18n::load(Paths {
        omarchy: PathBuf::from("/nonexistent/omarchy"),
        language_file: PathBuf::from("/nonexistent/language"),
        catalogs: Vec::new(),
    }));
    let starts = Rc::new(Starts::default());
    let runner: Rc<dyn Runner> = starts.clone();
    let (view, cx) = cx.add_window_view(|_, cx| UnlockView::new(catalog, runner, cx));
    cx.update(|window, cx| {
        view.update(cx, |v, cx| {
            v.open_for("/dev/sdb1", "sdb1", 0, "crypto_LUKS", window, cx);
            v.host.card.as_mut().unwrap().type_text(typed);
            cx.notify();
        })
    });
    let drawn = cx.update(|window, cx| {
        let theme = cx
            .try_global::<crate::palette::Theme>()
            .copied()
            .unwrap_or_default();
        Drawn {
            ink: CardInk::inherited(&Palette::inherited(&window.text_style(), theme)),
            scale: window.scale_factor(),
        }
    });
    (starts, view, cx, drawn)
}

#[gpui::test]
fn a_click_on_unlock_starts_the_unlock_child(cx: &mut TestAppContext) {
    let (starts, view, cx, d) = clickable(cx, "x");
    paint(cx);
    let (_, unlock) = button_bounds(&view, cx, d.scale);
    cx.simulate_click(d.at(unlock.center()), Modifiers::default());
    cx.run_until_parked();
    assert_eq!(
        starts.0.borrow().first().map(|a| a[..2].join(" ")),
        Some("udisksctl unlock".to_string()),
        "the click starts the unlock child"
    );
    cx.update(|_, cx| {
        assert_eq!(
            view.read(cx).host.card.as_ref().unwrap().phase,
            Phase::Unlocking
        )
    });
}

#[gpui::test]
fn a_click_on_cancel_closes_the_card(cx: &mut TestAppContext) {
    let (_starts, view, cx, d) = clickable(cx, "x");
    paint(cx);
    let (cancel, _) = button_bounds(&view, cx, d.scale);
    cx.simulate_click(d.at(cancel.center()), Modifiers::default());
    cx.run_until_parked();
    cx.update(|_, cx| assert!(!view.read(cx).host.opened(), "the click closes the card"));
}

#[gpui::test]
fn a_click_on_an_unavailable_unlock_starts_nothing_and_shows_no_refusal(cx: &mut TestAppContext) {
    let (starts, view, cx, d) = clickable(cx, "");
    paint(cx);
    let (_, unlock) = button_bounds(&view, cx, d.scale);
    cx.simulate_click(d.at(unlock.center()), Modifiers::default());
    cx.run_until_parked();
    assert!(
        starts.0.borrow().is_empty(),
        "an empty field starts no child"
    );
    cx.update(|_, cx| {
        let card = view.read(cx).host.card.as_ref().unwrap();
        assert!(
            card.note.is_none() && !card.field.error,
            "an unavailable Unlock shows no wrong-passphrase note"
        );
        assert_eq!(
            card.phase,
            Phase::Typing,
            "and leaves the card where it was"
        );
    });
}

#[gpui::test]
fn rejected_passphrase_tints_the_unlock_field(cx: &mut TestAppContext) {
    use super::{process::Outcome, unlock::Proc};
    use crate::compositor_surface_tests::assert_field_fill;

    let (view, cx, drawn) = card(cx, Some(Part::Field));
    let colors = drawn.ink.controls;
    let selector = "unlock-password-field";
    assert_field_fill(cx, selector, colors.field_focus);

    view.update(cx, |view, cx| {
        let card = view.host.card.as_mut().expect("unlock card open");
        card.submit(0);
        card.exited(
            Proc::Unlock,
            &Outcome {
                code: 1,
                stdout: String::new(),
                stderr: "GDBus.Error:org.freedesktop.UDisks2.Error.Failed: x".into(),
            },
            5,
        );
        assert!(card.field.error);
        assert_eq!(card.focus, Some(Part::Field));
        cx.notify();
    });
    assert_ne!(colors.field_focus, colors.field_error_focus);
    assert_field_fill(cx, selector, colors.field_error_focus);

    view.update(cx, |view, cx| {
        view.host.card.as_mut().expect("unlock card open").focus = Some(Part::Cancel);
        cx.notify();
    });
    assert_ne!(colors.field, colors.field_error);
    assert_field_fill(cx, selector, colors.field_error);
}
