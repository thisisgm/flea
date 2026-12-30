//! The results' foot: a clipped row under a fade, or a clean end where only a sliver of one would show.
use super::*;

#[test]
fn a_clipped_result_fades_and_less_than_half_of_one_is_not_drawn() {
    let mut f = Fixture::new();
    let (mut faded, mut ended) = (0, 0);
    for (width, height) in [(1280., 800.), (720., 540.)] {
        let cx = &mut f.open.cx;
        cx.simulate_resize(gpui::size(gpui::px(width), gpui::px(height)));
        cx.run_until_parked_with_frame();
        for offset in [0., 4.5, 9.5, 14., 18.5, 23.] {
            f.open.view.update(cx, |view, cx| {
                view.sheet.scroll = offset;
                cx.notify();
            });
            draw(cx);
            let fade = cx.debug_bounds("sheet-fade-0");
            let shown = cx.debug_bounds("sheet-shown").unwrap();
            let body = f
                .open
                .view
                .read_with(cx, |view, _| view.probe.bounds("body").unwrap());
            let (complete, foot) = f.open.view.read_with(cx, |view, _| {
                let mut top = body.top() - gpui::px(view.sheet.scroll);
                let mut last = (None, top);
                for (index, row) in view.sheet.ranked.iter().enumerate() {
                    if view.sheet.result_head(index).is_some() {
                        top += gpui::px(super::super::sheet_view::result_heading(index));
                    }
                    top += gpui::px(super::super::sheet_view::EDIT_ROW);
                    if top > body.bottom() {
                        break;
                    }
                    last = (Some(row.action.clone()), top);
                }
                (last.0.unwrap(), last.1)
            });
            let id = Box::leak(format!("sheet-set-{complete}").into_boxed_str());
            let button = cx.debug_bounds(id).unwrap();
            // A heading before the clipped row can fill the gap, so the list may end below the last whole row.
            assert!(button.bottom() <= foot && foot <= shown.bottom());
            if let Some(fade) = fade {
                faded += 1;
                assert_eq!(
                    (fade.bottom(), shown.bottom()),
                    (body.bottom(), body.bottom())
                );
                assert!(
                    button.bottom() <= fade.top(),
                    "{complete} {button:?} {fade:?}"
                );
                assert!(fade.size.height >= gpui::px(super::super::sheet_view::EDIT_ROW / 2.));
            } else {
                ended += 1;
                let gap = body.bottom() - shown.bottom();
                assert!(
                    gap > gpui::px(0.) && gap < gpui::px(18.),
                    "{gap:?} below {complete}"
                );
            }
        }
    }
    assert!(faded > 0 && ended > 0, "{faded} faded, {ended} ended whole");
}
