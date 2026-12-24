//! A slipped second press keeps the double click once the first press's folder is the active column (#534).
use super::super::super::neighbour_click::{land_rows, Requests};
use super::*;
use crate::window::columns::hover_at;

type Rows = &'static [(&'static str, bool)];

const CHILD: Rows = &[("inside", true), ("notes.txt", false)];
const PARENT: Rows = &[("c", true), ("notes.txt", false)];

/// One neighbour row that the first tap selects, and what stands under the pointer after its folder lands.
struct Case {
    slot: Slot,
    row: usize,
    /// What the new child track answers; None leaves it loading.
    peek: Option<Rows>,
    /// Whether the landed columns still draw a row where the first press was.
    row_there: bool,
}

const CASES: [Case; 6] = [
    // The clicked file's own track gives way to its preview.
    Case {
        slot: Slot::Child,
        row: 1,
        peek: Some(&[]),
        row_there: false,
    },
    Case {
        slot: Slot::Child,
        row: 0,
        peek: Some(&[]),
        row_there: false,
    },
    Case {
        slot: Slot::Child,
        row: 0,
        peek: None,
        row_there: false,
    },
    Case {
        slot: Slot::Child,
        row: 0,
        peek: Some(&[("x", true)]),
        row_there: true,
    },
    Case {
        slot: Slot::Child,
        row: 0,
        peek: Some(&[("x", true), ("y", false)]),
        row_there: true,
    },
    // The new parent track holds one row, so the second row's place is empty.
    Case {
        slot: Slot::Parent,
        row: 1,
        peek: Some(&[]),
        row_there: false,
    },
];

/// The request end stays alive, or the first tap's folder could not be asked for.
type Mounted = (TestAppContext, WindowHandle<Shell>, Point<Pixels>, Requests);

impl Case {
    fn base(&self) -> (&'static str, Rows) {
        match self.slot {
            Slot::Parent => ("/srv/a/b", PARENT),
            _ => ("/srv/a/b/c/d01", CHILD),
        }
    }

    fn target(&self) -> (String, bool) {
        let (base, rows) = self.base();
        let (name, dir) = rows[self.row];
        (format!("{base}/{name}"), dir)
    }

    fn mount(&self, mode: &str) -> Mounted {
        let mut cx = host::context();
        let (handle, requests) = host::open(&mut cx, "/srv/a/b/c");
        host::change(&mut cx, handle, |shell, window, cx| {
            host::peek(shell, "/srv/a/b/c/d01", CHILD, false, window, cx);
            host::peek(shell, "/srv/a/b", PARENT, false, window, cx);
            host::settle(shell, window, cx);
        });
        host::frame(&mut cx, handle);
        store(&mut cx, handle, mode, "double");
        let row = at(&mut cx, handle, self.slot, self.row, 50.);
        (cx, handle, row, Box::new(requests))
    }

    fn land(&self, vcx: &mut VisualTestContext, handle: WindowHandle<Shell>) {
        let (base, rows) = self.base();
        host::change(vcx, handle, |shell, window, cx| {
            land_rows(shell, base, rows, window, cx);
        });
        host::frame(vcx, handle);
        let Some(peek) = self.peek else {
            return;
        };
        let target = self.target();
        host::change(vcx, handle, |shell, window, cx| {
            if target.1 {
                host::peek(shell, &target.0, peek, false, window, cx);
            }
            host::settle(shell, window, cx);
        });
        host::frame(vcx, handle);
    }

    /// Whether the second tap opened the item the first one selected, exactly once and nothing else.
    fn opened(&self, vcx: &mut VisualTestContext, handle: WindowHandle<Shell>) -> bool {
        let (target, dir) = self.target();
        let (place, files) = (place(vcx, handle), opened());
        if place == self.base().0 && files.is_empty() {
            return false;
        }
        if dir {
            assert_eq!((place, files), (target, vec![]));
        } else {
            assert_eq!((place.as_str(), files), (self.base().0, vec![target]));
        }
        true
    }
}

fn row_under(vcx: &VisualTestContext, handle: WindowHandle<Shell>, at: Point<Pixels>) -> bool {
    handle
        .read_with(vcx, |shell, _| {
            hover_at(shell.panes[0].as_ref().unwrap(), at).is_some()
        })
        .unwrap()
}

#[test]
fn a_slipped_second_press_opens_the_promoted_item_with_no_row_under_it() {
    second_press_opens(false);
}

