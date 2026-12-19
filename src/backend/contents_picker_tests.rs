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
