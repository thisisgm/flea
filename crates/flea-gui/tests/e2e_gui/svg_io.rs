//! Compressed SVG and bounded, nonblocking reads.
use super::*;

#[gpui::test]
fn an_unfed_fifo_named_svg_is_refused_without_blocking(cx: &mut TestAppContext) {
    if !super::require_sandbox() {
        return;
    }
    let _watchdog = watchdog(100);
    let root = sandbox("unfed-fifo");
    let path = root.join("pipe.svg");
    mkfifo(&path);
    let (mut cx, look) = host(cx, ql_svg());
    cx.update(|window, cx| {
        look.update(cx, |look, cx| {
            look.close(cx);
            look.open(at(&path), true, cx);
        });
        window.draw(cx);
    });
    wait_for_selector(&mut cx, "pv1-recipe");
    assert!(
        raster_of(&cx, &look).is_none(),
        "no raster lands for the refused FIFO"
    );
    assert!(
        !gpui_loaded(&mut cx, &path),
        "an unfed FIFO named .svg was handed to img(path)"
    );
    // The job slot clears with the refusal: a later SVG in the same window still draws.
    look.update(&mut cx, |look, cx| {
        look.close(cx);
        look.open(ql_svg(), true, cx);
    });
    let landed = wait_for_raster(&mut cx, &look, None);
    assert!(
        in_atlas(&mut cx, &landed),
        "a later SVG draws after the refused FIFO"
    );
    free_sandbox(&root);
}

