use super::*;
use flea::inflate::crc32;

fn push_u16(b: &mut Vec<u8>, v: u16) { b.extend_from_slice(&v.to_le_bytes()); }
fn push_u32(b: &mut Vec<u8>, v: u32) { b.extend_from_slice(&v.to_le_bytes()); }

fn make_zip_raw(members: &[(&str, &[u8], u32, u32, u16)]) -> Vec<u8> {
    let (mut bytes, mut central) = (Vec::new(), Vec::new());
    for &(name, payload, expanded, crc, method) in members {
        let (offset, packed, name_len) =
            (bytes.len() as u32, payload.len() as u32, name.len() as u16);
        bytes.extend_from_slice(b"PK\x03\x04\x14\0\0\0");
        push_u16(&mut bytes, method);
        bytes.extend_from_slice(&[0; 4]);
        for v in [crc, packed, expanded] { push_u32(&mut bytes, v); }
        for v in [name_len, 0] { push_u16(&mut bytes, v); }
        bytes.extend_from_slice(name.as_bytes());
        bytes.extend_from_slice(payload);

        central.extend_from_slice(b"PK\x01\x02\x14\0\x14\0\0\0");
        push_u16(&mut central, method);
        central.extend_from_slice(&[0; 4]);
        for v in [crc, packed, expanded] { push_u32(&mut central, v); }
        for v in [name_len, 0, 0, 0, 0] { push_u16(&mut central, v); }
        for v in [0, offset] { push_u32(&mut central, v); }
        central.extend_from_slice(name.as_bytes());
    }
    let (start, size, count) = (bytes.len() as u32, central.len() as u32, members.len() as u16);
    bytes.extend_from_slice(&central);
    bytes.extend_from_slice(b"PK\x05\x06\0\0\0\0");
    for v in [count, count] { push_u16(&mut bytes, v); }
    for v in [size, start] { push_u32(&mut bytes, v); }
    push_u16(&mut bytes, 0);
    bytes
}

// Build a minimal ZIP archive (stored or raw-deflate stored-block).
fn make_zip(members: &[(&str, &[u8], bool)]) -> Vec<u8> {
    let payloads: Vec<Vec<u8>> = members
        .iter()
        .map(|&(_, data, deflate)| {
            if deflate {
                let len = u16::try_from(data.len()).expect("test member fits one deflate block");
                [&[1], len.to_le_bytes().as_slice(), &(!len).to_le_bytes(), data].concat()
            } else {
                data.to_vec()
            }
        })
        .collect();
    let raw: Vec<(&str, &[u8], u32, u32, u16)> = members
        .iter()
        .zip(&payloads)
        .map(|(&(name, data, deflate), payload)| {
            (name, payload.as_slice(), data.len() as u32, crc32(data), if deflate { 8 } else { 0 })
        })
        .collect();
    make_zip_raw(&raw)
}

// Pack N non-final empty fixed-Huffman blocks (010 + 0000000) before one final stored block.
fn empty_fixed_blocks_member(count: usize, payload: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(count * 10 / 8 + payload.len() + 8);
    let mut bit = 0usize;
    let mut push_bit = |v: u8| {
        if bit.is_multiple_of(8) { bytes.push(0); }
        if v != 0 { bytes[bit / 8] |= 1 << (bit % 8); }
        bit += 1;
    };
    for _ in 0..count {
        for b in [0, 1, 0, 0, 0, 0, 0, 0, 0, 0] { push_bit(b); }
    }
    for b in [1, 0, 0] { push_bit(b); }
    for _ in 0..(8 - (count * 10 + 3) % 8) % 8 { push_bit(0); }
    let len = u16::try_from(payload.len()).unwrap();
    bytes.extend_from_slice(&len.to_le_bytes());
    bytes.extend_from_slice(&(!len).to_le_bytes());
    bytes.extend_from_slice(payload);
    bytes
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;").replace('>', "&gt;").replace('\'', "&apos;")
}

fn xlsx_bytes(sheets: &[(&str, Option<&str>)], deflate: bool) -> Vec<u8> {
    let mut tags = String::new();
    for (i, (name, state)) in sheets.iter().enumerate() {
        let st = state.map_or(String::new(), |v| format!(" state=\"{v}\""));
        tags.push_str(&format!(
            "<sheet name=\"{}\" sheetId=\"{}\" r:id=\"rId{}\"{st}/>",
            xml_escape(name), i + 1, i + 1
        ));
    }
    let wb = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><workbook xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><sheets>{tags}</sheets></workbook>"
    );
    make_zip(&[("xl/workbook.xml", wb.as_bytes(), deflate)])
}

