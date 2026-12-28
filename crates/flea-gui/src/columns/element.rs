//! One custom Element per drawn track: fixed rows painted as quads, marks and prepared glyph runs, no layout node per row.
use super::cache::{Row, Shaping};
use super::geometry::{
    cells_in, mark_box, name_budget_in, picture_box, Slot, CHEVRON, COUNT_MAX, DIVIDER, GAP,
};
use super::glyphs::{paint_line, paint_svg, CHEVRON_LEFT_SVG, CHEVRON_SVG, COPY_SVG, SCISSORS_SVG};
use super::paint::{
    Clip, ClipMarks, Focus, FolderSizes, Palette, TrackPaint, CACHE_SCREENS, CLIP, CUT, EDGE,
};
pub(crate) use super::tracks::{lifted_row, row_at};
use super::tracks::{TrackRows, TrackView};
use crate::accessibility::{PaneOwner, Viewport};
use crate::grid::element::pictures::{paint_in_slot, Pictures};
use crate::list::pane::{visible_rows, Grow, Held, ROW_HEIGHT};
use crate::palette::Theme;
use gpui::{
    fill, point, px, size, App, Bounds, ContentMask, Element, ElementId, GlobalElementId,
    InspectorElementId, LayoutId, Pixels, TransformationMatrix, Window,
};
use std::{cell::RefCell, rc::Rc};
#[path = "tags.rs"]
mod tags;

mod accessibility;
mod menu_target;
mod options;
mod paint;

enum Names {
    Plain,
    Location,
    Covered,
}

pub struct TrackElement {
    owner: Option<PaneOwner>,
    accessible_label: Option<String>,
    tracks: Rc<[TrackView]>,
    at: usize,
    held: Option<Rc<Held>>,
    focus: Rc<Focus>,
    scroll_y: f32,
    clip: Option<Rc<dyn ClipMarks>>,
    sizes: Option<Rc<dyn FolderSizes>>,
    pictures: Option<Rc<Pictures>>,
    paint: Rc<RefCell<TrackPaint>>,
    words: Rc<crate::row::format::Words>,
    folder_size: flea::ui_logic_settings_pages::FolderSize,
    languages: bool,
    shown: Option<Rc<[usize]>>,
    tag_slot: bool,
    names: Names,
    query: Rc<str>,
    jump_matches: Option<Rc<[usize]>>,
    row_height: f32,
    band: f32,
}

impl TrackElement {
    // Words is required: a default would let a track print another locale's size text unnoticed.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        tracks: Rc<[TrackView]>,
        at: usize,
        held: Option<Rc<Held>>,
        focus: Rc<Focus>,
        scroll_y: f32,
        clip: Option<Rc<dyn ClipMarks>>,
        paint: Rc<RefCell<TrackPaint>>,
        words: Rc<crate::row::format::Words>,
    ) -> Self {
        Self {
            owner: None,
            accessible_label: None,
            tracks,
            at,
            held,
            focus,
            scroll_y,
            clip,
            sizes: None,
            pictures: None,
            paint,
            words,
            folder_size: flea::ui_logic_settings_pages::FolderSize::Size,
            languages: true,
            shown: None,
            tag_slot: false,
            names: Names::Plain,
            query: "".into(),
            jump_matches: None,
            row_height: ROW_HEIGHT,
            band: ROW_HEIGHT,
        }
    }

    fn view(&self) -> &TrackView {
        &self.tracks[self.at]
    }

    fn total(&self) -> usize {
        match &self.view().rows {
            TrackRows::Peek(rows) => rows.len(),
            TrackRows::Listing => match &self.shown {
                Some(rows) => rows.len(),
                None => self.held.as_ref().map_or(0, |held| held.total),
            },
            TrackRows::Preview | TrackRows::Blank => 0,
        }
    }
}

impl Element for TrackElement {
    type RequestLayoutState = ();
    type PrepaintState = (Palette, Option<Viewport<accessibility::TrackTarget>>);

    fn id(&self) -> Option<ElementId> {
        self.owner.as_ref().map(|owner| {
            (
                "column-track",
                owner.side * COUNT_MAX + self.view().slot.index(),
            )
                .into()
        })
    }

    fn a11y_role(&self) -> Option<gpui::Role> {
        self.owner.as_ref().map(|_| gpui::Role::List)
    }

