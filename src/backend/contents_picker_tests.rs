use super::*;

#[test]
fn contents_picker_glob_keeps_exact_non_utf8_name() {
    if crate::backend::sandboxprobe::skipped() {
        return;
    }
    let mut f = Fixture::new();
    let name = std::ffi::OsString::from_vec(b"raw-\xff.txt".to_vec());
    std::fs::write(f.root.join(&name), "needle\n").unwrap();
    std::fs::write(f.root.join("excluded.md"), "needle\n").unwrap();
    f.request(&format!(
        r#"{{"c":"searchcontents","path":"{}","query":"needle","gen":1,"pickerGlobs":["*.txt"]}}"#,
        escape(&f.root.to_string_lossy())
    ));
    f.finish();
    assert_eq!(f.st.listing.len(), 1);
    let exact = flea::bytename::name_text(b"raw-\xff.txt");
    assert_eq!(f.st.listing.name(0), exact);
    let hit = &f.st.contents.held.as_ref().unwrap().matches[0];
    assert_eq!(hit.path_bytes, b"raw-\xff.txt");
    assert!(hit.operable);
}

#[test]
fn contents_picker_folders_settles_without_reading_the_scope() {
    let mut f = Fixture::new();
    let missing = f.root.join("missing");
    f.request(&format!(
        r#"{{"c":"searchcontents","path":"{}","query":"needle","gen":1,"pickerDirectories":true}}"#,
        escape(&missing.to_string_lossy())
    ));
    f.finish();
    assert_eq!(f.st.listing.len(), 0);
    let snapshot = f.st.contents.held.as_ref().unwrap();
    assert_eq!(snapshot.scanned, 0);
    assert!(!snapshot.partial);
}

#[test]
fn paths_resolves_all_windows_and_skips_nonoperable_contents_hits() {
    use flea::ui_logic_file_search::ContentsMatch;

    let mut f = Fixture::new();
    f.st.base = f.root.clone();
    let ask = crate::backend::contents::Ask::parse(
        r#"{"path":"/unused","query":"needle","gen":1,"count":2}"#,
    )
    .unwrap();
    let matches = (0..6)
        .map(|row| {
            let path = format!("hit{row}.txt");
            f.st.listing.push_search_entry(&path, false, false);
            ContentsMatch {
                row,
                path_bytes: path.as_bytes().to_vec(),
                path,
                line_no: 1,
                line: "needle".into(),
                operable: row != 1 && row != 4,
            }
        })
        .collect();
    f.st.contents.held = Some(crate::backend::contents::Snapshot {
        ask,
        matches,
        rule_hidden: Default::default(),
        scanned: 6,
        dev: 0,
        root_inode: None,
        writable: true,
        ms: 0.,
        partial: false,
    });

    for start in [0, 2, 4] {
        let stamp = f.st.generation;
        f.request(&format!(r#"{{"c":"window","start":{start},"count":2}}"#));
        f.request(&format!(
            r#"{{"c":"paths","rows":[0,1,2,3,4,5],"listing":{stamp}}}"#
        ));
        let output = f.text();
        let paths = crate::json::field_str_array(output.lines().last().unwrap(), "paths");
        let expected = [0, 2, 3, 5].map(|row| {
            f.root
                .join(format!("hit{row}.txt"))
                .to_str()
                .unwrap()
                .to_owned()
        });
        assert_eq!(paths, expected);
    }
}
