//! Open With application icons: each entry's own Icon= file, as the backend's icon index resolved it for v0.3.12, rasterized off the UI thread at the row's mark size.
use crate::{g2::quick_look_overlay, state::Shell};
use flea::ui_logic_context_menus::fit::SLOT;
use flea::ui_logic_open_with_properties::openwith::icons::Icons;
#[cfg(test)]
use gpui::RenderImage;
use gpui::{AnyWindowHandle, App, Bounds, Context, EntityId, Pixels, SharedString, Window};
use std::{
    collections::HashSet,
    sync::{atomic::AtomicU64, Arc},
};

#[path = "app_icons_cache.rs"]
mod cache;
pub(crate) use cache::AppIcons;
#[cfg(test)]
pub(crate) use cache::MAX_HELD_ICONS;

fn ensure_close_listener(cx: &mut App) {
    let icons = cx.default_global::<AppIcons>();
    if !icons.listening_for_close {
        icons.listening_for_close = true;
        cx.on_window_closed(|cx, closed| cx.default_global::<AppIcons>().drop_window(closed))
            .detach();
    }
}

fn notify_icons(cx: &mut App, window: AnyWindowHandle, owner: EntityId) {
    ensure_close_listener(cx);
    let pending = cx
        .default_global::<AppIcons>()
        .pending
        .entry(window)
        .or_default();
    let arm = pending.is_empty();
    pending.insert(owner);
    if arm
        && window
            .update(cx, |_, window, _| {
                let handle = window.window_handle();
                window.on_next_frame(move |_, cx| {
                    if let Some(owners) = cx.default_global::<AppIcons>().pending.remove(&handle) {
                        for owner in owners {
                            cx.notify(owner);
                        }
                    }
                });
            })
            .is_err()
    {
        cx.default_global::<AppIcons>().pending.remove(&window);
    }
}

