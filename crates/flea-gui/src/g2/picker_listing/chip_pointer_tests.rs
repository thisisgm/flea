//! The filter chip card follows the pointer, steps with the wheel, and chooses only on a left press.
use super::chip_input::FilterChosen;
use super::chrome::ChipMenu;
use super::view_tests::english;
use crate::input::PLATFORM_SCROLL_GAIN;
use crate::list::Typeface;
use flea::ui_logic_picker_listing::request::Chip;
use gpui::{
    point, px, size, Entity, Modifiers, MouseButton, Pixels, Point, ScrollDelta, ScrollEvent,
    ScrollSource, TestAppContext, TouchPhase, VisualTestContext,
};
use std::{cell::RefCell, rc::Rc};

fn open(menu: &Entity<ChipMenu>, cx: &mut VisualTestContext) {
    let chips: Vec<Chip> = (0..4)
        .map(|index| Chip {
            label: format!("Filter {index}"),
            index,
        })
        .collect();
    menu.update_in(cx, |menu, window, cx| {
        menu.open(&chips, (40., 40.), window);
        cx.notify();
    });
    cx.run_until_parked();
}

fn row(menu: &Entity<ChipMenu>, cx: &mut VisualTestContext, index: usize) -> Point<Pixels> {
    menu.read_with(cx, |menu, _| {
        let menu = menu.menu.borrow();
        let card = menu.card.as_ref().expect("the chip card is open");
        point(px(card.frame.x + 20.), px(card.row_screen_top(index) + 8.))
    })
}

fn cursor(menu: &Entity<ChipMenu>, cx: &mut VisualTestContext) -> Option<usize> {
    menu.read_with(cx, |menu, _| {
        menu.menu
            .borrow()
            .card
            .as_ref()
            .and_then(|card| card.cursor)
    })
}

#[gpui::test]
fn the_chip_card_follows_the_pointer_steps_down_and_chooses_only_on_left(cx: &mut TestAppContext) {
    cx.update(|cx| cx.set_reduce_motion(true));
    let (menu, mut cx) =
        cx.add_window_view(|_, _| ChipMenu::new(english(), Typeface::omarchy_default()));
    cx.simulate_resize(size(px(800.), px(600.)));
    let chosen = Rc::new(RefCell::new(Vec::new()));
    let log = chosen.clone();
    let _subscription = cx.update(|_, cx| {
        cx.subscribe(&menu, move |_, event: &FilterChosen, _| {
            log.borrow_mut().push(event.0)
        })
    });
    open(&menu, &mut cx);
    let first = row(&menu, &mut cx, 0);
    cx.simulate_mouse_move(first, None, Modifiers::none());
    let at = row(&menu, &mut cx, 1);
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(
        cursor(&menu, &mut cx),
        Some(1),
        "the pointer takes the row under it"
    );
    cx.simulate_event(ScrollEvent {
        position: at,
        delta: ScrollDelta::Lines(point(0., -PLATFORM_SCROLL_GAIN)),
        modifiers: Modifiers::none(),
        touch_phase: TouchPhase::Moved,
        source: ScrollSource::Pointer,
    });
    cx.run_until_parked();
    assert_eq!(
        cursor(&menu, &mut cx),
        Some(2),
        "one notch down steps one row down"
    );
    let third = row(&menu, &mut cx, 2);
    cx.simulate_mouse_down(third, MouseButton::Right, Modifiers::none());
    cx.simulate_mouse_up(third, MouseButton::Right, Modifiers::none());
    cx.run_until_parked();
    assert!(
        !menu.read_with(&cx, |menu, _| menu.opened()),
        "a right press closes the card"
    );
    assert!(chosen.borrow().is_empty(), "a right press never chooses");
    open(&menu, &mut cx);
    let third = row(&menu, &mut cx, 2);
    cx.simulate_mouse_down(third, MouseButton::Middle, Modifiers::none());
    cx.simulate_mouse_up(third, MouseButton::Middle, Modifiers::none());
    cx.run_until_parked();
    assert!(
        !menu.read_with(&cx, |menu, _| menu.opened()),
        "a middle press closes the card"
    );
    assert!(chosen.borrow().is_empty(), "a middle press never chooses");
    open(&menu, &mut cx);
    let first = row(&menu, &mut cx, 0);
    cx.simulate_mouse_down(first, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(first, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(*chosen.borrow(), vec![0], "a left press chooses the chip");
}
