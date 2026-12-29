//! Crumb Element rendering; shaping and palette ownership stay in paint.
use super::accessibility::Frame as Accessible;
use super::*;

type Layout = (Hitbox, Ink, bool, Accessible, Option<Rc<GlyphRun>>);

impl CrumbElement {
    pub(super) fn line_bounds(
        &self,
        bounds: Bounds<Pixels>,
        pad: f32,
        strip_width: f32,
        trail: f32,
    ) -> Bounds<Pixels> {
        let height = if self.place != Place::Chrome {
            bounds.size.height - PANE_HAIRLINE
        } else {
            bounds.size.height
        };
        Bounds::new(
            point(bounds.origin.x + px(pad), bounds.origin.y),
            size(px(strip_width + trail), height),
        )
    }
}

impl Element for CrumbElement {
    type RequestLayoutState = ();
    type PrepaintState = Layout;

    fn id(&self) -> Option<ElementId> {
        self.a11y_visible
            .then(|| ("breadcrumbs", self.place.slot()).into())
    }

    fn a11y_role(&self) -> Option<gpui::Role> {
        self.a11y_visible.then_some(gpui::Role::Navigation)
    }

    fn a11y_synthetic_children(
        &mut self,
        (_, _, _, accessible, _): &mut Self::PrepaintState,
        builder: &mut gpui::A11ySubtreeBuilder,
    ) {
        accessible.children(builder);
    }
    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        (crate::accessibility::fill_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Layout {
        let theme = crate::window::glass::producers::chrome_theme(window, cx);
        let slot = self.place.slot();
        let paint = self.view.read(cx).paint.clone();
        let mut paint = paint.borrow_mut();
        let pad = self.pad(&paint.scale());
        let mut ink = Ink::of(Palette::inherited(&window.text_style(), theme));
        const COMPACT_FIELD_SCALE: f32 = 12.;
        if paint.scale().field < COMPACT_FIELD_SCALE {
            ink.muted = crate::palette::small_label(ink.background, ink.muted);
        }
        // Dual draws each path on its own pane, so the chrome keeps its slot and builds no crumbs.
        if self.place == Place::Chrome && self.view.read(cx).inputs.dual {
            paint.area = Some(bounds);
            paint.chrome_end = None;
            paint.runs[slot].clear();
            return (
                window.insert_hitbox(bounds, HitboxBehavior::Normal),
                ink,
                false,
                Accessible::empty(bounds, bounds, window),
                None,
            );
        }
        let inputs = &self.view.read(cx).inputs;
        // Reserve Copy even at rest so hovering never moves the line or its hit targets.
        let copy = self.place == Place::Chrome && inputs.copy_mark;
        // A page's title takes the toolbar's fit too, without the copy mark.
        let toolbar = copy || (self.place == Place::Chrome && !inputs.cover.is_empty());
        let copy_room = if copy {
            let sizes = super::super::chrome::Sizes::toolbar(
                &paint.typeface,
                window.viewport_size().width,
                inputs.sidebar_mark,
                inputs.window_extra,
            );
            sizes.gap + sizes.slot
        } else {
            0.
        };
        let room = (f32::from(bounds.size.width) - 2. * pad - copy_room).max(0.);
        let git = (!inputs.git_label.is_empty())
            .then(|| paint.shape(&inputs.git_label, Size::Caption, false, window))
            .filter(|run| {
                // A secondary Git label must not displace the folder name.
                if !copy {
                    return true;
                }
                let leaf = inputs.paths[0]
                    .trim_end_matches('/')
                    .rsplit('/')
                    .next()
                    .unwrap_or_default();
                let width = paint.shape(leaf, Size::Caption, false, window).line().width;
                GIT_GAP + f32::from(run.line().width + width) <= room
            });
        let git_width = git
            .as_ref()
            .map_or(0., |run| GIT_GAP + f32::from(run.line().width));
        let available = (room - git_width).max(0.);
        let advance = paint.advance(Size::Caption, window);
        let focused = self.view.update(cx, |view, _| {
            let focused = if toolbar {
                view.strips[slot].fit_toolbar(&view.inputs, available, &mut paint, window);
                view.inputs.side == 0
            } else {
                view.fit(slot, (available / f32::from(advance)).floor() as usize)
            };
            paint.strips[slot] = Some(bounds);
            paint.lay_strip(slot, &mut view.strips[slot], |typeface, text| {
                line(typeface, text, Size::Caption, false, window)
            });
            if self.place == Place::Chrome {
                paint.area = Some(bounds);
                paint.chrome_end = copy.then(|| view.strips[slot].width() + git_width);
            }
            focused
        });
        (
            window.insert_hitbox(bounds, HitboxBehavior::Normal),
            ink,
            focused,
            self.accessible_frame(bounds, pad, git_width, window, cx),
            git,
        )
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        (hitbox, ink, focused, accessible, git): &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        accessible.actions(self.view.downgrade(), window);
        let view = self.view.read(cx);
        if self.place == Place::Chrome && view.inputs.dual {
            return;
        }
        let slot = self.place.slot();
        let strip = &view.strips[slot];
        let paint = view.paint.borrow();
        let pane = self.place != Place::Chrome;
        if pane {
            crate::window::glass::producers::paint(
                crate::window::glass::producers::Producer::Path,
                bounds,
                if *focused {
                    ink.surface
                } else {
                    ink.background
                },
                window,
                cx,
            );
            let rule = Bounds::new(
                point(bounds.origin.x, bounds.bottom() - PANE_HAIRLINE),
                size(bounds.size.width, PANE_HAIRLINE),
            );
            window.paint_quad(fill(rule, ink.muted_frame));
        }
        // The ancestors rest muted in the chrome and in the foreground on a dual pane; the leaf and a lit parent draw in the foreground.
        let rest = if pane { ink.foreground } else { ink.muted };
        let style = match strip.hovered.and_then(|at| strip.crumbs().get(at)) {
            Some(crumb) if crumb.parent() => CursorStyle::Arrow,
            _ => CursorStyle::IBeam,
        };
        window.set_cursor_style(style, hitbox);
        let pad = self.pad(&paint.scale());
        let left = bounds.origin.x + px(pad);
        let height = if pane {
            bounds.size.height - PANE_HAIRLINE
        } else {
            bounds.size.height
        };
        // The git label trails the leaf, so it moves with the crumbs as part of the one line.
        let trail = git
            .as_ref()
            .map_or(0., |run| GIT_GAP + f32::from(run.line().width));
        // A path keeps its reading order in a mirrored window: its crumbs move as one line.
        let line = self.line_bounds(bounds, pad, strip.width(), trail);
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            window.with_unmirrored(line, |window| {
                for (index, (crumb, run)) in
                    strip.crumbs().iter().zip(&paint.runs[slot]).enumerate()
                {
                    let held = view.drop_target == Some((slot, index)) && cx.has_active_drag();
                    let lit = crumb.last
                        || held
                        || (crate::list::hover_wash::HoverWash::on(cx)
                            && strip.hovered == Some(index)
                            && !crumb.elided);
                    let extent = strip.extent(index);
                    let x = left + px(extent.map_or(0., |(left, _)| left));
                    if let Some((_, width)) = extent {
                        paint.pointer.painted(
                            slot,
                            index,
                            Bounds::new(point(x, bounds.top()), size(px(width), height)),
                            window,
                        );
                    }
                    // The wash spans the whole crumb, separator included, the same span hit accepts, as v0.3.12 does.
                    if let Some((_, width)) = extent.filter(|_| held) {
                        let target = Bounds::new(point(x, bounds.top()), size(px(width), height));
                        window
                            .paint_quad(fill(target, ink.accent.opacity(crate::list::CURSOR_WASH)));
                        window.paint_quad(fill(
                            Bounds::new(target.origin, size(px(2.), height)),
                            ink.controls.focus,
                        ));
                    }
                    paint_run(
                        run,
                        x,
                        bounds.origin.y,
                        height,
                        if lit { ink.foreground } else { rest },
                        window,
                    );
                }
                if let Some(run) = git.as_ref() {
                    paint_run(
                        run,
                        left + px(strip.end() + GIT_GAP),
                        bounds.origin.y,
                        height,
                        ink.muted,
                        window,
                    );
                }
            })
        });
    }
}