#[cfg(test)]
thread_local! {
    pub(crate) static PAINTED: std::cell::RefCell<Option<Vec<String>>> = const { std::cell::RefCell::new(None) };
    pub(crate) static FALLBACKS: std::cell::RefCell<Option<Vec<(String, gpui::Hsla)>>> = const { std::cell::RefCell::new(None) };
    pub(crate) static FORCE_PAINT_ERR: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Tests can hold completion until the initiating window is gone, without delaying or changing production raster work.
#[cfg(test)]
pub(crate) fn hold_completions(cx: &mut App) -> async_channel::Sender<()> {
    let (release, gate) = async_channel::bounded(1);
    cx.default_global::<AppIcons>().completion_gate = Some(gate);
    release
}

/// Whether this icon slot was requested, including a pending or failed raster.
#[cfg(test)]
pub(crate) fn requested(path: &str, window: &Window, cx: &App) -> bool {
    cx.try_global::<AppIcons>().is_some_and(|icons| {
        icons
            .held
            .contains_key(&(SharedString::from(path.to_owned()), side(window)))
    })
}

/// Whether this icon key is already held in the cache at the given logical size.
#[cfg(test)]
pub(crate) fn is_held(path: &SharedString, logical: f32, window: &Window, cx: &App) -> bool {
    cx.try_global::<AppIcons>().is_some_and(|icons| {
        icons
            .held
            .contains_key(&(path.clone(), pixels(logical, window)))
    })
}

#[cfg(test)]
pub(crate) fn raster_starts(cx: &App) -> usize {
    cx.try_global::<AppIcons>()
        .map_or(0, |icons| icons.raster_starts)
}

#[cfg(test)]
pub(crate) fn has_pending_wakeup(window: AnyWindowHandle, cx: &App) -> bool {
    cx.try_global::<AppIcons>()
        .and_then(|icons| icons.pending.get(&window))
        .is_some_and(|owners| !owners.is_empty())
}

/// Only rows intersecting the open flyout's viewport may start icon work, at the flyout's own mark size.
fn visible(menu: &super::menu::Menu) -> (Vec<String>, f32) {
    let Some(flyout) = menu
        .flyout
        .as_ref()
        .filter(|flyout| flyout.action == "openWith")
    else {
        return (Vec::new(), SLOT);
    };
    let card = &flyout.card;
    let metrics = card.built.metrics;
    let mut top = -card.content_y;
    let mut wanted = Vec::new();
    for entry in &card.entries {
        if top >= card.view_h {
            break;
        }
        let height = metrics.height(entry);
        if top + height > 0 {
            if let Some(icon) = entry.icon.as_ref().filter(|icon| !icon.is_empty()) {
                wanted.push(icon.clone());
            }
        }
        top += height;
    }
    (wanted, metrics.slot)
}

/// The mark slot's side in device pixels at the window's scale.
#[cfg(test)]
fn side(window: &Window) -> u32 {
    pixels(SLOT, window)
}

/// The mark slot's raster side includes the card's body scale and the display scale.
fn pixels(logical: f32, window: &Window) -> u32 {
    (logical * window.scale_factor()).round().max(1.) as u32
}

/// The raster this icon file holds at the flyout mark size, once one landed.
#[cfg(test)]
pub(crate) fn held(path: &str, window: &Window, cx: &App) -> Option<Arc<RenderImage>> {
    held_at(path, SLOT, window, cx)
}

#[cfg(test)]
pub(crate) fn held_at_side(path: &str, side: u32, cx: &App) -> Option<Arc<RenderImage>> {
    cx.try_global::<AppIcons>()?
        .held
        .get(&(SharedString::from(path.to_owned()), side))?
        .image
        .clone()
}

#[cfg(test)]
fn held_at(path: &str, logical: f32, window: &Window, cx: &App) -> Option<Arc<RenderImage>> {
    held_at_side(path, pixels(logical, window), cx)
}

/// Paints the application's icon at its mark size; false leaves its existing window fallback.
pub(crate) fn paint(
    path: &str,
    logical: f32,
    at: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    paint_shared(
        &SharedString::from(path.to_owned()),
        logical,
        at,
        window,
        cx,
    )
}

/// Zero-allocation painter for cached `SharedString` icon keys; false restores built-in fallback.
pub(crate) fn paint_shared(
    path: &SharedString,
    logical: f32,
    at: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    let key = (path.clone(), pixels(logical, window));
    let icons = cx.default_global::<AppIcons>();
    let Some(slot) = icons.held.get_mut(&key) else {
        return false;
    };
    icons.clock += 1;
    slot.used = icons.clock;
    let Some(image) = slot.image.clone() else {
        return false;
    };
    let drawn: Result<(), ()> = window
        .paint_image(at, at, Default::default(), image, 0, false)
        .map_err(|_| ());
    #[cfg(test)]
    let drawn = if FORCE_PAINT_ERR.with(std::cell::Cell::get) {
        Err(())
    } else {
        drawn
    };
    let ok = drawn.is_ok();
    #[cfg(test)]
    PAINTED.with(|painted| {
        if ok {
            if let Some(paths) = painted.borrow_mut().as_mut() {
                paths.push(path.to_string());
            }
        }
    });
    ok
}

/// The card uses the same held image and window fallback as its flyout.
pub(crate) fn mark(path: String, logical: f32, ink: gpui::Hsla) -> gpui::AnyElement {
    use gpui::{canvas, prelude::*, px};
    canvas(
        |_, _, _| (),
        move |at, _, window, cx| {
            if !paint(&path, logical, at, window, cx) {
                #[cfg(test)]
                FALLBACKS.with(|painted| {
                    if let Some(marks) = painted.borrow_mut().as_mut() {
                        marks.push((path.clone(), ink));
                    }
                });
                let (key, data) = super::glyphs::mark("app-window");
                super::element::paint_mark(key, data, at, ink, window, cx);
            }
        },
    )
    .size(px(logical))
    .flex_none()
    .into_any_element()
}

impl Shell {
    /// Only the open flyout's visible rows start icon work.
    pub(crate) fn load_app_icons(&mut self, window: &Window, cx: &mut Context<Self>) {
        let (wanted, logical) = visible(&self.menu.menu.borrow());
        load(wanted, logical, window, cx);
    }
}

/// Each host supplies only the icons its application viewport actually renders: a resolved file, or a bare Icon= name the backend index could not place, which takes the themed lookup v0.3.12's MenuRow.qml does.
pub(crate) fn load<T: 'static>(
    wanted: impl IntoIterator<Item = String>,
    logical: f32,
    window: &Window,
    cx: &mut Context<T>,
) {
    load_for(
        wanted,
        logical,
        Some((window.window_handle(), cx.entity_id())),
        window,
        cx,
    );
}

