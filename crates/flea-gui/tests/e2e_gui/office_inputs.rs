//! Verify the mounted office view refuses fake containers and never blocks on a FIFO.
use super::g2_pv1_jail::sandbox::Dir;
use flea::ui_logic_doc_preview::office::State;
use flea_gui::g2::doc_preview::csv::{CodeHost, TableFace, TablePalette};
use flea_gui::g2::doc_preview::office::{OfficeHost, OfficeView};
use flea_gui::g2::doc_preview::{Metrics, Palette};
use gpui::{font, px, size, TestAppContext, WindowHandle};
use std::{
    cell::RefCell,
    os::unix::fs::OpenOptionsExt,
    process::Command,
    rc::Rc,
    time::{Duration, Instant},
};

const METRICS: Metrics = Metrics {
    gap: 9.,
    margin: 28.,
    row_height: 28.,
};

fn face() -> TableFace {
    TableFace {
        font: font("JetBrains Mono"),
        caption: px(12.),
        line: 16.,
        row_padding_x: 14.,
        hairline: 1.,
    }
}

fn table_palette() -> TablePalette {
    TablePalette {
        foreground: flea_gui::palette::Theme::default().foreground,
        bright: flea_gui::palette::Theme::default().foreground_bright,
        muted: flea_gui::palette::Theme::default().muted,
    }
}

fn palette() -> Palette {
    Palette {
        background: flea_gui::palette::Theme::default().background,
    }
}

/// The lines every request sent, shared with the test.
type Sent = Rc<RefCell<Vec<String>>>;

struct Engine(Sent);

impl CodeHost for Engine {
    fn code(&self, line: &dyn Fn(u64) -> String) -> u64 {
        let token = self.0.borrow().len() as u64 + 1;
        self.0.borrow_mut().push(line(token));
        token
    }
}

struct Backend(Sent);

impl OfficeHost for Backend {
    fn office(&self, path: &str, sheets: bool) -> u64 {
        let id = self.0.borrow().len() as u64 + 1;
        self.0
            .borrow_mut()
            .push(flea::ui_logic_doc_preview::office::request_line(
                id, path, sheets,
            ));
        id
    }
}

fn draw<V: 'static>(cx: &mut TestAppContext, view: WindowHandle<V>) {
    view.update(cx, |_, window, _| window.refresh()).unwrap();
    cx.run_until_parked();
}

// The PDF view's render thread is real, so its wakes come from outside the deterministic scheduler.
fn office(cx: &mut TestAppContext, look: bool) -> (WindowHandle<OfficeView>, Sent, Sent) {
    cx.executor().allow_parking();
    let (asked, code): (Sent, Sent) = (Rc::default(), Rc::default());
    let (backend, engine) = (Backend(Rc::clone(&asked)), Engine(Rc::clone(&code)));
    let view = cx.open_window(size(px(902.), px(625.)), move |_, cx| {
        let mut view = OfficeView::new(look, palette(), METRICS, face(), table_palette(), cx);
        view.set_host(Box::new(backend), Box::new(engine), cx);
        view
    });
    (view, asked, code)
}

fn open(cx: &mut TestAppContext, view: WindowHandle<OfficeView>, path: &str) {
    view.update(cx, |v, window, cx| v.set_path(path, window, cx))
        .unwrap();
    draw(cx, view);
}

fn reply(cx: &mut TestAppContext, view: WindowHandle<OfficeView>, line: &str) -> bool {
    let taken = view
        .update(cx, |v, window, cx| v.reply(line, window, cx))
        .unwrap();
    draw(cx, view);
    taken
}

fn state(cx: &mut TestAppContext, view: WindowHandle<OfficeView>) -> State {
    view.update(cx, |v, _, _| v.office.state.clone()).unwrap()
}

// The backend times out on a fifo named report.odt; the view's sniff must never wait for a writer.
#[gpui::test]
fn pv2_fix1_sniff_never_waits_on_a_fifo(cx: &mut TestAppContext) {
    let root = Dir::new();
    let fifo = root.path("report.odt");
    assert!(Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .unwrap()
        .success());
    let (view, _, _) = office(cx, true);
    open(cx, view, fifo.to_str().unwrap());
    // A writer 3 s later is the only thing that ends a blocked open; O_NONBLOCK so it never waits itself.
    let writer = {
        let fifo = fifo.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(3));
            let _ = std::fs::OpenOptions::new()
                .write(true)
                .custom_flags(0o4000)
                .open(&fifo);
        })
    };
    let t = Instant::now();
    reply(
        cx,
        view,
        r#"{"t":"officepdf","id":1,"state":"failed","err":"the conversion took longer than 60 seconds"}"#,
    );
    let waited = t.elapsed();
    writer.join().unwrap();
    println!("FIX1 fifo: the failed reply and its sniff returned after {waited:?}");
    assert!(
        waited < Duration::from_secs(1),
        "the sniff blocked on the fifo for {waited:?}"
    );
    assert_eq!(
        state(cx, view),
        State::Failed(flea::ui_logic_doc_preview::office::Reason::TimedOut(60))
    );
}

#[gpui::test]
fn pv2_office_a_fake_container_falls_to_unsupported_before_any_conversion(cx: &mut TestAppContext) {
    let root = Dir::new();
    let fake = root.path("letter.odt");
    std::fs::write(&fake, b"PK not really an office document").unwrap();
    let (view, asked, _) = office(cx, true);
    open(cx, view, fake.to_str().unwrap());
    draw(cx, view);
    assert!(
        asked.borrow().is_empty(),
        "no conversion is asked for a fake container: {:?}",
        asked.borrow()
    );
    let failure = view
        .update(cx, |v, _, _| v.failure(&crate::test_catalogs::english()))
        .unwrap()
        .expect("the fake file draws the unsupported card");
    assert_eq!(
        (failure.sentence.as_str(), failure.glyph, failure.error_tone),
        ("This file cannot be previewed.", "file", false)
    );
    assert_eq!(failure.open_with.as_deref(), Some("Open With\u{2026}"));
}
