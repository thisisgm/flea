//! Prepaint picks the drawn tiles and their prepared captions; paint lays plates, then pictures, marks and glyphs in one layer.
use super::{Bold, Drawn, DropKind, GridElement, GridState, Ink};
use crate::accessibility::{listing::ListingRow, Viewport};
use crate::g2::plugins::custom_icons;
use crate::grid::{
    captions,
    geometry::{Rect, CACHE_ROWS},
    tile::{self, Shaping},
    Shown,
};
use gpui::{
    fill, px, App, Bounds, ContentMask, Element, ElementId, GlobalElementId, InspectorElementId,
    LayoutId, Pixels, Window,
};
use std::rc::Rc;

// Board grid.html and Theme.qml: 18% cursor wash, 8% hover, 14% match wash, 0.55 cut; ink.selection.fill marks selection.
const HOVER: f32 = 0.08;
const MATCH_WASH: f32 = 0.14;
const CUT: f32 = 0.55;

#[path = "ground.rs"]
mod ground;
pub(super) use ground::baseline as tip_baseline;
pub(super) use ground::bounds_of;
use ground::{label_run, paint_ground, plate};
#[path = "tile_paint.rs"]
mod tile_paint;

impl GridElement {
    fn prepare(
        &self,
        state: &mut GridState,
        bounds: Bounds<Pixels>,
        window: &Window,
        cx: &mut App,
    ) {
        let shown = self
            .shown
            .as_deref()
            .map_or(Shown::All(self.held.total), Shown::Only);
        let view = &self.view;
        let size = (f32::from(bounds.size.width), f32::from(bounds.size.height));
        let layout = view.layout_in(size, shown.total());
        let scroll = layout.settle(view.scroll, self.reveal, &self.held, self.shown.as_deref());
        let caption_size = px(layout.metrics.body_small);
        let advance = state.advance(caption_size, window);
        let shaping = Shaping {
            listing: self.held.listing,
            font: state.font.clone(),
            size: caption_size,
            scale: window.scale_factor(),
        };
        let range = layout.drawn(scroll);
        let rows = range.len().div_ceil(layout.columns) + 2 * CACHE_ROWS;
        let GridState {
            tiles, bold, drawn, ..
        } = state;
        tiles.begin(&shaping, rows * layout.columns);
        drawn.clear();
        let line = layout.metrics.caption_line;
        let query = &self.overlay.query;
        let mut row_icons = custom_icons::Frame::new(self.icon_path.as_deref(), cx);
        let mut row_emblems =
            crate::g2::plugins::emblems::Frame::new(self.icon_path.as_deref(), cx);
        for at in range {
            let Some(listing) = shown.at(at) else {
                continue;
            };
            let row = self.held.row(listing);
            let cell = layout.cell(scroll, at);
            let slot = layout.slot(cell);
            let clip = self.decor.clip_row(listing, row);
            let drop = self
                .overlay
                .drop
                .filter(|target| target.0 == listing)
                .map(|target| target.1);
            let lines = if drop.is_some() { 1 } else { 2 };
            let mut caption = layout.caption(cell, clip.is_some(), lines);
            let per_line = (caption.width / advance).floor().max(0.) as usize;
            let tile = match row {
                Some(facts) => {
                    Some(tiles.get_or_prepare(listing, facts, (per_line, lines), || {
                        tile::prepare_for(&self.overlay, facts, per_line, lines, &shaping, window)
                    }))
                }
                None => tiles.kept(listing),
            };
            // Dots hang under the caption, so a tagged tile keeps the board's pitch and leaves them that room.
            let tagged = row.is_some_and(|row| row.tags.is_some());
            let line = tile.as_ref().filter(|_| !tagged).map_or(line, |tile| {
                let frame = layout.frame(cell);
                tile.pitch(line, caption_size, frame.bottom() - caption.y)
            });
            let cursor = self.focus.cursor() == listing;
            let editing = self.overlay.renaming == Some(listing);
            let thumbnail = row.and_then(|row| {
                self.decor
                    .thumbnail(listing)
                    .filter(|thumb| thumb.identity.is(row))
            });
            let decoded = thumbnail.as_ref().map(|thumb| thumb.decoded());
            let jumps = self.overlay.jump_matches.as_deref();
            let jump_hit = jumps.is_some_and(|rows| rows.binary_search(&listing).is_ok());
            let marked =
                !query.is_empty() && !editing && tile.is_some() && (jumps.is_none() || jump_hit);
            let washes = if marked && !cursor {
                tiles.washes(listing, query, (caption.width, line), |cached| {
                    tile::washes(
                        cached,
                        &captions::caption_marks(&cached.caption, query),
                        caption.width,
                        line,
                    )
                })
            } else {
                None
            };
            if let Some(tile) = tile.as_ref().filter(|_| marked && cursor) {
                let kept = bold.as_ref().is_some_and(|held| {
                    held.listing == listing && &held.query == query && Rc::ptr_eq(&held.tile, tile)
                });
                if !kept {
                    let marks = captions::caption_marks(&tile.caption, query);
                    *bold = Some(Bold {
                        listing,
                        query: query.clone(),
                        tile: Rc::clone(tile),
                        lines: tile::bold(tile, &marks, &shaping, window),
                    });
                }
            }
            let drawn_lines = tile.as_ref().map_or(0, |tile| tile.lines.len().min(lines));
            let widest = tile
                .as_ref()
                .map_or(0., |tile| tile.widest)
                .min(caption.width);
            let painted_height = tile
                .as_ref()
                .map_or(0., |tile| tile.text_height(drawn_lines, line));
            caption.height = caption.height.max(painted_height.ceil());
            drawn.push(Drawn {
                painted_mark: Default::default(),
                view: at,
                listing,
                cell,
                slot,
                caption,
                painted: Rect {
                    x: caption.x + (caption.width - widest) / 2.,
                    y: caption.y,
                    width: widest,
                    height: painted_height,
                },
                picture: decoded.map(|decoded| {
                    crate::grid::element::pictures::picture_bounds(
                        self.decor.pictures(),
                        listing,
                        thumbnail.as_ref().map(|thumb| thumb.kind),
                        slot,
                        decoded,
                        window,
                    )
                }),
                decoded,
                kind: thumbnail.as_ref().map(|thumb| thumb.kind),
                cursor,
                selected: self.focus.selected(listing),
                hovered: !self.overlay.focus_blocked
                    && view.hovered == Some(at)
                    && self.focus.hover_shown(),
                editing,
                drop,
                lines: drawn_lines,
                pitch: line,
                washes,
                language: row
                    .filter(|_| thumbnail.is_none())
                    .and_then(|row| self.decor.language(row)),
                plugin_icon: row_icons.row(row, thumbnail.is_some(), cx),
                emblems: row.map_or([None, None], |facts| {
                    row_emblems.row(&facts.name, facts.emblems, cx)
                }),
                image: thumbnail.map(|thumb| thumb.image.clone()),
                tile,
                clip,
                bold: marked && cursor,
                jump_hit,
            });
        }
        if !drawn.iter().any(|drawn| drawn.bold) {
            *bold = None;
        }
        let logical = drawn
            .first()
            .map_or(1., |first| layout.mark(first.slot).width);
        row_icons.queue(logical, window, cx);
        row_emblems.finish(window, cx);
        self.prepare_hover(state, layout, scroll, bounds);
        let shown_tip = state.drawn.iter().find(|drawn| {
            drawn.hovered && !drawn.editing && drawn.drop.is_none() && drawn.elided()
        });
        let kept = state.tip.take();
        state.tip = shown_tip.and_then(|drawn| {
            let name = self.held.row(drawn.listing).map(|row| row.name.as_str())?;
            Some(super::tip::prepare(
                kept,
                drawn,
                name,
                &layout.metrics,
                (layout.width, layout.height),
                &state.font,
                window,
            ))
        });
    }
}

