//! A PDF for real: the built flea-gui parses and draws it inside bubblewrap, and the window never maps a PDF library.
use super::child::run_child;
use super::g2_pv1_jail::sandbox::{capable, Dir};
use super::pdf_inputs::{pdf, Page, LETTER};
use flea_gui::g2::doc_preview::{pdf_jail::Document, poppler::Failure};
use flea_gui::g2::quick_look_overlay::jail::{self, art::Ask};
use std::path::PathBuf;
use std::time::{Duration, Instant};

pub const ASK: Ask = Ask {
    scale: 2.,
    pixels: 1024 * 1024,
    vector: false,
};

#[test]
fn a_pdf_is_read_in_the_worker_and_its_child_ends_with_the_document() {
    if !capable() {
        return;
    }
    run_child("g2_pv1_jail_pdf::worker_pdf_child", |_| {})
        .unwrap_or_else(|error| panic!("{error}"));
}

#[test]
#[ignore = "run in a process whose library mappings and children belong only to this test"]
fn worker_pdf_child() {
    jail::use_worker(PathBuf::from(env!("CARGO_BIN_EXE_flea-gui")));
    let dir = Dir::new();
    let path = dir.path("pages.pdf");
    let wide = Page {
        width: 400.,
        height: 200.,
        rotate: 0,
    };
    std::fs::write(&path, pdf(&[LETTER, wide])).unwrap();
    let broken = dir.path("broken.pdf");
    std::fs::write(&broken, b"%PDF-1.4\nthis is not a document\n").unwrap();
    assert_eq!(Document::open(&broken).err(), Some(Failure::Unreadable));
    settles_at(1, "the worker alone");

    let opening = Instant::now();
    let document = Document::open(&path).expect("the worker opens it");
    let opened = opening.elapsed();
    settles_at(2, "the worker and the document's child");
    assert_eq!(document.page_count(), 2);
    assert_eq!(document.page_size(1), Some((400., 200.)));
    let drawing = Instant::now();
    let page = document.render(1, 1600).expect("and draws it");
    println!(
        "opened in {opened:?}, a 1600 px page in {:?}",
        drawing.elapsed()
    );
    assert_eq!((page.width, page.height), (1600, 800));
    // The page fills its upper left quarter black and leaves the rest white paper.
    let at = |x: usize, y: usize| &page.bgra[(y * 1600 + x) * 4..][..4];
    assert_eq!(at(100, 100), [0, 0, 0, 255]);
    assert_eq!(at(1500, 700), [255; 4]);

    let killed = pids()
        .pop()
        .expect("the newest process is the document's child");
    signal(killed);
    settles_at(1, "the child is gone");
    assert!(
        document.render(0, 200).is_some(),
        "the next page gets a new child"
    );
    drop(document);
    settles_at(1, "a closed document leaves no child");
    let maps = std::fs::read_to_string("/proc/self/maps").unwrap();
    assert!(
        !maps.contains("libpoppler"),
        "the window parsed a PDF itself"
    );
}

// A Markdown document's pictures take the same worker, one child each, and come back inside the asked cap at their own size.
#[test]
fn a_documents_pictures_are_drawn_in_the_worker_inside_their_cap() {
    if !capable() {
        return;
    }
    jail::use_worker(PathBuf::from(env!("CARGO_BIN_EXE_flea-gui")));
    let dir = Dir::new();
    let photo = dir.path("photo.jpg");
    image::RgbImage::from_fn(2400, 1200, |x, y| image::Rgb([x as u8, y as u8, 40]))
        .save(&photo)
        .unwrap();
    let drawing = dir.path("drawing.svg");
    std::fs::write(
        &drawing,
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="30" height="18"><text y="12">Aa</text></svg>"#,
    )
    .unwrap();
    let drawn = |path: &PathBuf, vector: bool| {
        let file = std::fs::File::open(path).unwrap();
        let sent = jail::sent_here();
        let (image, natural) = jail::picture(&file, Ask { vector, ..ASK }).expect("it draws");
        assert_eq!(jail::sent_here() - sent, 1, "one job for the worker");
        let size = image.size(0);
        (i32::from(size.width), i32::from(size.height), natural)
    };
    assert_eq!(drawn(&photo, false), (1448, 724, (2400., 1200.)));
    assert_eq!(drawn(&drawing, true), (120, 72, (30., 18.)));
    std::fs::write(&photo, "no picture").unwrap();
    let file = std::fs::File::open(&photo).unwrap();
    assert!(jail::picture(&file, ASK).is_none());
}

fn signal(pid: u32) {
    let sent = std::process::Command::new("kill")
        .args(["-KILL", &pid.to_string()])
        .status();
    assert!(sent.is_ok_and(|status| status.success()));
}

// Waits for exactly `count` worker processes under this one.
fn settles_at(count: usize, what: &str) {
    let until = Instant::now() + Duration::from_secs(5);
    while pids().len() != count {
        assert!(Instant::now() < until, "{what}: {:?}", pids());
        std::thread::sleep(Duration::from_millis(5));
    }
}

// The preview worker and its children, oldest first: descendants of this process running the sandboxed binary.
fn pids() -> Vec<u32> {
    let me = std::process::id();
    let mut found: Vec<u32> = std::fs::read_dir("/proc")
        .unwrap()
        .filter_map(|entry| entry.ok()?.file_name().to_str()?.parse().ok())
        .filter(|pid| {
            std::fs::read(format!("/proc/{pid}/cmdline"))
                .is_ok_and(|line| line.starts_with(b"/flea-preview\0"))
        })
        .filter(|pid| std::iter::successors(Some(*pid), |at| parent(*at)).any(|at| at == me))
        .collect();
    found.sort_unstable();
    found
}

// Sample: "PPid:\t4711" in /proc/<pid>/status.
fn parent(pid: u32) -> Option<u32> {
    let status = std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    let line = status.lines().find_map(|line| line.strip_prefix("PPid:"))?;
    line.trim().parse().ok().filter(|pid| *pid > 0)
}
