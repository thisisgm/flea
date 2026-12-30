use super::*;

#[gpui::test]
fn a_hidden_mark_can_retarget_without_samples_paints_or_frame_requests(cx: &mut TestAppContext) {
    let (handle, _keep) = open(cx, false);
    let mark = load(cx, handle);
    for _ in 0..10 {
        frame(cx, handle);
    }
    land(cx, handle);
    let before = (
        mark.counters.writes.get(),
        mark.counters.frames.get(),
        mark.counters.requests.get(),
    );
    for mode in [Mode::Working, Mode::Upload, Mode::Download] {
        mark.set(mode);
        handle
            .update(cx, |_, window, cx| {
                mark.prepare(true, None, window, cx);
                mark.paint(window);
            })
            .unwrap();
        assert_eq!(frame(cx, handle), 0);
        assert_eq!(
            before,
            (
                mark.counters.writes.get(),
                mark.counters.frames.get(),
                mark.counters.requests.get()
            )
        );
    }
    let resumed = load(cx, handle);
    assert!(Rc::ptr_eq(&mark, &resumed));
    assert_eq!(mark.mode(), Mode::Download);
    assert_eq!(mark.offset(), 0.);
    let prepared = (
        mark.counters.writes.get(),
        mark.counters.frames.get(),
        mark.counters.requests.get(),
    );
    let (quads, scale) = crate::feedback::paint_tests::capture_rest(cx, Rc::clone(&mark));
    assert_eq!(
        (
            mark.counters.writes.get(),
            mark.counters.frames.get(),
            mark.counters.requests.get()
        ),
        (prepared.0, prepared.1 + 1, prepared.2)
    );
    assert!(complete_rest_matches(quads.clone(), &mark, scale));
    let footprint = quads.iter().fold(mark.slot().scale(scale), |area, quad| {
        area.union(&quad.bounds)
    });
    let mut outcomes = Vec::new();
    for control in [
        "baseline",
        "missing",
        "wrong_bounds",
        "extra_inside",
        "extra_outside",
        "extra_crossing",
    ] {
        let mut all = quads.clone();
        match control {
            "missing" => {
                all.remove(0);
            }
            "wrong_bounds" => {
                all[0].bounds.origin.x.0 += 1.;
            }
            "extra_inside" => {
                all.push(all[0]);
            }
            "extra_outside" | "extra_crossing" => {
                // The widest quad, so a crossing extra still crosses when the first quad is one pixel of a dash edge.
                let mut extra = *all
                    .iter()
                    .max_by(|a, b| a.bounds.size.width.0.total_cmp(&b.bounds.size.width.0))
                    .unwrap();
                extra.bounds.origin.x.0 =
                    footprint.right().0 + if control == "extra_outside" { 10. } else { -1. };
                assert_ne!(extra.bounds.intersect(&footprint), extra.bounds);
                all.push(extra);
            }
            _ => {}
        }
        let accepted = complete_rest_matches(all, &mark, scale);
        eprintln!("REVIEW_FIXTURE control={control} accepted={accepted}");
        outcomes.push(accepted);
    }
    assert_eq!(outcomes, [true, false, false, false, false, false]);
}

fn complete_rest_matches(mut quads: Vec<gpui::Quad>, mark: &Crawl, scale: f32) -> bool {
    let slot = mark.slot();
    // A listing mark rests as v0.3.12's spiral (EY-354): exactly its dash quads in the mark's ink.
    if mark.is_spiral() {
        let mut matched = true;
        mark.spiral_rects(scale, |bounds, coverage| {
            let bounds = bounds.scale(scale);
            match quads.iter().position(|quad| {
                quad.bounds == bounds
                    && quad.background.as_solid() == Some(mark.ink().opacity(coverage))
            }) {
                Some(index) => {
                    quads.remove(index);
                }
                None => matched = false,
            }
        });
        return matched && quads.is_empty();
    }
    let side = crate::feedback::spinner::device_side(f32::from(slot.size.width) * scale);
    let expected = omi::Player::with_options(
        &omi::Kit::bundled(),
        omi::Options {
            mode: Some("download".into()),
            body_motion: side >= 44.,
            ..Default::default()
        },
    );
    let rects = expected.mode_rects("download", 0.).unwrap();
    let bounds: Vec<_> = rects
        .iter()
        .map(|rect| {
            crate::feedback::spinner::mapped(rect, expected.kit().view, slot, scale).scale(scale)
        })
        .collect();
    for (rect, bounds) in rects.iter().zip(bounds) {
        if bounds.is_empty() {
            continue;
        }
        let Some(index) = quads.iter().position(|quad| {
            quad.bounds == bounds
                && quad.background.as_solid() == Some(mark.ink().opacity(rect.opacity as f32))
        }) else {
            return false;
        };
        quads.remove(index);
    }
    quads.is_empty()
}