impl Element for GridElement {
    type RequestLayoutState = ();
    type PrepaintState = (Ink, Option<Viewport<ListingRow>>);

    fn id(&self) -> Option<ElementId> {
        self.owner
            .as_ref()
            .map(|owner| ("file-grid", owner.side).into())
            .or_else(|| self.a11y_click.as_ref().map(|_| "picker-file-grid".into()))
    }

    fn a11y_role(&self) -> Option<gpui::Role> {
        (self.owner.is_some() || self.a11y_click.is_some()).then_some(gpui::Role::List)
    }

    fn write_a11y_info(&self, node: &mut gpui::accesskit::Node) {
        if let Some(label) = &self.accessible_label {
            node.set_label(label.as_str());
        }
        node.set_multiselectable();
    }

    fn a11y_synthetic_children(
        &mut self,
        (_, viewport): &mut Self::PrepaintState,
        builder: &mut gpui::A11ySubtreeBuilder,
    ) {
        if let Some(viewport) = viewport {
            self.accessible_tiles(viewport.bounds, viewport, builder);
        }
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
    ) -> Self::PrepaintState {
        let mut state = self.state.borrow_mut();
        self.prepare(&mut state, bounds, window, cx);
        if state.shaped_labels.is_none() && state.drawn.iter().any(|drawn| drawn.drop.is_some()) {
            let size = px(state
                .layout
                .as_ref()
                .map_or(12., |layout| layout.metrics.caption));
            let [move_, copy, link] = [DropKind::Move, DropKind::Copy, DropKind::Link]
                .map(|kind| label_run(state.label(kind), &state, size, window));
            state.shaped_labels = Some([move_, copy, link]);
        }
        state.frame_held = Some(Rc::clone(&self.held));
        let viewport = (self.owner.is_some() || self.a11y_click.is_some())
            .then(|| Viewport::new(bounds, window));
        (
            state.record_frame(
                bounds,
                Ink::for_window(window, cx, self.focus.selection_fill()),
            ),
            viewport,
        )
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        (ink, viewport): &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(viewport) = viewport {
            if let Some(owner) = &self.owner {
                viewport.register(window, owner.handler(crate::state::Shell::grid_a11y_open));
            } else if let Some(click) = &self.a11y_click {
                let click = click.clone();
                viewport.register(window, move |target, window, cx| click(target, window, cx));
            }
        }
        let ink = *ink;
        use crate::window::glass::producers;
        let listing = producers::color(producers::Producer::Listing, ink.background, window, cx);
        let surface = cx
            .try_global::<crate::palette::Theme>()
            .map_or(listing, |theme| theme.surface);
        let mut icons = crate::palette::RowIcons::new(listing, surface);
        let focused = self.cursor_strong(cx);
        let corner = crate::compositor::corner(cx);
        let marks =
            crate::window::glass::producers::row_marks(ink.background, ink.foreground, window, cx);
        let mut state = self.state.borrow_mut();
        state.frames += 1;
        let state = &*state;
        let origin = bounds.origin;
        crate::window::glass::producers::paint(
            crate::window::glass::producers::Producer::Listing,
            bounds,
            ink.background,
            window,
            cx,
        );
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            for drawn in &state.drawn {
                let frame = bounds_of(
                    origin,
                    state
                        .layout
                        .as_ref()
                        .map_or(drawn.cell, |layout| layout.frame(drawn.cell)),
                );
                paint_ground(
                    frame,
                    drawn,
                    &ink,
                    (focused, self.cursor_edge(drawn)),
                    listing,
                    corner,
                    window,
                );
                if drawn.drop.is_some() {
                    let cell = bounds_of(origin, drawn.cell);
                    super::drop::paint(cell, &ink, drawn.selected, window);
                }
                for wash in drawn.washes.as_deref().unwrap_or_default() {
                    let at = Rect {
                        x: drawn.caption.x + wash.x,
                        y: drawn.caption.y + wash.y,
                        ..*wash
                    };
                    let tint = if drawn.selected {
                        ink.selection.matched
                    } else {
                        ink.accent.opacity(MATCH_WASH)
                    };
                    window.paint_quad(fill(bounds_of(origin, at), tint));
                }
            }
            // One layer for every picture, mark and glyph, so the scene orders the whole grid once rather than once a tile.
            window.paint_layer(|window| {
                for drawn in &state.drawn {
                    self.paint_tile(state, drawn, origin, (&ink, marks, &mut icons), window, cx);
                }
            });
            if let Some(tip) = &state.tip {
                let gap = state
                    .layout
                    .as_ref()
                    .map_or(0., |layout| layout.metrics.gap);
                super::tip::paint(tip, origin, gap, &ink, window);
            }
            // A cut picture fades toward its own ground, which the pane exposes no opacity for; marks and glyphs fade by ink.
            for drawn in state.drawn.iter().filter(|drawn| {
                drawn.picture.is_some() && drawn.clip.as_ref().is_some_and(|clip| clip.cut)
            }) {
                let ground = plate(drawn, &ink, focused)
                    .map_or(ink.background, |plate| ink.background.blend(plate));
                let slot = bounds_of(origin, drawn.slot);
                window
                    .paint_layer(|window| window.paint_quad(fill(slot, ground.opacity(1. - CUT))));
            }
        });
    }
}
