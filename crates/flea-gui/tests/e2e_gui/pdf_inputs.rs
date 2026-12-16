//! Real PDF inputs exercise the refusal path and raster bounds.
use super::g2_pv1_jail::sandbox::Dir;
use flea_gui::g2::doc_preview::poppler::{raster_size, Document, Failure, MAX_EDGE, MAX_PIXELS};
use std::time::{Duration, Instant};

use std::fmt::Write as _;

#[derive(Clone, Copy)]
pub struct Page {
    pub width: f64,
    pub height: f64,
    pub rotate: u32,
}

pub const LETTER: Page = Page {
    width: 612.,
    height: 792.,
    rotate: 0,
};
/// A document of these pages, with a cross reference table whose offsets are exact.
pub fn pdf(pages: &[Page]) -> Vec<u8> {
    let mut out = String::from("%PDF-1.4\n");
    let mut offsets = Vec::new();
    let count = pages.len();
    let kids: Vec<String> = (0..count).map(|i| format!("{} 0 R", 3 + 2 * i)).collect();
    let mut object = |out: &mut String, body: String| {
        offsets.push(out.len());
        let _ = write!(out, "{} 0 obj\n{}\nendobj\n", offsets.len(), body);
    };
    object(&mut out, "<< /Type /Catalog /Pages 2 0 R >>".into());
    object(
        &mut out,
        format!(
            "<< /Type /Pages /Kids [{}] /Count {} >>",
            kids.join(" "),
            count
        ),
    );
    for (i, page) in pages.iter().enumerate() {
        let (w, h) = (page.width, page.height);
        object(
            &mut out,
            format!(
                "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {w} {h}] /Rotate {} /Contents {} 0 R /Resources << >> >>",
                page.rotate,
                4 + 2 * i
            ),
        );
        let stream = format!("0 g 0 {} {} {} re f", h / 2., w / 2., h / 2.);
        object(
            &mut out,
            format!(
                "<< /Length {} >>\nstream\n{}\nendstream",
                stream.len(),
                stream
            ),
        );
    }
    let xref = out.len();
    let _ = write!(out, "xref\n0 {}\n0000000000 65535 f \n", offsets.len() + 1);
    for offset in &offsets {
        let _ = writeln!(out, "{offset:010} 00000 n ");
    }
    let _ = write!(
        out,
        "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{}\n%%EOF\n",
        offsets.len() + 1,
        xref
    );
    out.into_bytes()
}

#[test]
fn pv2_unreadable_files_are_refused_before_poppler() {
    let root = Dir::new();
    let root = root.path(".");
    let broken = root.join("broken.pdf");
    std::fs::write(&broken, b"%PDF-1.4\nthis is not a document\n").unwrap();
    assert_eq!(
        Document::open(&broken).err(),
        Some(Failure::Unreadable),
        "a malformed document is unreadable"
    );
    assert_eq!(
        Document::open(&root.join("missing.pdf")).err(),
        Some(Failure::Unreadable),
        "a missing file is unreadable"
    );
    assert_eq!(
        Document::open(&root).err(),
        Some(Failure::Unreadable),
        "a directory is unreadable"
    );
    let fifo = root.join("pipe.pdf");
    let made = std::process::Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .unwrap();
    assert!(made.success());
    let started = Instant::now();
    assert_eq!(
        Document::open(&fifo).err(),
        Some(Failure::Unreadable),
        "a fifo is refused"
    );
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "and refusing it never waits for a writer"
    );
    let link = root.join("link.pdf");
    let target = root.join("target.pdf");
    std::fs::write(&target, pdf(&[LETTER])).unwrap();
    std::os::unix::fs::symlink(target, &link).unwrap();
    assert_eq!(
        Document::open(&link).map(|d| d.page_count()).ok(),
        Some(1),
        "a link opens its target, as Quick Look shows it"
    );
}

#[test]
fn pv2_raster_size_holds_inside_its_caps() {
    assert_eq!(
        raster_size((612., 792.), 612),
        Some((612, 792)),
        "a page at its own width"
    );
    assert_eq!(raster_size((0., 792.), 612), None, "a page with no width");
    assert_eq!(raster_size((612., 792.), 0), None, "no width asked");
    let (w, h) = raster_size((612., 792.), 100_000).unwrap();
    assert!(
        w <= MAX_EDGE && h <= MAX_EDGE,
        "no edge past the cap: {w}x{h}"
    );
    assert!(
        u64::from(w) * u64::from(h) <= MAX_PIXELS + 2 * u64::from(MAX_EDGE),
        "no raster past the pixel cap: {w}x{h}"
    );
    let (w, h) = raster_size((10., 20000.), 400).unwrap();
    assert!(
        h <= MAX_EDGE && w >= 1,
        "a tall strip is held by its height: {w}x{h}"
    );
}
