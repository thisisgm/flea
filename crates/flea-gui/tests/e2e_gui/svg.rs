//! #336's SVG raster guarantees: bounded, off the UI thread, tile-freeing, never a vector to img(path).
use super::svg_sandbox::require_sandbox;
use super::svg_watchdog::watchdog;
use flea::ui_logic_preview_core::{kinds::State, pixels::MAX_SVG_BYTES, rect::Shape};
use flea_gui::g2::quick_look_overlay::{Body, QuickLook, Subject};
use gpui::{
    div, point, prelude::*, px, size, Context, Entity, Modifiers, Render, TestAppContext,
    VisualTestContext, Window,
};
use std::{
    os::unix::fs::OpenOptionsExt,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};

#[path = "svg_font_worker.rs"]
mod font_worker;
#[path = "svg_io.rs"]
mod io;
#[path = "svg_raster.rs"]
mod raster;
#[path = "svg_support.rs"]
mod support;
use support::*;

fn repo(path: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(path)
}

fn ql_svg() -> Subject {
    Subject {
        hidden: false,
        name: "mark.svg".into(),
        icon: "image-x-generic".into(),
        mode: 0o100644,
        state: State::Image,
        shape: Shape {
            kind: State::Image,
            known: true,
            w: 800.,
            h: 600.,
            orient: 1,
        },
        body: Body::Image {
            path: repo("docs/images/glyphs.svg"),
            w: 800.,
            h: 600.,
        },
    }
}

struct Root(Entity<QuickLook>);

impl Render for Root {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().relative().child(self.0.clone())
    }
}

fn use_preview_worker() {
    flea_gui::g2::quick_look_overlay::jail::use_worker(PathBuf::from(env!(
        "CARGO_BIN_EXE_flea-gui"
    )));
}

fn host(cx: &mut TestAppContext, subject: Subject) -> (VisualTestContext, Entity<QuickLook>) {
    use_preview_worker();
    let (root, mut cx) = cx.add_window_view(|_, cx| {
        Root(cx.new(|_| QuickLook::new(Arc::new(crate::test_catalogs::english()))))
    });
    cx.simulate_resize(size(px(1100.), px(700.)));
    cx.simulate_mouse_move(point(px(-1.), px(-1.)), None, Modifiers::none());
    let look = root.read_with(&cx, |root, _| root.0.clone());
    look.update(&mut cx, |look, cx| look.open(subject, true, cx));
    cx.run_until_parked();
    cx.advance_clock(Duration::from_millis(180));
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx);
    });
    cx.run_until_parked();
    (cx, look)
}

#[gpui::test]
fn a_pending_svg_is_never_handed_to_img_path(cx: &mut TestAppContext) {
    if !require_sandbox() {
        return;
    }
    let path = repo("docs/images/glyphs.svg");
    let (mut cx, look) = host(cx, ql_svg());
    let prior = wait_for_raster(&mut cx, &look, None);
    // A slow raster keeps the next open pending while the first frame draws.
    look.update(&mut cx, |look, cx| {
        let slow = prior.clone();
        look.set_svg_raster(Arc::new(move |_bytes, _size| {
            std::thread::sleep(Duration::from_millis(300));
            Ok(slow.clone())
        }));
        look.close(cx);
        look.open(ql_svg(), true, cx);
    });
    cx.update(|window, cx| {
        window.draw(cx);
    });
    assert!(
        !gpui_loaded(&mut cx, &path),
        "a pending SVG was handed to img(path)"
    );
    let _ = wait_for_raster(&mut cx, &look, None);
    assert!(
        !gpui_loaded(&mut cx, &path),
        "a drawn SVG raster was also handed to img(path)"
    );
}

#[gpui::test]
fn a_refused_svg_shows_the_too_large_card_and_loads_no_file(cx: &mut TestAppContext) {
    let root = sandbox("refused");
    let path = root.join("over.svg");
    std::fs::write(&path, oversize_svg()).expect("an oversize fixture");
    let (mut cx, look) = host(cx, ql_svg());
    let calls = Arc::new(AtomicUsize::new(0));
    let heard = calls.clone();
    cx.update(|window, cx| {
        look.update(cx, |look, cx| {
            look.set_svg_raster(Arc::new(move |_bytes, _size| {
                heard.fetch_add(1, Ordering::SeqCst);
                Err("the byte bound should refuse the file first".into())
            }));
            look.close(cx);
            look.open(at(&path), true, cx);
        });
        window.draw(cx);
    });
    wait_for_selector(&mut cx, "pv1-recipe");
    assert_eq!(
        calls.load(Ordering::SeqCst),
        0,
        "the byte bound refused the file before the rasterizer"
    );
    assert!(
        cx.debug_bounds("pv1-bar").is_none(),
        "the too-large card has no unreadable error bar"
    );
    assert!(
        !gpui_loaded(&mut cx, &path),
        "a refused SVG was handed to img(path)"
    );
    assert!(
        raster_of(&cx, &look).is_none(),
        "no raster lands for the refused file"
    );
    assert!(
        cx.debug_bounds("pv1-picture").is_none(),
        "a refused file draws no picture"
    );
    free_sandbox(&root);
}