/// Starts off-thread icon rasterization for viewport rows and wakes `watcher` on the next frame when ready.
pub(crate) fn load_for<I, S>(
    wanted: I,
    logical: f32,
    watcher: Option<(AnyWindowHandle, EntityId)>,
    window: &Window,
    cx: &mut App,
) where
    I: IntoIterator<Item = S>,
    S: Into<SharedString>,
{
    let side = pixels(logical, window);
    let (size, scale) = (
        logical.round().max(1.) as u32,
        window.scale_factor().ceil().max(1.) as u32,
    );
    let mut keys = Vec::new();
    let mut protected = HashSet::new();
    for icon in wanted {
        let icon: SharedString = icon.into();
        if icon.is_empty() {
            continue;
        }
        let key = (icon, side);
        if protected.insert(key.clone()) {
            keys.push(key);
        }
    }
    ensure_close_listener(cx);
    let handle = window.window_handle();
    let needs_reset = cx
        .default_global::<AppIcons>()
        .begin_visible_frame(handle, &keys);
    if needs_reset {
        cx.defer(move |cx| {
            if let Some(entry) = cx
                .default_global::<AppIcons>()
                .visible_by_window
                .get_mut(&handle)
            {
                entry.active_frame = false;
            }
        });
    }
    if keys.is_empty() {
        return;
    }
    {
        let cache = cx.default_global::<AppIcons>();
        for key in &keys {
            if let Some(slot) = cache.held.get_mut(key) {
                cache.clock += 1;
                slot.used = cache.clock;
            }
        }
    }
    #[cfg(test)]
    let completion_gate = cx.default_global::<AppIcons>().completion_gate.clone();
    for key in keys {
        let cache = cx.default_global::<AppIcons>();
        let next = cache.request_protected(key.clone(), &protected);
        if let (Some(watcher), Some(watching)) = (
            watcher,
            cache
                .held
                .get_mut(&key)
                .and_then(|slot| slot.watching.as_mut()),
        ) {
            watching.insert(watcher);
        }
        let Some((request, evicted)) = next else {
            continue;
        };
        if let Some(image) = evicted.filter(|image| Arc::strong_count(image) == 1) {
            cx.defer(move |cx| cx.drop_image(image, None));
        }
        #[cfg(test)]
        let completion_gate = completion_gate.clone();
        let (name, renderer) = (key.0.to_string(), cx.svg_renderer());
        let work = cx.background_executor().spawn(async move {
            let path = Icons::session().resolve(&name, size, scale)?;
            // An SVG icon renders here; any other kind, an absolute Icon= path included, decodes in the preview worker.
            let vector = path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(flea::ui_logic_preview_core::pixels::is_vector_name);
            Some(quick_look_overlay::raster_run(
                &quick_look_overlay::RasterJob {
                    raster: vector.then(|| quick_look_overlay::raster_for_path(&path, renderer)),
                    path,
                    size: (side, side),
                    epoch: 0,
                    latest: Arc::new(AtomicU64::new(0)),
                },
            ))
        });
        cx.spawn(async move |cx| {
            let Some(quick_look_overlay::RasterOutcome::Raster(image)) = work.await else {
                cx.update(|cx| {
                    if let Some(slot) = cx
                        .default_global::<AppIcons>()
                        .held
                        .get_mut(&key)
                        .filter(|slot| slot.request == request)
                    {
                        slot.watching = None;
                    }
                });
                return;
            };
            #[cfg(test)]
            if let Some(gate) = completion_gate {
                let _ = gate.recv().await;
            }
            cx.update(|cx| {
                let icons = cx.default_global::<AppIcons>();
                if icons.complete(&key, request, image) {
                    let watching = icons
                        .held
                        .get_mut(&key)
                        .and_then(|slot| slot.watching.take())
                        .unwrap_or_default();
                    for (window, owner) in watching {
                        notify_icons(cx, window, owner);
                    }
                }
            });
        })
        .detach();
    }
}

#[cfg(test)]
#[path = "app_icons_cache_tests.rs"]
mod cache_tests;