fn ods_bytes(sheets: &[&str], deflate: bool) -> Vec<u8> {
    let mut tables = String::new();
    for name in sheets {
        // Include a nested table inside a draw frame to ensure only top-level sheets are read.
        tables.push_str(&format!(
            "<table:table table:name=\"{}\" table:style-name=\"ta1\"><table:table-row><table:table-cell><draw:frame><table:table table:name=\"Nested\"/></draw:frame></table:table-cell></table:table-row></table:table>",
            xml_escape(name)
        ));
    }
    let content = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?><office:document-content><office:automatic-styles/><office:body><office:spreadsheet>{tables}</office:spreadsheet></office:body></office:document-content>"
    );
    make_zip(&[
        ("mimetype", b"application/vnd.oasis.opendocument.spreadsheet", false),
        ("content.xml", content.as_bytes(), deflate),
    ])
}

// Deterministic stand-in using the real sheet_build and runner seams, counting converter runs.
fn mock_sheets_rig(d: &TestDir, exported: Vec<String>) -> (Rig, Arc<AtomicUsize>) {
    let runs = Arc::new(AtomicUsize::new(0));
    let seen = Arc::clone(&runs);
    let runner: Runner = Box::new(move |argv, input, _, _| {
        let out_pos = argv.iter().position(|a| a == "--outdir").expect("outdir flag");
        let out = PathBuf::from(&argv[out_pos + 1]);
        std::fs::create_dir_all(&out).unwrap();
        let filter_pos = argv.iter().position(|a| a == "--convert-to").expect("convert-to flag");
        let sheet: i32 = argv[filter_pos + 1].rsplit(',').next().unwrap().parse().unwrap();
        let stem = input.file_stem().unwrap().to_string_lossy();
        if sheet == -1 {
            // Write in reverse order so directory iteration never matches workbook order by luck.
            for (i, name) in exported.iter().enumerate().rev() {
                std::fs::write(
                    out.join(format!("{stem}-{name}.csv")),
                    format!("Sheet,{name}\nrow,{}\n", i + 1),
                )
                .unwrap();
            }
        } else {
            let name = &exported[usize::try_from(sheet - 1).unwrap()];
            std::fs::write(
                out.join(format!("{stem}-{name}.csv")),
                format!("Sheet,{name}\nrow,{sheet}\n"),
            )
            .unwrap();
        }
        Ok(())
    });
    let mut r = rig_in(d, MAKE_PDF, CONVERT_TIMEOUT, runner);
    Arc::get_mut(&mut r.svc).unwrap().sheet_build = Box::new(move |prog, input, out, sheet| {
        seen.fetch_add(1, Ordering::SeqCst);
        sheets_argv(prog, input, out, sheet)
    });
    (r, runs)
}

#[test]
fn xlsx_and_ods_order_sheets_in_a_single_converter_run() {
    let d = TestDir::new("officesheets-xml-single-run");
    let names = vec!["Zeta".into(), "Alpha".into(), "Mid".into(), "Beta".into()];
    let (r, runs) = mock_sheets_rig(&d, names.clone());
    let xlsx = d.join("budget.xlsx");
    let sheets = [("Zeta", None), ("Alpha", Some("hidden")), ("Mid", Some("veryHidden")), ("Beta", None)];
    std::fs::write(&xlsx, xlsx_bytes(&sheets, true)).unwrap();
    assert_eq!(r.ask_sheets(1, &xlsx), converting_line_of(true, 1));
    let (got_names, got_paths) = sheets_of(&r.end().1);
    assert_eq!(got_names, names);
    assert_eq!(runs.load(Ordering::SeqCst), 1, "xlsx must not spawn per-sheet order runs");
    let bodies: Vec<String> = got_paths.iter().map(|p| std::fs::read_to_string(p).unwrap()).collect();
    assert_eq!(
        bodies,
        ["Sheet,Zeta\nrow,1\n", "Sheet,Alpha\nrow,2\n", "Sheet,Mid\nrow,3\n", "Sheet,Beta\nrow,4\n"]
    );

    let ods = d.join("budget.ods");
    std::fs::write(&ods, ods_bytes(&["Zeta", "Alpha", "Mid", "Beta"], true)).unwrap();
    assert_eq!(r.ask_sheets(2, &ods), converting_line_of(true, 2));
    assert_eq!(sheets_of(&r.end().1).0, names);
    assert_eq!(runs.load(Ordering::SeqCst), 2, "ods must also take one run total");
}

