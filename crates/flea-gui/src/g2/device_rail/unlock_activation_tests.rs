use super::*;

#[gpui::test]
fn inactive_unlock_hides_all_focus_frames_and_restores_the_stop(cx: &mut TestAppContext) {
    let (view, mut cx, drawn) = card(cx, Some(Part::Field));
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    for part in [Part::Field, Part::Eye, Part::Cancel, Part::Unlock] {
        view.update(&mut cx, |view, cx| {
            view.host.card.as_mut().unwrap().focus = Some(part);
            cx.notify();
        });
        let frames = |cx: &mut VisualTestContext| {
            paint(cx)
                .into_iter()
                .filter(|quad| {
                    quad.border_widths == gpui::Edges::all(ScaledPixels(2. * drawn.scale))
                        && same(quad.border_color, drawn.ink.controls.focus)
                })
                .map(|quad| quad.bounds)
                .collect::<Vec<_>>()
        };
        let active = frames(&mut cx);
        let (cancel, unlock) = button_bounds(&view, &cx, drawn.scale);
        let eye = view.read_with(&cx, |v, _| v.probes.eye.get().unwrap().scale(drawn.scale));
        let colors = drawn.ink.controls;
        let plate = match part {
            Part::Field => None,
            Part::Eye => Some((eye, colors.secondary_focus[0])),
            Part::Cancel => Some((cancel, colors.secondary_focus[0])),
            Part::Unlock => Some((unlock, colors.focus)),
        };
        let focused_plate = |cx: &mut VisualTestContext| {
            if let Some((bounds, ground)) = plate {
                let quads = paint(cx);
                assert!(quad_has_fill(&quads, bounds, ground), "{part:?}");
                assert!(
                    crate::presentation::frame_gate::button_borders(bounds, &quads, drawn.scale)
                        .next()
                        .is_none(),
                    "{part:?}"
                );
            }
        };
        assert_eq!(active.len(), usize::from(part == Part::Field), "{part:?}");
        focused_plate(&mut cx);
        cx.deactivate_window();
        cx.run_until_parked();
        assert!(frames(&mut cx).is_empty(), "{part:?}");
        assert!(quad_has_fill(
            &paint(&mut cx),
            unlock,
            colors.primary_tint[0]
        ));
        assert_eq!(
            view.read_with(&cx, |v, _| v.host.card.as_ref().unwrap().focus),
            Some(part)
        );
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
        assert_eq!(frames(&mut cx), active, "{part:?}");
        focused_plate(&mut cx);
    }
}