#[gpui::test]
fn the_parse_reads_no_file_past_the_byte_bound(cx: &mut TestAppContext) {
    if !super::require_sandbox() {
        return;
    }
    let _watchdog = watchdog(120);
    let root = sandbox("feed");
    let feed = root.join("feed");
    mkfifo(&feed);
    let svg = root.join("ref.svg");
    let text = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" xmlns:xlink=\"http://www.w3.org/1999/xlink\" width=\"800\" height=\"600\"><rect width=\"800\" height=\"600\" fill=\"#3366cc\"/><image x=\"0\" y=\"0\" width=\"800\" height=\"600\" xlink:href=\"{}\"/></svg>",
        feed.display()
    );
    std::fs::write(&svg, &text).expect("a referring fixture");
    let svg_len = text.len();
    let fed = Arc::new(AtomicUsize::new(0));
    let done = Arc::new(AtomicBool::new(false));
    // The writer offers 64 MiB; a write returns only once the reader took the bytes.
    let writer = {
        let (fed, done, feed) = (fed.clone(), done.clone(), feed.clone());
        std::thread::spawn(move || {
            use std::io::Write;
            if let Ok(mut pipe) = std::fs::OpenOptions::new().write(true).open(&feed) {
                let chunk = vec![0u8; 1 << 20];
                for _ in 0..64 {
                    if pipe.write_all(&chunk).is_err() {
                        break;
                    }
                    fed.fetch_add(chunk.len(), Ordering::SeqCst);
                }
            }
            done.store(true, Ordering::SeqCst);
        })
    };
    let (mut cx, look) = host(cx, ql_svg());
    let first = look.read_with(&cx, |look, _| look.svg_raster().map(|i| i.id.0));
    cx.update(|window, cx| {
        look.update(cx, |look, cx| {
            look.close(cx);
            look.open(at(&svg), true, cx);
        });
        window.draw(cx);
    });
    let start = Instant::now();
    let landed = loop {
        cx.run_until_parked();
        let current = look.read_with(&cx, |look, _| look.svg_raster());
        if current
            .as_ref()
            .is_some_and(|image| Some(image.id.0) != first)
        {
            break current;
        }
        if start.elapsed() > Duration::from_secs(30) {
            break current;
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    // The parse returns at once past the FIFO href, so a fresh raster lands in seconds.
    let landed = landed.expect("a fresh raster lands within a few seconds");
    assert!(
        in_atlas(&mut cx, &landed),
        "the fresh raster is in the atlas"
    );
    if !done.load(Ordering::SeqCst) {
        // The writer still waits in open, so a nonblocking reader pairs with it and drops at once.
        for _ in 0..50 {
            if done.load(Ordering::SeqCst) {
                break;
            }
            drop(
                std::fs::OpenOptions::new()
                    .read(true)
                    .custom_flags(flea::oflags::O_NONBLOCK)
                    .open(&feed),
            );
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    writer.join().expect("the feed writer ends");
    let taken = fed.load(Ordering::SeqCst);
    eprintln!(
        "feed probe: svg file {svg_len} bytes; the parse took {taken} bytes; bound {MAX_SVG_BYTES}"
    );
    free_sandbox(&root);
    assert!(
        taken as u64 <= MAX_SVG_BYTES,
        "a {svg_len}-byte SVG made the parse read {taken} bytes from a file it names"
    );
}

#[gpui::test]
fn an_svgz_inflates_and_draws_its_picture(cx: &mut TestAppContext) {
    if !super::require_sandbox() {
        return;
    }
    let _watchdog = watchdog(100);
    let root = sandbox("svgz");
    let path = root.join("mark.svgz");
    let out = std::fs::File::create(&path).expect("a svgz fixture");
    assert!(
        std::process::Command::new("gzip")
            .arg("-c")
            .arg("-n")
            .arg("--")
            .arg(repo("docs/images/glyphs.svg"))
            .stdout(out)
            .status()
            .expect("gzip runs")
            .success(),
        "gzip compresses the fixture"
    );
    let (mut cx, look) = host(cx, ql_svg());
    cx.update(|window, cx| {
        look.update(cx, |look, cx| {
            look.close(cx);
            look.open(at(&path), true, cx);
        });
        window.draw(cx);
    });
    let landed = wait_for_raster(&mut cx, &look, None);
    assert!(in_atlas(&mut cx, &landed), "the inflated vector draws");
    assert!(
        !gpui_loaded(&mut cx, &path),
        "a .svgz, a vector, was handed to img(path)"
    );
    assert!(
        cx.debug_bounds("pv1-picture").is_some(),
        "the inflated vector draws its picture slot"
    );
    free_sandbox(&root);
}

#[gpui::test]
fn an_oversize_svgz_shows_the_too_large_card_and_loads_no_file(cx: &mut TestAppContext) {
    let _watchdog = watchdog(100);
    let root = sandbox("svgz-over");
    let plain = root.join("over.svg");
    std::fs::write(&plain, oversize_svg()).expect("an oversize fixture");
    let path = root.join("over.svgz");
    let out = std::fs::File::create(&path).expect("a svgz fixture");
    assert!(
        std::process::Command::new("gzip")
            .arg("-c")
            .arg("-n")
            .arg("--")
            .arg(&plain)
            .stdout(out)
            .status()
            .expect("gzip runs")
            .success(),
        "gzip compresses the oversize fixture"
    );
    let (mut cx, look) = host(cx, ql_svg());
    let calls = Arc::new(AtomicUsize::new(0));
    let heard = calls.clone();
    cx.update(|window, cx| {
        look.update(cx, |look, cx| {
            look.set_svg_raster(Arc::new(move |_bytes, _size| {
                heard.fetch_add(1, Ordering::SeqCst);
                Err("the inflate bound should refuse the file first".into())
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
        "the inflate bound refused the file before the rasterizer"
    );
    assert!(
        cx.debug_bounds("pv1-bar").is_none(),
        "the too-large card has no unreadable error bar"
    );
    assert!(
        !gpui_loaded(&mut cx, &path),
        "a refused svgz was handed to img(path)"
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
fn a_svgz_bomb_is_refused_without_inflating_it_whole(cx: &mut TestAppContext) {
    // 3 GiB of zeros compress below the file bound to reach inflation; the take refuses in milliseconds, so the suite's one-second UI bound catches whole inflation.
    let _watchdog = watchdog(300);
    let root = sandbox("svgz-bomb");
    let path = root.join("bomb.svgz");
    {
        use std::io::Write;
        // One 1 MiB zero block flushed to a byte boundary repeats 3072 times to form a valid 3 GiB RFC 1952 gzip member under MAX_SVG_BYTES.
        let zeros = vec![0u8; 1 << 20];
        let mut comp = flate2::Compress::new(flate2::Compression::best(), false);
        let mut chunk = Vec::with_capacity(2048);
        comp.compress_vec(&zeros, &mut chunk, flate2::FlushCompress::Sync)
            .expect("zeros compress");
        assert_eq!(comp.total_in(), zeros.len() as u64);
        let mut out =
            std::io::BufWriter::new(std::fs::File::create(&path).expect("a bomb fixture"));
        out.write_all(&[0x1f, 0x8b, 0x08, 0x00, 0, 0, 0, 0, 0x02, 0xff])
            .expect("gzip header");
        for _ in 0..3072 {
            out.write_all(&chunk).expect("bomb chunk");
        }
        // Final empty fixed-Huffman block (BFINAL=1, BTYPE=01, EOB=0) + RFC 1952 trailer (CRC32 + ISIZE for 3 GiB zeros).
        out.write_all(&[0x03, 0x00]).expect("final deflate block");
        let crc: u32 = 0x480b_be37;
        let isize_mod: u32 = (3072u64 << 20) as u32;
        out.write_all(&crc.to_le_bytes()).expect("gzip crc");
        out.write_all(&isize_mod.to_le_bytes()).expect("gzip isize");
        out.flush().expect("a finished bomb");
    }
    let compressed = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    eprintln!("bomb: {compressed} compressed bytes inflate past the {MAX_SVG_BYTES}-byte bound");
    assert!(
        compressed < MAX_SVG_BYTES,
        "the bomb stays under the file bound so the open reaches the inflate"
    );
    let (mut cx, look) = host(cx, ql_svg());
    let calls = Arc::new(AtomicUsize::new(0));
    let heard = calls.clone();
    let start = Instant::now();
    cx.update(|window, cx| {
        look.update(cx, |look, cx| {
            look.set_svg_raster(Arc::new(move |_bytes, _size| {
                heard.fetch_add(1, Ordering::SeqCst);
                Err("the inflate bound should refuse the bomb first".into())
            }));
            look.close(cx);
            look.open(at(&path), true, cx);
        });
        window.draw(cx);
    });
    wait_for_selector(&mut cx, "pv1-recipe");
    assert!(
        start.elapsed() < Duration::from_secs(5),
        "the bomb was refused in {:?}, not inflated whole",
        start.elapsed()
    );
    assert_eq!(
        calls.load(Ordering::SeqCst),
        0,
        "the inflate bound refused the bomb before the rasterizer"
    );
    assert!(
        !gpui_loaded(&mut cx, &path),
        "a refused bomb was handed to img(path)"
    );
    assert!(
        raster_of(&cx, &look).is_none(),
        "no raster lands for the refused bomb"
    );
    free_sandbox(&root);
}