#[test]
fn large_xlsx_over_cap_orders_first_24_in_one_run() {
    let d = TestDir::new("officesheets-xml-cap");
    let names: Vec<String> = (1..=30).map(|i| format!("Tab_{:02}", 31 - i)).collect();
    let pairs: Vec<(&str, Option<&str>)> = names.iter().map(|s| (s.as_str(), None)).collect();
    let (r, runs) = mock_sheets_rig(&d, names.clone());
    let xlsx = d.join("thirty.xlsx");
    std::fs::write(&xlsx, xlsx_bytes(&pairs, true)).unwrap();
    r.ask_sheets(1, &xlsx);
    assert_eq!(sheets_of(&r.end().1).0, names[..crate::backend::officepdf::sheets::MAX_SHEETS]);
    assert_eq!(runs.load(Ordering::SeqCst), 1, "30-sheet xlsx takes one run");
}

#[test]
fn tricky_valid_names_and_entities_keep_single_run_order() {
    let d = TestDir::new("officesheets-xml-tricky");
    let names: Vec<String> = [
        "with space", "quo\"te", "amp&ers", "café", "日本語", "-dash", "tricky", "a'b",
        "50% Off", "100%", "a<b>c",
    ]
    .into_iter()
    .map(String::from)
    .collect();
    let (r, runs) = mock_sheets_rig(&d, names.clone());
    // Use prefixed OOXML tags and numeric character references to verify namespace & entity handling.
    let wb = concat!(
        "\u{feff}<?xml version=\"1.0\" encoding=\"UTF-8\"?>",
        "<!-- comment --><x:workbook xmlns:x=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\">",
        "<x:sheets>",
        "<x:sheet name=\"with space\"/>",
        "<x:sheet name='quo\"te'/>",
        "<x:sheet name=\"amp&amp;ers\"/>",
        "<x:sheet name=\"caf&#xE9;\"/>",
        "<x:sheet name=\"&#x65E5;&#26412;&#x8a9e;\"/>",
        "<x:sheet name=\"-dash\"/>",
        "<x:sheet name=\"tricky\"/>",
        "<x:sheet name=\"a&apos;b\"/>",
        "<x:sheet name=\"50% Off\"/>",
        "<x:sheet name=\"100%\"/>",
        "<x:sheet name=\"a&lt;b&gt;c\"/>",
        "</x:sheets></x:workbook>"
    );
    let xlsx = d.join("tricky.xlsx");
    std::fs::write(&xlsx, make_zip(&[("xl/workbook.xml", wb.as_bytes(), true)])).unwrap();
    r.ask_sheets(1, &xlsx);
    assert_eq!(sheets_of(&r.end().1).0, names);
    assert_eq!(runs.load(Ordering::SeqCst), 1);
}