#[gpui::test]
fn a_failed_svg_shows_the_unreadable_card_and_loads_no_file(cx: &mut TestAppContext) {
    if !require_sandbox() {
        return;
    }
    let path = repo("docs/images/glyphs.svg");
    let (mut cx, look) = host(cx, ql_svg());
    let _ = wait_for_raster(&mut cx, &look, None);
    look.update(&mut cx, |look, cx| {
        look.set_svg_raster(Arc::new(|_bytes, _size| Err("a parse that fails".into())));
        look.close(cx);
        look.open(ql_svg(), true, cx);
    });
    cx.update(|window, cx| {
        window.draw(cx);
    });
    wait_for_selector(&mut cx, "pv1-recipe");
    assert!(
        cx.debug_bounds("pv1-bar").is_some(),
        "the unreadable card keeps its error bar"
    );
    assert!(
        !gpui_loaded(&mut cx, &path),
        "a failed SVG was handed to img(path)"
    );
    assert!(
        raster_of(&cx, &look).is_none(),
        "a failed raster leaves no image"
    );
    assert!(
        cx.debug_bounds("pv1-picture").is_none(),
        "a failed raster draws no picture"
    );
}

#[gpui::test]
fn an_oversize_svg_never_reaches_the_rasterizer(cx: &mut TestAppContext) {
    // A sparse file over the byte bound: it takes no bytes on disk, and the bound refuses it before any read.
    let root = sandbox("oversize");
    let path = root.join("g2-pv1-oversize.svg");
    std::fs::File::create(&path)
        .and_then(|file| file.set_len(MAX_SVG_BYTES + 1))
        .expect("a sparse oversize fixture");
    let (mut cx, look) = host(cx, ql_svg());
    let calls = Arc::new(AtomicUsize::new(0));
    let heard = calls.clone();
    cx.update(|window, cx| {
        look.update(cx, |look, cx| {
            look.set_svg_raster(Arc::new(move |_bytes, _size| {
                heard.fetch_add(1, Ordering::SeqCst);
                Err("the byte bound should refuse the file first".into())
            }));
            look.close(cx);
            look.open(at(&path), true, cx);
        });
        window.draw(cx);
    });
    while cx.scheduler().tick_background_only() {}
    cx.run_until_parked();
    assert_eq!(
        calls.load(Ordering::SeqCst),
        0,
        "the byte bound refused the file before the rasterizer"
    );
    assert!(
        raster_of(&cx, &look).is_none(),
        "no raster lands for the refused file"
    );
    assert!(
        !gpui_loaded(&mut cx, &path),
        "an oversize SVG was handed to img(path)"
    );
    free_sandbox(&root);
}

#[gpui::test]
fn a_fifo_named_svg_never_reaches_the_rasterizer(cx: &mut TestAppContext) {
    let _watchdog = watchdog(100);
    let root = sandbox("fifo");
    let path = root.join("pipe.svg");
    mkfifo(&path);
    let feed = path.clone();
    // Stat refuses the FIFO before any open, so the writer's nonblocking open fails at once.
    let writer = std::thread::spawn(move || {
        use std::io::Write;
        let Ok(mut pipe) = std::fs::OpenOptions::new()
            .write(true)
            .custom_flags(flea::oflags::O_NONBLOCK)
            .open(&feed)
        else {
            return;
        };
        let chunk = vec![b' '; 1 << 20];
        for _ in 0..5 {
            if pipe.write_all(&chunk).is_err() {
                break;
            }
        }
    });
    let (mut cx, look) = host(cx, ql_svg());
    let bytes = Arc::new(AtomicUsize::new(0));
    let heard = bytes.clone();
    cx.update(|window, cx| {
        look.update(cx, |look, cx| {
            look.set_svg_raster(Arc::new(move |data, _size| {
                heard.store(data.len(), Ordering::SeqCst);
                Err("a FIFO is never a picture".into())
            }));
            look.close(cx);
            look.open(at(&path), true, cx);
        });
        window.draw(cx);
    });
    while cx.scheduler().tick_background_only() {}
    cx.run_until_parked();
    writer.join().expect("the FIFO writer ends");
    wait_for_selector(&mut cx, "pv1-recipe");
    assert_eq!(
        bytes.load(Ordering::SeqCst),
        0,
        "a FIFO named .svg reached the rasterizer with bytes, not the byte bound"
    );
    assert!(
        !gpui_loaded(&mut cx, &path),
        "a FIFO named .svg was handed to img(path)"
    );
    free_sandbox(&root);
}
