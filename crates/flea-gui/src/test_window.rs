//! A window request started from App, run to its end on the test executor.
use gpui::TestForegroundExecutorExt as _;
use gpui::{App, Task, TestAppContext};

/// Starts the opening task in App and blocks on the test executor until it resolves.
pub(crate) fn opened<R: 'static>(
    cx: &mut TestAppContext,
    open: impl FnOnce(&mut App) -> Task<R>,
) -> R {
    let task = cx.update(open);
    cx.foreground_executor().block_test(task)
}

/// A deterministic application with platform text shaping and an offscreen renderer.
pub(crate) fn headless() -> TestAppContext {
    TestAppContext::builder()
        .with_text_system(gpui_platform::current_text_system())
        .with_renderer_factory(gpui_platform::current_headless_renderer)
        .build()
}

pub(crate) fn open_headless<V: gpui::Render + 'static>(
    app: &TestAppContext,
    viewport: gpui::Size<gpui::Pixels>,
    build: impl FnOnce(&mut gpui::Window, &mut App) -> gpui::Entity<V>,
) -> gpui::Result<gpui::WindowHandle<V>> {
    app.application_handle().open_window(
        gpui::WindowOptions {
            window_bounds: Some(gpui::WindowBounds::Windowed(gpui::Bounds::new(
                gpui::Point::default(),
                viewport,
            ))),
            focus: false,
            show: false,
            ..Default::default()
        },
        build,
    )
}

pub(crate) fn capture(
    app: &mut TestAppContext,
    handle: gpui::AnyWindowHandle,
) -> gpui::Result<image::RgbaImage> {
    use gpui::AppContext as _;

    app.update_window(handle, |_, window, cx| {
        window
            .capture_screenshot(cx)
            .map(gpui::BgraImage::into_rgba)
    })?
}
