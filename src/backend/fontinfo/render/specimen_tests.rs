use super::*;
use crate::backend::fontinfo::sample::tests::font_with;
use crate::backend::testdir::TestDir;
use crate::json::{field_str, field_str_array};
use flea::ui_logic_doc_preview::font::{
    CODE_CELLS, FIRST_SHEET_FILES, MORE_EXAMPLES, SPECIMEN_LINES as NATIVE_SAMPLES,
};
use std::cell::Cell;
use std::sync::atomic::AtomicU64;

const ASK: &str = r##"{"c":"fontlook","id":831,"path":"/font.ttf","fg":"#102030","bg":"#010203","sizes":[22,15,12],"text":"A quick fox""##;
const INKS: &str = r##""inks":["#aa0000","#00bb00","#cccc00","#0000dd","#ee00ee","#00ffff"]"##;

fn parse(extra: &str) -> Ask {
    Ask::parse(&format!("{ASK}{extra}}}"))
}

#[test]
fn optional_fields_are_strict_and_existing_requests_keep_their_defaults() {
    let legacy = parse("");
    assert_eq!(legacy.id, 831);
    assert_eq!(legacy.check().unwrap().slot, Slot::Look);
    assert!(matches!(legacy.check().unwrap().specimen, Specimen::Legacy));

    let code = parse(&format!(r#","slot":"column","specimen":"code",{INKS}"#));
    let options = code.check().unwrap();
    assert_eq!(options.slot, Slot::Column);
    assert_eq!(
        options.specimen.inks_csv(),
        "#aa0000,#00bb00,#cccc00,#0000dd,#ee00ee,#00ffff"
    );
    let sheet = parse(&format!(r#","specimen":"sheet",{INKS}"#));
    assert_eq!(
        sheet.check().unwrap().specimen.inks_csv(),
        options.specimen.inks_csv()
    );

    for extra in [
        r#","slot":null"#,
        r#","slot":"preview""#,
        r#","specimen":"legacy""#,
        r#","specimen":false"#,
        r#","specimen":"sheet","inks":[]"#,
        r#","specimen":"sheet","inks":null"#,
        r#","specimen":"code""#,
        r#","specimen":"code","inks":"red""#,
        &format!(",{INKS}"),
        r##","specimen":"code","inks":["#111111","#222222","#333333","#444444","#555555",false]"##,
        r##","specimen":"code","inks":["#111111","#222222","#333333","#444444","#555555","#666666",null]"##,
    ] {
        let bad = parse(extra);
        assert_eq!(bad.id, 831);
        assert!(bad.check().is_err(), "{extra}");
    }
    for sizes in [
        "[22,null,15,12]",
        r#"[22,"15",12]"#,
        "[22,15,12.5]",
        "[22,15,401]",
    ] {
        let bad = Ask::parse(&format!("{}}}", ASK.replace("[22,15,12]", sizes)));
        assert!(bad.check().is_err(), "{sizes}");
    }
    let bad_id = Ask::parse(&format!("{}}}", ASK.replace("831", "831.5")));
    assert_eq!(bad_id.id, 0);
    assert!(bad_id.check().is_err());
}

#[test]
fn code_size_only_accepts_whole_physical_pixels_for_inked_requests() {
    for kind in ["sheet", "code"] {
        for px in [6, 400] {
            let ask = parse(&format!(r#","specimen":"{kind}",{INKS},"codeSize":{px}"#));
            assert_eq!(ask.check().unwrap().code_size, Some(px));
        }
        for px in ["5", "401", "22.0", "1e2", r#""20""#, "null", "true"] {
            let ask = parse(&format!(r#","specimen":"{kind}",{INKS},"codeSize":{px}"#));
            assert!(ask.check().is_err(), "{px}");
        }
    }
    for extra in [r#","codeSize":22"#, r#","specimen":"sheet","codeSize":22"#] {
        assert!(parse(extra).check().is_err(), "{extra}");
    }
}

fn turn() -> Turn {
    Turn::take(Box::leak(Box::new(AtomicU64::new(0))))
}

fn fixture(d: &TestDir, range: (u16, u16)) -> PathBuf {
    let path = d.join("fixture.ttf");
    fs::write(&path, font_with(&[range])).unwrap();
    path
}

fn reply(ask: &Ask, root: &Path, run: &mut Runner) -> String {
    let mime = Db::from_str("50:font/ttf:*.ttf\n");
    let aliases = Aliases::from_str("");
    answer(ask, &mime, &aliases, root, "magick", turn(), run)
}

fn write_png(path: &Path) {
    write_rows(path, 1);
}

fn write_rows(path: &Path, rows: usize) {
    let file = File::create(path).unwrap();
    let mut encoder = png::Encoder::new(file, 1, rows as u32);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .unwrap()
        .write_image_data(&vec![0; rows * 4])
        .unwrap();
}

#[test]
fn sheets_and_code_return_their_expected_batch_and_palette_key() {
    let d = TestDir::new("font-native");
    let root = d.join("cache");
    let path = fixture(&d, (0x20, 0x7e));
    let jobs = Cell::new(0);
    let mut draw = |args: &[String], _: &Path, work: &mut Work, input: Option<&File>| {
        assert!(input.is_some(), "native runner must hold its source");
        assert_eq!(args[1], "--font-specimen-worker");
        assert_eq!(&args[6..8], ["#102030", "22,15,12"]);
        assert_eq!(args[9], "A quick fox");
        let (count, code_starts) = match (args[4].as_str(), args[8].is_empty()) {
            ("sheet", true) => (NATIVE_SAMPLES, NATIVE_SAMPLES),
            ("sheet", false) => (FIRST_SHEET_FILES, NATIVE_SAMPLES),
            ("code", false) => (MORE_EXAMPLES, 0),
            _ => panic!("unexpected worker request: {args:?}"),
        };
        for i in 0..count {
            let path = work.dir.join(worker::OUTPUT_LEAF).join(format!("{i}.png"));
            write_rows(&path, if i >= code_starts { CODE_CELLS } else { 1 });
        }
        jobs.set(jobs.get() + 1);
        Ok(())
    };
    let mut first_files = Vec::new();
    let inks_changed = INKS.replace("#aa0000", "#ab0000");
    let requests = [
        (r#","specimen":"sheet""#.to_owned(), NATIVE_SAMPLES),
        (
            r#","specimen":"sheet","slot":"column""#.to_owned(),
            NATIVE_SAMPLES,
        ),
        (format!(r#","specimen":"sheet",{INKS}"#), FIRST_SHEET_FILES),
        (
            format!(r#","specimen":"sheet",{inks_changed}"#),
            FIRST_SHEET_FILES,
        ),
        (format!(r#","specimen":"code",{INKS}"#), MORE_EXAMPLES),
        (
            format!(r#","specimen":"code",{inks_changed}"#),
            MORE_EXAMPLES,
        ),
    ];
    for (extra, count) in &requests {
        let mut ask = parse(extra);
        ask.path.clone_from(&path);
        let line = reply(&ask, &root, &mut draw);
        assert_eq!(crate::json::field_usize(&line, "id"), Some(831));
        let files = field_str_array(&line, "files");
        assert_eq!(files.len(), *count, "{line}");
        assert!(files
            .iter()
            .enumerate()
            .all(|(i, file)| file.ends_with(&format!("/{i}.png"))));
        assert!(!first_files.contains(&files[0]), "{line}");
        first_files.push(files[0].clone());
        assert_eq!(
            line,
            reply(&ask, &root, &mut draw),
            "a cache hit uses the same reply"
        );
    }
    assert_eq!(jobs.get(), requests.len(), "hits never run the worker");
}

#[test]
fn a_sheet_falls_back_for_other_scripts_and_symbols_but_code_does_not() {
    let d = TestDir::new("font-native-fallback");
    let root = d.join("cache");
    let mut sheet = parse(&format!(r#","specimen":"sheet",{INKS},"codeSize":30"#));
    let mut code = parse(&format!(r#","specimen":"code",{INKS}"#));
    let jobs = Cell::new(0);
    for (range, expected) in [((0x400, 0x4ff), "Съешь"), ((0x2500, 0x257f), "─━")] {
        let path = fixture(&d, range);
        sheet.path.clone_from(&path);
        code.path = path;
        let mut draw = |args: &[String], _: &Path, work: &mut Work, input: Option<&File>| {
            assert!(input.is_some());
            assert_eq!(args[1], "--font-specimen-worker");
            assert_eq!(args[4], "sample");
            assert!(args[8].is_empty());
            assert!(args[9].starts_with(expected), "{args:?}");
            assert_eq!(args.len(), 10, "{args:?}");
            for i in 0..SAMPLES {
                write_png(&work.dir.join(worker::OUTPUT_LEAF).join(format!("{i}.png")));
            }
            jobs.set(jobs.get() + 1);
            Ok(())
        };
        let line = reply(&sheet, &root, &mut draw);
        assert_eq!(field_str_array(&line, "files").len(), SAMPLES, "{line}");
        assert_eq!(line, reply(&sheet, &root, &mut draw));
        let refusal = reply(&code, &root, &mut draw);
        assert!(field_str(&refusal, "err").is_some(), "{refusal}");
        assert!(field_str_array(&refusal, "files").is_empty());
    }
    assert_eq!(jobs.get(), 2);
}

#[test]
fn bitmap_only_ascii_faces_use_three_samples_but_embedded_strikes_do_not_hide_outlines() {
    let d = TestDir::new("font-native-strikes");
    let path = d.join("fixture.ttf");
    let ask = parse(r#","specimen":"sheet""#);
    for (tags, count) in [
        (&[b"CBDT", b"CBLC"][..], SAMPLES),
        (&[b"EBDT", b"EBLC"], SAMPLES),
        (&[b"sbix"], SAMPLES),
        (&[b"CBDT", b"CBLC", b"glyf"], NATIVE_SAMPLES),
        (&[b"sbix", b"CFF "], NATIVE_SAMPLES),
        (&[b"EBDT", b"EBLC", b"CFF2"], NATIVE_SAMPLES),
    ] {
        let mut font = font_with(&[(0x20, 0x7e)]);
        let cmap = font.split_off(28);
        font[4..6].copy_from_slice(&(1 + tags.len() as u16).to_be_bytes());
        font[20..24].copy_from_slice(&(28 + 16 * tags.len() as u32).to_be_bytes());
        for tag in tags {
            font.extend(*tag);
            font.extend([0; 8]);
            font.extend(1u32.to_be_bytes());
        }
        font.extend(cmap);
        fs::write(&path, font).unwrap();
        let (_, Drawing::Native { batch, .. }) = read_tables(&path, &ask, false, None).unwrap()
        else {
            panic!("expected native rendering");
        };
        assert_eq!(batch.count(), count);
    }
}

#[test]
fn oversized_sheets_keep_three_labels_without_loading_the_face_in_the_worker() {
    let d = TestDir::new("font-native-oversized");
    let root = d.join("cache");
    let path = fixture(&d, (0x20, 0x7e));
    File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_len(COPY_LIMIT + 1)
        .unwrap();
    let mut sheet = parse(&format!(r#","specimen":"sheet",{INKS},"codeSize":30"#));
    sheet.path = path.clone();
    let line = reply(&sheet, &root, &mut |args, _, work, input| {
        assert!(input.is_none());
        assert_eq!(args[0], "magick");
        for i in 0..SAMPLES {
            write_png(&work.dir.join(format!("{i}.png")));
        }
        Ok(())
    });
    assert_eq!(field_str_array(&line, "files").len(), SAMPLES);
    let mut no_job =
        |_: &[String], _: &Path, _: &mut Work, _: Option<&File>| panic!("unexpected render");
    assert_eq!(reply(&sheet, &root, &mut no_job), line);
    let mut code = parse(&format!(r#","specimen":"code",{INKS}"#));
    code.path = path;
    let refusal = reply(&code, &root, &mut no_job);
    assert!(field_str(&refusal, "err").is_some_and(|msg| msg.contains("too large")));
}

#[test]
fn a_short_batch_never_publishes_a_partial_sheet_or_code_set() {
    let d = TestDir::new("font-native-partial");
    let root = d.join("cache");
    let path = fixture(&d, (0x20, 0x7e));
    for (kind, missing, rows) in [
        ("sheet", NATIVE_SAMPLES, 1),
        ("code", MORE_EXAMPLES - 1, CODE_CELLS),
    ] {
        let mut ask = parse(&format!(r#","specimen":"{kind}",{INKS}"#));
        ask.path.clone_from(&path);
        let line = reply(&ask, &root, &mut |_, _, work, _| {
            for i in 0..missing {
                write_rows(
                    &work.dir.join(worker::OUTPUT_LEAF).join(format!("{i}.png")),
                    rows,
                );
            }
            Ok(())
        });
        assert!(field_str(&line, "err").is_some_and(|err| err.contains("complete specimen")));
        assert!(field_str_array(&line, "files").is_empty());
        assert_eq!(fs::read_dir(&root).unwrap().count(), 0);
    }
}

#[test]
fn an_in_place_edit_during_native_render_never_publishes_the_batch() {
    let d = TestDir::new("font-native-changed");
    let root = d.join("cache");
    let mut ask = parse(r#","specimen":"sheet""#);
    ask.path = fixture(&d, (0x20, 0x7e));
    let original = fs::read(&ask.path).unwrap();
    let rejected = reply(&ask, &root, &mut |_, source, work, input| {
        let before = input.unwrap().metadata().unwrap();
        let mut changed = original.clone();
        changed[0] ^= 1;
        fs::write(source, changed).unwrap();
        File::open(source)
            .unwrap()
            .set_modified(before.modified().unwrap() + std::time::Duration::from_secs(60))
            .unwrap();
        let after = input.unwrap().metadata().unwrap();
        assert_eq!(before.ino(), after.ino());
        assert_eq!(before.len(), after.len());
        for i in 0..NATIVE_SAMPLES {
            write_png(&work.dir.join(worker::OUTPUT_LEAF).join(format!("{i}.png")));
        }
        Ok(())
    });
    assert_eq!(field_str(&rejected, "err").as_deref(), Some(CHANGED_FONT));
    assert!(field_str_array(&rejected, "files").is_empty());
    assert_eq!(fs::read_dir(&root).unwrap().count(), 0);
}

#[test]
fn cached_facts_refuse_a_same_size_replacement() {
    let d = TestDir::new("font-cached-replaced");
    let path = fixture(&d, (0x20, 0x7e));
    let old = fs::metadata(&path).unwrap();
    assert!(read_cached_facts(&path, &old).is_ok());

    let replacement = d.join("replacement.ttf");
    fs::copy(&path, &replacement).unwrap();
    File::open(&replacement)
        .unwrap()
        .set_modified(old.modified().unwrap())
        .unwrap();
    fs::rename(replacement, &path).unwrap();
    let current = fs::metadata(&path).unwrap();
    assert_eq!(current.len(), old.len());
    assert_eq!(current.modified().unwrap(), old.modified().unwrap());
    assert_ne!(current.ino(), old.ino());
    assert_eq!(read_cached_facts(&path, &old), Err(CHANGED_FONT.to_owned()));
}