#[test]
fn a_slipped_second_press_opens_the_promoted_item_with_another_row_under_it() {
    second_press_opens(true);
}

fn second_press_opens(row_there: bool) {
    for mode in GUARDED {
        for (index, case) in CASES
            .iter()
            .enumerate()
            .filter(|(_, case)| case.row_there == row_there)
        {
            // The last route starts at the row's foot and slips over its edge.
            let foot = px(crate::pane::ROW_HEIGHT / 2. - 3.);
            for (route, down) in SLIPS
                .map(|route| (route, px(0.)))
                .into_iter()
                .chain([(&[(0., 8.)][..], foot)])
            {
                let said = format!("{mode}, case {index}, {route:?}");
                let (cx, handle, row, _requests) = case.mount(mode);
                let mut vcx = VisualTestContext::from_window(handle.into(), &cx);
                let from = row + point(px(0.), down);
                tap(&mut vcx, from, 1, &[]);
                case.land(&mut vcx, handle);
                assert_eq!(row_under(&vcx, handle, from), row_there, "{said}");
                assert!(!case.opened(&mut vcx, handle), "{said}: one tap selects");
                tap(&mut vcx, from, 2, route);
                assert!(case.opened(&mut vcx, handle), "{said}");
            }
        }
    }
}

#[test]
fn a_second_press_past_the_slop_opens_nothing_after_the_promotion() {
    for mode in GUARDED {
        for (index, case) in CASES.iter().enumerate() {
            for route in AWAY {
                let (cx, handle, row, _requests) = case.mount(mode);
                let mut vcx = VisualTestContext::from_window(handle.into(), &cx);
                tap(&mut vcx, row, 1, &[]);
                case.land(&mut vcx, handle);
                tap(&mut vcx, row, 2, route);
                assert!(
                    !case.opened(&mut vcx, handle),
                    "{mode}, case {index}, {route:?}"
                );
            }
        }
    }
}

#[test]
fn a_folder_that_lands_during_the_slipped_second_press_keeps_the_double_click() {
    for mode in GUARDED {
        for (index, case) in CASES.iter().enumerate() {
            let (cx, handle, row, _requests) = case.mount(mode);
            let mut vcx = VisualTestContext::from_window(handle.into(), &cx);
            tap(&mut vcx, row, 1, &[]);
            let last = hold(&mut vcx, row, 2, &[(5., 0.)]);
            case.land(&mut vcx, handle);
            release(&mut vcx, last);
            assert!(case.opened(&mut vcx, handle), "{mode}, case {index}");
        }
    }
}

/// Both taps are measured from where the first press went down, not from where it was released.
#[test]
fn the_second_press_is_measured_from_where_the_first_went_down() {
    for mode in GUARDED {
        for (second, opens) in [(-9., true), (15., false)] {
            for route in [&[][..], &[(-3., 0.)][..]] {
                let case = &CASES[0];
                let (cx, handle, row, _requests) = case.mount(mode);
                let mut vcx = VisualTestContext::from_window(handle.into(), &cx);
                tap(&mut vcx, row, 1, &[(9., 0.)]);
                tap(&mut vcx, row + point(px(second), px(0.)), 2, route);
                assert_eq!(
                    case.opened(&mut vcx, handle),
                    opens,
                    "{mode}, {second}, {route:?}"
                );
            }
        }
    }
}

#[test]
fn a_refused_press_released_outside_the_columns_owes_no_later_click() {
    for mode in GUARDED {
        let root = Root::new();
        let mut cx = host::context();
        let (handle, _lines) = open(&mut cx, &root);
        store(&mut cx, handle, mode, "double");
        let edge = at(&mut cx, handle, Slot::Parent, 0, 4.);
        let mut vcx = VisualTestContext::from_window(handle.into(), &cx);
        // Refused 1 px inside the pane, released 2 px outside it.
        tap(&mut vcx, edge, 1, &[(-3., 0.), (-6., 0.)]);
        // The next press starts out there with no motion between, then comes back over the row.
        let last = hold(&mut vcx, edge + point(px(-6.), px(0.)), 1, &[(6., 0.)]);
        release(&mut vcx, last);
        assert_eq!(
            place(&mut vcx, handle),
            root.0.join("Kinds").to_str().unwrap(),
            "{mode}"
        );
    }
}
