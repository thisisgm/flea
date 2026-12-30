//! Painted physical bounds tests for status badges in all 4 corners across LTR and RTL.
use super::*;
use crate::g2::plugins::emblems::EmblemSettings;
use gpui::{canvas, AppContext, IntoElement, Render, Styled, TestAppContext};

struct CornerHarness {
    style: Style,
    icon_slot: Bounds<Pixels>,
}

impl Render for CornerHarness {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        let style = self.style;
        let icon_slot = self.icon_slot;
        canvas(
            |_, _, _| (),
            move |_, (), window, cx| {
                let theme = cx.try_global::<Theme>().copied().unwrap_or_default();
                paint(
                    [Some(Emblem::Synced), Some(Emblem::Shared)],
                    icon_slot,
                    theme.background,
                    false,
                    style,
                    window,
                    cx,
                );
            },
        )
        .size_full()
    }
}

#[test]
fn physical_badge_corners_and_stacking_match_configured_side_in_ltr_and_rtl() {
    let mut cx = TestAppContext::single();
    let win_w = 220.0_f32;
    let win_h = 120.0_f32;
    for (style, icon_slot) in [
        (
            Style::COMPACT,
            Bounds::new(point(px(20.0), px(20.0)), size(px(16.0), px(16.0))),
        ),
        (
            Style::TILE,
            Bounds::new(point(px(60.0), px(20.0)), size(px(64.0), px(64.0))),
        ),
    ] {
        for corner in [
            EmblemCorner::BottomRight,
            EmblemCorner::BottomLeft,
            EmblemCorner::TopRight,
            EmblemCorner::TopLeft,
        ] {
            for mirrored in [false, true] {
                cx.update(|cx| {
                    cx.set_global(EmblemSettings {
                        corner,
                        max_count: 2,
                    });
                });
                let handle = cx.open_window(size(px(win_w), px(win_h)), |window, _| {
                    window.set_scale_factor(1.0);
                    window.set_layout_mirrored(mirrored);
                    CornerHarness { style, icon_slot }
                });
                cx.update_window(handle.into(), |_, window, cx| {
                    window.refresh();
                    window.draw(cx);
                    let quads = window.painted_quads();
                    // 2 badges x (1 halo + 1 circle) = 4 quads; circles match badge diameter.
                    let circles: Vec<_> = quads
                        .iter()
                        .filter(|q| (q.bounds.size.width.0 - style.diameter).abs() < 0.5)
                        .collect();
                    assert_eq!(
                        circles.len(),
                        2,
                        "expected 2 badge circles for {corner:?} mirrored={mirrored}"
                    );
                    // Secondary paints first (index 0), primary paints second (index 1).
                    let secondary = circles[0].bounds;
                    let primary = circles[1].bounds;

                    let phys_icon_left = if mirrored {
                        win_w - f32::from(icon_slot.right())
                    } else {
                        f32::from(icon_slot.left())
                    };
                    let phys_icon_right = phys_icon_left + f32::from(icon_slot.size.width);
                    let phys_icon_cx = (phys_icon_left + phys_icon_right) / 2.0;
                    let phys_icon_cy =
                        f32::from(icon_slot.top()) + f32::from(icon_slot.size.height) / 2.0;

                    let primary_cx = primary.origin.x.0 + primary.size.width.0 / 2.0;
                    let primary_cy = primary.origin.y.0 + primary.size.height.0 / 2.0;
                    let secondary_cx = secondary.origin.x.0 + secondary.size.width.0 / 2.0;

                    match corner {
                        EmblemCorner::BottomRight => {
                            assert!(primary_cx > phys_icon_cx, "BR primary right of icon center");
                            assert!(primary_cy > phys_icon_cy, "BR primary below icon center");
                            assert!(
                                secondary_cx < primary_cx,
                                "BR secondary stacks inward (left) of primary"
                            );
                        }
                        EmblemCorner::BottomLeft => {
                            assert!(primary_cx < phys_icon_cx, "BL primary left of icon center");
                            assert!(primary_cy > phys_icon_cy, "BL primary below icon center");
                            assert!(
                                secondary_cx > primary_cx,
                                "BL secondary stacks inward (right) of primary"
                            );
                        }
                        EmblemCorner::TopRight => {
                            assert!(primary_cx > phys_icon_cx, "TR primary right of icon center");
                            assert!(primary_cy < phys_icon_cy, "TR primary above icon center");
                            assert!(
                                secondary_cx < primary_cx,
                                "TR secondary stacks inward (left) of primary"
                            );
                        }
                        EmblemCorner::TopLeft => {
                            assert!(primary_cx < phys_icon_cx, "TL primary left of icon center");
                            assert!(primary_cy < phys_icon_cy, "TL primary above icon center");
                            assert!(
                                secondary_cx > primary_cx,
                                "TL secondary stacks inward (right) of primary"
                            );
                        }
                    }
                    window.remove_window();
                })
                .unwrap();
            }
        }
    }
}
