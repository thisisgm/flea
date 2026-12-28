//! The picker's toplevel: its window options, and the caller's window as its parent through xdg-foreign.
use flea::ui_logic_picker_portal::Request;
use gpui::{
    px, size, App, SharedString, TitlebarOptions, Window, WindowBounds, WindowKind, WindowOptions,
};
#[cfg(unix)]
use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};
#[cfg(unix)]
use std::ffi::c_void;
#[cfg(unix)]
use wayland_client::{
    backend::{Backend, ObjectId},
    delegate_noop,
    globals::{registry_queue_init, GlobalListContents},
    protocol::{wl_registry::WlRegistry, wl_surface::WlSurface},
    Connection, Dispatch, EventQueue, Proxy, QueueHandle,
};
#[cfg(unix)]
use wayland_protocols::xdg::foreign::zv2::client::{
    zxdg_imported_v2::ZxdgImportedV2, zxdg_importer_v2::ZxdgImporterV2,
};

// Theme.space(640) times the dialog width ratio 9/8, and Theme.space(440), at the base text size.
const WIDTH: f32 = 720.;
const HEIGHT: f32 = 440.;

pub(super) fn options(req: &Request, title: SharedString, cx: &App) -> WindowOptions {
    WindowOptions {
        app_id: Some(super::launch::APP_ID.into()),
        window_bounds: Some(WindowBounds::centered(
            None,
            size(px(WIDTH), px(HEIGHT)),
            cx,
        )),
        titlebar: Some(TitlebarOptions {
            title: Some(title),
            ..Default::default()
        }),
        kind: kind(req),
        sustain_high_rate_presents: false,
        ..Default::default()
    }
}

// Modal means nothing without a parent, so a picker with none stays the plain window it always was.
fn kind(req: &Request) -> WindowKind {
    if req.modal && req.parent.is_some() {
        WindowKind::Dialog
    } else {
        WindowKind::Normal
    }
}

// Nothing here acts on an event: a caller that closes its window sends `destroyed`, and the picker stays open unparented.
#[cfg(unix)]
struct Events;

#[cfg(unix)]
impl Dispatch<WlRegistry, GlobalListContents> for Events {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: <WlRegistry as Proxy>::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
#[cfg(unix)]
delegate_noop!(Events: ZxdgImporterV2);
#[cfg(unix)]
delegate_noop!(Events: ignore ZxdgImportedV2);

// The compositor keeps the relation only while the import lives, so the picker holds this until it closes.
#[cfg(unix)]
pub(super) struct ForeignParent {
    imported: ZxdgImportedV2,
    queue: EventQueue<Events>,
}

#[cfg(unix)]
impl ForeignParent {
    // None on X11, in tests without a display, and on a compositor without xdg-foreign: the picker opens unparented.
    pub(super) fn attach(req: &Request, window: &Window) -> Option<Self> {
        let handle = req.parent.as_deref()?;
        let display = window.display_handle().ok()?.as_raw();
        let surface = HasWindowHandle::window_handle(window).ok()?.as_raw();
        let (RawDisplayHandle::Wayland(display), RawWindowHandle::Wayland(surface)) =
            (display, surface)
        else {
            return None;
        };
        // SAFETY: gpui keeps both alive past this window's root view, which owns the returned value.
        unsafe { Self::import(display.display.as_ptr(), surface.surface.as_ptr(), handle) }
    }

    // SAFETY: display must outlive the returned value, and surface must be a live xdg_toplevel's wl_surface on it.
    unsafe fn import(display: *mut c_void, surface: *mut c_void, handle: &str) -> Option<Self> {
        let backend = unsafe { Backend::from_foreign_display(display.cast()) };
        let connection = Connection::from_backend(backend);
        // One round trip on a queue of its own. The first frame waits for the configure sent before it, so this delays nothing.
        let (globals, queue) = registry_queue_init::<Events>(&connection).ok()?;
        let events = queue.handle();
        let importer: ZxdgImporterV2 = globals.bind(&events, 1..=1, ()).ok()?;
        let surface = unsafe { ObjectId::from_ptr(WlSurface::interface(), surface.cast()) }.ok()?;
        let surface = WlSurface::from_id(&connection, surface).ok()?;
        let imported = importer.import_toplevel(handle.to_owned(), &events, ());
        importer.destroy();
        imported.set_parent_of(&surface);
        connection.flush().ok()?;
        Some(Self { imported, queue })
    }
}

#[cfg(unix)]
impl Drop for ForeignParent {
    // The picker's surface is already destroyed, so this round trip returns once the compositor has unmapped it.
    // The portal answers when the process exits, so the caller has its focus back before it hears the reply.
    fn drop(&mut self) {
        self.imported.destroy();
        let _ = self.queue.roundtrip(&mut Events);
    }
}

#[cfg(not(unix))]
pub(super) struct ForeignParent;

#[cfg(not(unix))]
impl ForeignParent {
    pub(super) fn attach(_req: &Request, _window: &Window) -> Option<Self> {
        None
    }
}

#[cfg(test)]
#[path = "toplevel_tests.rs"]
mod tests;