    fn write_a11y_info(&self, node: &mut gpui::accesskit::Node) {
        if let Some(label) = &self.accessible_label {
            node.set_label(label.as_str());
        }
        if self.view().slot == Slot::Active {
            node.set_multiselectable();
        }
    }

    fn a11y_synthetic_children(
        &mut self,
        (_, viewport): &mut Self::PrepaintState,
        builder: &mut gpui::A11ySubtreeBuilder,
    ) {
        if let Some(viewport) = viewport {
            self.accessible_rows(viewport, builder);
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
        let theme = cx.try_global::<Theme>().copied().unwrap_or_default();
        let mut paint = self.paint.borrow_mut();
        let advance = f32::from(paint.body_advance(window));
        let metrics = crate::list::Metrics::for_typeface(&paint.typeface);
        let view = &self.tracks[self.at];
        let width = f32::from(bounds.size.width);
        let active = view.slot == Slot::Active;
        let (shows_size, size_w) = if active {
            paint.size_cell(
                width,
                &metrics,
                advance,
                self.folder_size,
                &self.words,
                window,
            )
        } else {
            (false, super::geometry::SIZE_W)
        };
        // A refusal grows only the track hosting its editor.
        let grow = self.focus.grow_for(view.slot);
        paint.drawn = Some(super::paint::Drawn {
            bounds,
            focus: Rc::clone(&self.focus),
            tracks: Rc::clone(&self.tracks),
            at: self.at,
            scroll: self.scroll_y,
            held: self.held.clone(),
            shown: self.shown.clone(),
            grow,
            row_height: self.row_height,
            band: self.band,
            metrics,
            size_w,
            shows_size,
        });
        let shaping = Shaping {
            font: paint.typeface.font.clone(),
            body: paint.typeface.body,
            caption: paint.typeface.caption,
            plain_cells: name_budget_in(width, &metrics, shows_size, false, size_w, advance),
            chevron_cells: name_budget_in(width, &metrics, shows_size, true, size_w, advance),
            clip_cells: ((GAP + CLIP) / advance.max(1.)).ceil() as usize,
            size: shows_size,
            size_fit_limit: (shows_size
                && self.folder_size == flea::ui_logic_settings_pages::FolderSize::Items)
                .then_some(size_w),
            languages: self.languages,
            scale: window.scale_factor(),
            words: Rc::clone(&self.words),
            locating: matches!(self.names, Names::Location),
            query: Rc::clone(&self.query),
            jump_matches: self.jump_matches.clone(),
        };
        // ColumnRow.qml reserves the tag slot only on a row that shows tags, so an untagged name keeps the whole budget.
        let reserve = tags::reserved_cells(self.tag_slot, advance);
        let tagged_shaping = Shaping {
            plain_cells: shaping.plain_cells.saturating_sub(reserve),
            chevron_cells: shaping.chevron_cells.saturating_sub(reserve),
            ..shaping.clone()
        };
        let dropping = self
            .focus
            .drop
            .as_ref()
            .filter(|(slot, _, _)| *slot == view.slot)
            .map(|(_, row, label)| {
                let run = crate::list::painted_row::DropLine::shaped(
                    &mut paint.drop_line,
                    label,
                    &shaping.font,
                    shaping.caption,
                    window,
                );
                (*row, f32::from(run.line().width))
            });
        let height = f32::from(bounds.size.height);
        let total = self.total();
        let (first, last) = grow.span(self.scroll_y.max(0.), height, self.row_height, total);
        // An empty clipboard costs one question a frame, never one a row.
        let clip = self.clip.as_ref().filter(|clip| !clip.is_empty());
        let held = self.held.as_deref();
        let TrackPaint {
            cache,
            visible,
            pictures,
            plugin_icons,
            emblems,
            first: start,
            ..
        } = &mut *paint;
        cache.begin(&shaping, visible_rows(height) * CACHE_SCREENS);
        visible.clear();
        pictures.clear();
        plugin_icons.clear();
        emblems.clear();
        let visible_track = bounds.intersect(&window.content_mask().bounds).size.width > px(0.);
        let mut row_icons = crate::g2::plugins::custom_icons::Frame::new(
            visible_track.then_some(view.path.as_str()),
            cx,
        );
        let mut row_emblems = crate::g2::plugins::emblems::Frame::new(
            visible_track.then_some(view.path.as_str()),
            cx,
        );
        // ColumnRow.qml: only the listing's own column draws thumbnails, never a peek.
        let lender = self.pictures.as_deref().filter(|_| active);
        // A thumbnail is filtered to the mark slot's device pixels, the side paint draws it at.
        let slot_pixels =
            (picture_box(&metrics, self.band).2 * window.scale_factor()).ceil() as u32;
        *start = first;
        for position in first..last.max(first) {
            let index = self.shown.as_ref().map_or(position, |rows| rows[position]);
            let row = row_at(&view.rows, held, index);
            let mark = match (clip, row) {
                (Some(clip), Some(row)) => clip.mark(&view.path, row.name()),
                _ => Clip::None,
            };
            let walk = match (row, &self.sizes) {
                (Some(Row::Listing(facts)), Some(sizes)) if shows_size && facts.dir => {
                    sizes.size_for(index)
                }
                _ => None,
            };
            let tagged = reserve > 0
                && matches!(row, Some(Row::Listing(facts))
                    if facts.tags.as_ref().is_some_and(|names| !names.is_empty()));
            let row_shaping = if tagged { &tagged_shaping } else { &shaping };
            let narrow = dropping
                .filter(|(target, _)| *target == index)
                .map(|(_, label_width)| {
                    let mut narrow = row_shaping.clone();
                    let room =
                        ((width - metrics.pad - label_width - metrics.gap - metrics.label_x())
                            / advance.max(1.))
                        .floor()
                        .max(0.) as usize;
                    let room = room.saturating_sub(if tagged { reserve } else { 0 });
                    narrow.plain_cells = narrow.plain_cells.min(room);
                    narrow.chevron_cells = narrow.chevron_cells.min(room);
                    narrow
                });
            let prepared = row.map(|row| {
                cache.get(
                    index,
                    row,
                    mark != Clip::None,
                    walk,
                    narrow.as_ref().unwrap_or(row_shaping),
                    window,
                )
            });
            if let Some(prepared) = prepared
                .as_ref()
                .filter(|_| active && self.focus.cursor == Some(index))
            {
                prepared.prepare_cursor(&shaping.font, shaping.body, window);
            }
            // ColumnRow.qml dims a cut row's thumbnail with the rest of its mark.
            let picture = match (lender, row) {
                (Some(lender), Some(Row::Listing(facts))) => {
                    lender.lend(index, facts).and_then(|picture| {
                        let dim = if mark == Clip::Cut { CUT } else { 1. };
                        lender.slotted_or_icon(picture, slot_pixels, dim)
                    })
                }
                _ => None,
            };
            let icon = match row {
                Some(Row::Listing(facts)) => row_icons.row(Some(facts), picture.is_some(), cx),
                Some(Row::Peek(peek)) => {
                    row_icons.item(&peek.name, peek.dir, 0, peek.link, peek.mtime, false, cx)
                }
                None => None,
            };
            if icon.is_some() {
                plugin_icons.resize_with(visible.len(), || None);
                plugin_icons.push(icon);
            }
            let row_badge = match row {
                Some(Row::Listing(facts)) => row_emblems.row(&facts.name, facts.emblems, cx),
                Some(Row::Peek(peek)) => row_emblems.row(&peek.name, [None, None], cx),
                None => [None, None],
            };
            if row_badge[0].is_some() {
                emblems.resize_with(visible.len(), || [None, None]);
                emblems.push(row_badge);
            }
            pictures.push(picture);
            visible.push((index, prepared, mark));
        }
        row_icons.queue(mark_box(&metrics, self.band).2, window, cx);
        row_emblems.finish(window, cx);
        let mut palette = Palette::inherited(&window.text_style(), theme);
        if view.slot == Slot::Active && !self.focus.selected.is_empty() {
            let base = crate::list::Palette::inherited(&window.text_style(), theme);
            palette.selection = crate::palette::Selection::for_list(&base, window, cx);
        }
        paint.painted = Some(palette);
        (
            palette,
            self.owner.as_ref().map(|_| Viewport::new(bounds, window)),
        )
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        (palette, viewport): &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let (Some(owner), Some(viewport)) = (&self.owner, viewport) {
            viewport.register(
                window,
                owner.handler(crate::state::Shell::columns_a11y_open),
            );
        }
        if !matches!(self.names, Names::Covered) {
            self.paint_track(bounds, *palette, window, cx);
        }
        let mut paint = self.paint.borrow_mut();
        paint.paint_serial = paint.paint_serial.wrapping_add(1);
    }
}
