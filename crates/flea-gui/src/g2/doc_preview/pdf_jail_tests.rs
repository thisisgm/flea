//! Every page crosses the worker's wire here too: the child loop runs on a thread, over the same socket and sealed memory.
use super::*;
use crate::g2::doc_preview::poppler;
use crate::g2::quick_look_overlay::jail::worker::sealed_memfd;
use image::Delay;
use std::io::Write;
use std::os::fd::AsRawFd;
use std::path::PathBuf;

// Two pages, a line of text over a black band, then a band alone; no cross reference table, which Poppler rebuilds.
const PAGES: &str = "%PDF-1.4
1 0 obj
<< /Type /Catalog /Pages 2 0 R >>
endobj
2 0 obj
<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>
endobj
3 0 obj
<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100] /Contents 5 0 R /Resources << /Font << /F 7 0 R >> >> >>
endobj
4 0 obj
<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 300] /Contents 6 0 R /Resources << >> >>
endobj
5 0 obj
<< /Length 62 >>
stream
0 g 0 0 200 20 re f BT /F 12 Tf 20 50 Td (Alpha beta) Tj ET   
endstream
endobj
6 0 obj
<< /Length 20 >>
stream
0 g 0 150 100 50 re f
endstream
endobj
7 0 obj
<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>
endobj
trailer
<< /Size 8 /Root 1 0 R >>
%%EOF
";

fn held(bytes: &[u8]) -> (File, PathBuf) {
    let file = sealed_memfd(|memfd| memfd.write_all(bytes).ok()).unwrap();
    let path = PathBuf::from(format!("/proc/self/fd/{}", file.as_raw_fd()));
    (file, path)
}

fn text(found: ExtractedText) -> (String, usize) {
    match found {
        ExtractedText::Text(page) => (page.text, page.boxes.len()),
        _ => panic!("the page has text"),
    }
}

#[test]
fn a_jailed_document_answers_what_poppler_answers() {
    poppler::available().expect("Poppler is required for this proof");
    let (_file, path) = held(PAGES.as_bytes());
    let (jailed, direct) = (
        Document::open(&path).unwrap(),
        poppler::Document::open(&path).unwrap(),
    );
    assert_eq!((jailed.page_count(), direct.page_count()), (2, 2));
    for page in 0..2 {
        assert_eq!(jailed.page_size(page), direct.page_size(page));
        for width in [64, 333] {
            let (a, b) = (
                jailed.render(page, width).unwrap(),
                direct.render(page, width).unwrap(),
            );
            assert_eq!((a.width, a.height), (b.width, b.height));
            assert!(
                a.bgra == b.bgra,
                "page {page} at {width} is the same picture"
            );
            assert!(a.bgra.contains(&0), "and not a blank one");
        }
    }
    assert_eq!(text(jailed.page_text(0)), text(direct.page_text(0)));
    assert_eq!(text(jailed.page_text(0)).0, "Alpha beta");
    assert!(matches!(jailed.page_text(1), ExtractedText::Empty));
    assert!(jailed.page_size(2).is_none() && jailed.render(2, 64).is_none());
    assert!(matches!(jailed.page_text(2), ExtractedText::Failed));
}

#[test]
fn a_child_that_died_is_replaced_by_the_next_question() {
    let (_file, path) = held(PAGES.as_bytes());
    let document = Document::open(&path).unwrap();
    document.hang_up();
    assert!(
        document.render(1, 50).is_some(),
        "a new child draws the page"
    );
    document.hang_up();
    assert_eq!(text(document.page_text(0)).0, "Alpha beta");
}

#[test]
fn a_file_that_is_no_document_or_no_file_is_refused() {
    let (_file, path) = held(b"%PDF-1.4\nnot a document\n");
    assert_eq!(Document::open(&path).err(), Some(Failure::Unreadable));
    assert_eq!(
        Document::open(Path::new("/dev/zero")).err(),
        Some(Failure::Unreadable)
    );
}

// The window trusts nothing about an answer: not its size, not its seals.
#[test]
fn a_page_of_another_size_or_unsealed_is_refused() {
    let pixels = [7; 4 * 6];
    let view = |size| wire::View {
        size,
        delay: Delay::from_numer_denom_ms(0, 1),
        bytes: &pixels,
    };
    let answer = |frames: &[wire::View]| {
        let layout = wire::layout(frames).unwrap();
        OwnedFd::from(
            sealed_memfd(|memfd| {
                memfd.write_all(&layout).ok()?;
                wire::write_pixels(memfd, frames, layout.len() as u64)
            })
            .unwrap(),
        )
    };
    let good = answer(&[view((3, 2))]);
    assert_eq!(read_page(&good, (3, 2)).unwrap().bgra, pixels);
    assert!(
        read_page(&good, (6, 2)).is_none(),
        "a smaller page than asked"
    );
    assert!(
        read_page(&good, (2, 2)).is_none(),
        "a larger page than asked"
    );
    assert!(read_page(&good, (MAX_EDGE + 1, 2)).is_none());
    assert!(read_page(&answer(&[view((3, 2)), view((3, 2))]), (3, 2)).is_none());
    let open = std::env::temp_dir().join(format!("flea-pdf-unsealed-{}", std::process::id()));
    std::fs::write(&open, wire::layout(&[view((3, 2))]).unwrap()).unwrap();
    let unsealed = OwnedFd::from(File::open(&open).unwrap());
    std::fs::remove_file(&open).unwrap();
    assert!(read_page(&unsealed, (3, 2)).is_none());
}