#[test]
fn altered_duplicate_legacy_and_unsafe_workbooks_fall_back_to_loop() {
    let d = TestDir::new("officesheets-xml-fallback");
    let cases: [(&str, Vec<u8>, &[&str], usize); 4] = [
        ("slash.xlsx", xlsx_bytes(&[("Zeta", None), ("a/b", None), ("Alpha", None)], false), &["Zeta", "Sheet2", "Alpha"], 3),
        ("pct.xlsx", xlsx_bytes(&[("Zeta", None), ("a%20b", None), ("Alpha", None)], false), &["Zeta", "a b", "Alpha"], 3),
        ("dup.xlsx", xlsx_bytes(&[("Dup", None), ("Dup", None)], false), &["Dup", "Dup_2"], 2),
        ("legacy.xls", b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1legacy".to_vec(), &["Three", "One", "Two"], 3),
    ];
    for (file, bytes, exp, want_runs) in cases {
        let exported: Vec<String> = exp.iter().map(|s| (*s).into()).collect();
        let (r, runs) = mock_sheets_rig(&d, exported.clone());
        let p = d.join(file);
        std::fs::write(&p, bytes).unwrap();
        r.ask_sheets(1, &p);
        assert_eq!(sheets_of(&r.end().1).0, exported, "{file} order");
        assert_eq!(runs.load(Ordering::SeqCst), want_runs, "{file} fallback runs");
    }
}

#[test]
fn hostile_or_malformed_archives_return_none_without_hanging() {
    let d = TestDir::new("officesheets-xml-hostile");
    let good_wb = b"<workbook><sheets><sheet name=\"A\"/><sheet name=\"B\"/></sheets></workbook>";
    let good_ods = b"<office:document-content><office:body><office:spreadsheet><table:table table:name=\"A\"/><table:table table:name=\"B\"/></office:spreadsheet></office:body></office:document-content>";
    let cases: [(&str, Vec<u8>); 6] = [
        ("polyglot.xlsx", make_zip(&[("xl/workbook.xml", good_wb, false), ("content.xml", good_ods, false)])),
        ("dup_member.xlsx", make_zip(&[("xl/workbook.xml", good_wb, false), ("xl/workbook.xml", good_wb, false)])),
        ("enc.ods", make_zip(&[("encrypted-package", b"x", false), ("content.xml", good_ods, false)])),
        ("doctype.xlsx", make_zip(&[("xl/workbook.xml", b"<!DOCTYPE x><workbook><sheets><sheet name=\"A\"/></sheets></workbook>", false)])),
        ("latin1.xlsx", make_zip(&[("xl/workbook.xml", b"<?xml version=\"1.0\" encoding=\"ISO-8859-1\"?><workbook><sheets><sheet name=\"A\"/></sheets></workbook>", false)])),
        ("truncated.xlsx", make_zip(&[("xl/workbook.xml", b"<workbook><sheets><sheet name=\"A\"/>", false)])),
    ];
    for (name, bytes) in cases {
        let p = d.join(name);
        std::fs::write(&p, bytes).unwrap();
        assert_eq!(
            crate::backend::officepdf::sheets::order::read_sheet_names_local(&p),
            None,
            "{name} must be refused"
        );
    }
    let fifo = d.join("pipe.xlsx");
    mkfifo(&fifo);
    assert_eq!(
        within("read_sheet_names_fifo", move || {
            crate::backend::officepdf::sheets::order::read_sheet_names_local(&fifo)
        }),
        None,
        "a fifo must be refused without blocking"
    );
}

#[test]
fn empty_deflate_blocks_workbook_falls_back_cleanly() {
    let d = TestDir::new("officesheets-xml-empty-blocks");
    let xml = b"<workbook><sheets><sheet name=\"Zeta\"/><sheet name=\"Alpha\"/></sheets></workbook>";
    let deflated = empty_fixed_blocks_member(10_000, xml);
    let zip = make_zip_raw(&[("xl/workbook.xml", &deflated, xml.len() as u32, crc32(xml), 8)]);
    let xlsx = d.join("empty_blocks.xlsx");
    std::fs::write(&xlsx, zip).unwrap();
    assert_eq!(
        crate::backend::officepdf::sheets::order::read_sheet_names_local(&xlsx),
        None,
        "excessive empty deflate blocks must be refused by block count"
    );
    let expected = vec!["Zeta".into(), "Alpha".into()];
    let (r, runs) = mock_sheets_rig(&d, expected.clone());
    r.ask_sheets(1, &xlsx);
    assert_eq!(sheets_of(&r.end().1).0, expected);
    assert_eq!(runs.load(Ordering::SeqCst), 2, "must fall back to per-sheet runs");
}

#[test]
fn xml_depth_sheet_count_and_size_caps_are_enforced() {
    let d = TestDir::new("officesheets-xml-caps");
    let read = crate::backend::officepdf::sheets::order::read_sheet_names_local;

    let nested = |n: usize| {
        let xml = format!(
            "<workbook>{}{}<sheets><sheet name=\"A\"/></sheets></workbook>",
            "<g>".repeat(n),
            "</g>".repeat(n)
        );
        make_zip(&[("xl/workbook.xml", xml.as_bytes(), false)])
    };
    let (ok_depth, over_depth) = (d.join("depth_ok.xlsx"), d.join("depth_over.xlsx"));
    std::fs::write(&ok_depth, nested(127)).unwrap();
    std::fs::write(&over_depth, nested(128)).unwrap();
    assert_eq!(read(&ok_depth), Some(vec!["A".into()]));
    assert_eq!(read(&over_depth), None);

    let many_sheets = |n: usize| {
        let mut tags = String::with_capacity(n * 24);
        for i in 0..n {
            tags.push_str(&format!("<sheet name=\"S{i}\"/>"));
        }
        let xml = format!("<workbook><sheets>{tags}</sheets></workbook>");
        make_zip(&[("xl/workbook.xml", xml.as_bytes(), false)])
    };
    let (ok_sheets, over_sheets) = (d.join("sheets_ok.xlsx"), d.join("sheets_over.xlsx"));
    std::fs::write(&ok_sheets, many_sheets(4_096)).unwrap();
    std::fs::write(&over_sheets, many_sheets(4_097)).unwrap();
    assert_eq!(read(&ok_sheets).map(|v| v.len()), Some(4_096));
    assert_eq!(read(&over_sheets), None);

    let base = "<workbook><sheets><sheet name=\"A\"/></sheets></workbook>";
    let cap = 2 * 1024 * 1024;
    let padded = |size: usize| {
        let mut xml = Vec::with_capacity(size);
        xml.extend_from_slice(base.as_bytes());
        xml.resize(size, b' ');
        make_zip(&[("xl/workbook.xml", &xml, false)])
    };
    let (ok_size, over_size) = (d.join("size_ok.xlsx"), d.join("size_over.xlsx"));
    std::fs::write(&ok_size, padded(cap)).unwrap();
    std::fs::write(&over_size, padded(cap + 1)).unwrap();
    assert_eq!(read(&ok_size), Some(vec!["A".into()]));
    assert_eq!(read(&over_size), None);
}
