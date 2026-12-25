//! Compose the committed track Elements and the shared empty and refusal producers inside each track's clip.
#[path = "columns_render/census.rs"]
mod census;
use render_tile::{loading_tile, sync_tile, tile};
#[path = "columns_render/render_tile.rs"]
mod render_tile;
#[path = "columns_render/rest.rs"]
mod rest;
use crate::{
    columns::{
        element::TrackElement,
        geometry::{Slot, DIVIDER},
        paint::Focus,
        TrackRows, TrackState, TrackView,
    },
    state::Shell,
};
use gpui::{div, prelude::*, px, AnyElement, Context, IntoElement};
use std::rc::Rc;

impl Shell {
    pub(crate) fn render_columns(
        &mut self,
        side: usize,
        mark_drawn: bool,
        held_contents: Option<Rc<crate::g2::file_search::contents::Held>>,
        mut rows: crate::list::RowStates,
        window: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let focus_blocked = rows.cursor_edge == crate::controls::CursorEdge::Covered;
        self.advance_columns_scroll(side, window, cx);
        let theme = cx
            .try_global::<crate::palette::Theme>()
            .copied()
            .unwrap_or_default();
        let palette = crate::list::Palette::inherited(&window.text_style(), theme);
        let active_track = self.panes[side]
            .as_ref()?
            .columns
            .as_ref()?
            .area
            .layout
            .track(Slot::Active)?;
        #[cfg(test)]
        super::super::motion_frame::built(super::super::motion_frame::Slot::Pane, cx);
        let room = (active_track.width - DIVIDER).max(0.);
        let no_match = self.search_empty(side, room, window, cx);
        let blocked = focus_blocked
            || self.pointer_input_blocked(window.mouse_position(), cx)
            || cx.has_active_drag();
        let renaming = self.renaming_row(side);
        let grow = self.grows[side];
        let tag_slot = self.panes[side]
            .as_ref()
            .is_some_and(|host| self.tag_slot(side, host.pane.held.listing));
        let dropping = self.file_column_cue(side, window, cx);
        let state_view = self.pane_state_view(side, cx);
        let (menu_target, rename_slot) = self.column_menu_focus(side);
        let host = self.panes[side].as_mut()?;
        let caption = mark_drawn.then(|| host.loading_caption(&self.chrome.aliases));
        let active = host.columns.as_mut()?;
        active.settle_hover(host.pane.held.listing, blocked || host.pane.busy());
        if rest::rehover(host, blocked) {
            Self::next_pane_frame(side, window, cx);
        }
        let active = host.columns.as_mut()?;
        rows.hovered = active
            .hover
            .as_ref()
            .filter(|hover| hover.slot == Slot::Active)
            .map(|hover| hover.index);
        let contents_scroll = active.scroll[Slot::Active.index()]
            .input
            .drawn(host.pane.scroll_y);
        let (row_height, band) = host.columns_rows();
        let peek_row = host.list.borrow().columns_row();
        let grey = !rows.focused || cx.has_active_drag();
        let mut blocks = Self::contents_element(
            host,
            &self.launch.settings.data,
            held_contents,
            rows,
            contents_scroll,
            window,
            cx,
        )
        .map(Self::contents_overlay);
        let selected = host.shared_selection();
        let query: Rc<str> = host.highlight_query().into();
        let jump_matches = host.jump.matches(host.pane.held.listing);
        let columns = host.columns.as_mut()?;
        columns.area.set_row(peek_row);
        let tracks = Rc::clone(columns.area.tracks());
        columns.painters.retain(&tracks);
        for slot in 0..columns.heroes.len() {
            if !tracks
                .iter()
                .any(|track| track.slot.index() == slot && track.state == TrackState::Loading)
            {
                columns.loading_since[slot].set(None);
            }
            if tracks.iter().any(|track| track.slot.index() == slot) {
                continue;
            }
            if let (Some((_, TrackState::Empty, _)), Some(hero)) =
                (columns.shown[slot].take(), &columns.heroes[slot])
            {
                hero.update(cx, |hero, cx| hero.hide(cx));
            }
        }
        let list = host.list.borrow();
        let typeface = list.typeface.clone();
        let words = Rc::clone(&list.view.words);
        let languages = list.view.lang_marks;
        let focus = Rc::new(Focus {
            drop: dropping,
            cursor: (!host.pane.busy() || host.pane.swap.holding).then_some(host.pane.cursor),
            selected,
            renaming,
            rename_slot,
            menu_target,
            grow,
            hover: columns
                .hover
                .as_ref()
                .map(|hover| (hover.slot, hover.index)),
            hover_wash: crate::list::hover_wash::HoverWash::on(cx),
            grey,
            focus_blocked,
        });
        drop(list);
        let clip = self.clipboard.column_marks();
        let mut area = div().size_full().relative().overflow_hidden();
        let child = super::with_pane(
            &host.pane,
            &host.nav,
            host.filter.shown.as_deref(),
            |pane| pane.child(),
        );
        columns.counters.blank_frames += usize::from(tracks.iter().any(|view| {
            let requested = if view.slot == Slot::Child {
                !child.is_empty() && columns.area.drawn.contains(&child)
            } else {
                columns.area.drawn.contains(&view.path)
            };
            // A loading column held back by the mark's delay is blank on purpose, never a lost tile.
            view.slot != Slot::Active
                && requested
                && view.state == TrackState::Rows
                && !(columns.area.landing.loading(&view.path, host.pane.path())
                    && !columns.area.landing.revealed(&view.path, host.pane.path()))
                && match &view.rows {
                    TrackRows::Blank => true,
                    TrackRows::Peek(rows) => rows.is_empty(),
                    _ => false,
                }
        }));
        for (at, view) in tracks.iter().enumerate() {
            let paint = columns.painters.painter(view.slot, &typeface);
            let scroll = if view.slot == Slot::Active {
                host.pane.scroll_y
            } else {
                columns.area.scroll(view.slot)
            };
            let mut element = TrackElement::new(
                Rc::clone(&tracks),
                at,
                Some(Rc::clone(&host.pane.held)),
                Rc::clone(&focus),
                columns.scroll[view.slot.index()].input.drawn(scroll),
                clip.clone(),
                paint,
                Rc::clone(&words),
            )
            .with_languages(languages)
            .with_folder_size(self.launch.settings.render().folder_size);
            element = element
                .with_tag_slot(view.slot == Slot::Active && tag_slot)
                .with_rows(peek_row, peek_row);
            if view.slot == Slot::Active {
                element = element
                    .with_rows(row_height, band)
                    .with_sizes(Rc::new(crate::columns::walks::Walked {
                        list: Rc::clone(&host.list),
                        listing: host.pane.held.listing,
                    }))
                    .with_pictures(Rc::clone(&host.list.borrow().pictures))
                    .with_filter(host.filter.shown.clone())
                    .with_location(host.pane.state.search)
                    .covered(blocks.is_some())
                    .with_query(Rc::clone(&query))
                    .with_jump_matches(jump_matches.clone());
            }
            if window.is_a11y_active()
                && matches!(view.rows, TrackRows::Listing | TrackRows::Peek(_))
            {
                let label = if view.slot == Slot::Active {
                    self.locale.catalog.tr("settings.choice.view_columns")
                } else {
                    crate::row::shown_name(&view.path).into_owned()
                };
                element = element
                    .with_accessibility(crate::accessibility::PaneOwner::new(side, cx), label);
            }
            let mut track = div()
                .absolute()
                .left(px(view.x))
                .top_0()
                .w(px(view.width))
                .h_full()
                .overflow_hidden()
                .child(element);
            if view.slot == Slot::Active {
                track = track.children(blocks.take());
            }
            if !matches!(view.rows, TrackRows::Preview) && view.slot != Slot::Active {
                track = track.child(super::scroll_bar::surface(
                    cx.entity(),
                    side,
                    view.slot,
                    Rc::clone(&tracks),
                    focus.grow_for(view.slot),
                ));
            }
            if matches!(view.rows, TrackRows::Preview) {
                if columns.preview_hosted
                    && let Some(preview) = &host.preview
                {
                    track = track.child(tile().child(preview.clone()));
                }
            } else if view.slot != Slot::Active {
                sync_tile(
                    columns,
                    view,
                    self.locale.revision,
                    &self.locale.catalog,
                    cx,
                );
                let slot = view.slot.index();
                if let Some(mark) = columns.loading[slot]
                    .as_ref()
                    .filter(|_| view.state != TrackState::Loading)
                {
                    mark.show(false, palette.metadata_frame);
                }
                if view.state == TrackState::Empty {
                    track = track.child(tile().children(columns.heroes[slot].clone()));
                } else if matches!(view.state, TrackState::Locked(_)) {
                    track = track.child(tile().children(columns.notices[slot].clone()));
                } else if view.state == TrackState::Loading {
                    let mark = Rc::clone(columns.loading[slot].get_or_insert_with(Rc::default));
                    let since = Rc::clone(&columns.loading_since[slot]);
                    let shell = cx.entity().downgrade();
                    let signal = gpui::canvas(
                        |_, _, _| (),
                        move |bounds, _, window, cx| {
                            if since.get().is_some()
                                || bounds.size.width <= px(0.)
                                || bounds.size.height <= px(0.)
                            {
                                return;
                            }
                            let Some(entity) = shell.upgrade() else {
                                return;
                            };
                            let pending = entity.read_with(cx, |shell, _| {
                                let host = shell.panes[side].as_ref()?;
                                since.set(Some(host.pane.now()));
                                Some(host.columns.as_ref()?.paint_pending.replace(true))
                            });
                            if pending != Some(false) {
                                return;
                            }
                            let shell = shell.clone();
                            window.defer(cx, move |window, cx| {
                                let _ =
                                    shell.update(cx, |shell, cx| shell.columns_drawn(window, cx));
                            });
                        },
                    )
                    .absolute()
                    .size_full();
                    track = track.child(
                        loading_tile(
                            mark,
                            &typeface,
                            palette.muted,
                            self.locale.catalog.tr("window.loading").into(),
                            window,
                        )
                        .child(signal),
                    );
                }
            } else if let Some(caption) = &caption {
                track = track.child(loading_tile(
                    Rc::clone(&host.pane.swap.mark),
                    &typeface,
                    palette.muted,
                    caption.clone(),
                    window,
                ));
            }
            if view.slot == Slot::Active {
                // The track's own bar sits above the shared gestures, so a lane press never reaches a row.
                track = track
                    .child(super::gestures::surface(side, palette, cx))
                    .child(super::scroll_bar::surface(
                        cx.entity(),
                        side,
                        view.slot,
                        Rc::clone(&tracks),
                        focus.grow_for(view.slot),
                    ));
            }
            area = area.child(track);
        }
        area = area.child(remainder_ground(&tracks, palette.background));
        let hero = no_match
            .map(|hero| (hero, "columns-no-match"))
            .or_else(|| state_view.map(|state| (state.into_any_element(), "columns-state-slot")));
        if let Some((hero, selector)) = hero {
            area = area.child(
                div()
                    .absolute()
                    .left(px(active_track.x))
                    .top_0()
                    .w(px(room))
                    .h_full()
                    .overflow_hidden()
                    .debug_selector(move || selector.into())
                    .child(hero),
            );
        }
        area = area.children(census::surface(
            host.pane.path(),
            &columns.painters,
            &tracks,
        ));
        area = area.children(super::edge::surface(self, side, cx));
        Some(
            super::gestures::draggable(area, side, cx)
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(move |shell, event, window, cx| {
                        shell.columns_pointer(side, event, window, cx)
                    }),
                )
                .on_mouse_down(
                    gpui::MouseButton::Right,
                    cx.listener(move |shell, event, window, cx| {
                        shell.columns_pointer(side, event, window, cx)
                    }),
                )
                .on_scroll(cx.listener(move |shell, event, window, cx| {
                    let stamp = window.scroll_event_timestamp_ms();
                    shell.columns_wheel(side, event, stamp, cx)
                }))
                .into_any_element(),
        )
    }
}

/// The list ground right of the last track only, so no strip is clear and no track is painted twice.
pub(super) fn remainder_ground(
    tracks: &[TrackView],
    background: gpui::Hsla,
) -> impl IntoElement + use<> {
    let covered = tracks
        .iter()
        .map(|track| track.x + track.width)
        .fold(0., f32::max);
    gpui::canvas(
        |_, _, _| (),
        move |bounds, _, window, cx| {
            if bounds.size.width > px(0.) && bounds.size.height > px(0.) {
                let owner = crate::window::glass::producers::Producer::Listing;
                crate::window::glass::producers::paint(owner, bounds, background, window, cx);
            }
        },
    )
    .absolute()
    .left(px(covered))
    .right_0()
    .top_0()
    .h_full()
}

#[cfg(test)]
#[path = "columns_render/remainder_tests.rs"]
mod remainder_tests;
