use super::*;

#[test]
fn a_folder_that_is_not_utf8_survives_the_launch_and_a_new_window() {
    use std::os::unix::ffi::OsStrExt;
    let raw = Path::new(OsStr::from_bytes(b"/d\xff/f\xfe"));
    let text = flea::bytename::path_text;
    let mut args = Arguments {
        select: Some(text(Path::new(OsStr::from_bytes(b"f\xfe"))).into_owned()),
        ..Default::default()
    };
    args.absolutize(raw.parent().unwrap());
    assert_eq!(args.select.as_deref(), Some(&*text(raw)));
    assert_eq!(args.path.as_deref(), Some(&*text(raw.parent().unwrap())));
    let command = new_window_command(&text(raw));
    let sent: Vec<_> = command.get_args().collect();
    assert_eq!(
        sent,
        [OsStr::new("--gui"), OsStr::new("--"), raw.as_os_str()]
    );
}

#[test]
fn binary_override_then_bundled_sibling_then_path_lookup() -> std::io::Result<()> {
    let root = crate::g2::media_preview::TestRoot::new();
    let exe = root.0.join("flea-gui");
    let sibling = root.0.join("flea");
    std::fs::write(&exe, "")?;
    std::fs::write(&sibling, "")?;

    let resolve = |value| binary_for(Some(&exe), value);
    let manual = OsStr::new("/fixture/flea");
    assert_eq!(resolve(Some(manual)), Path::new(manual));
    assert_eq!(resolve(Some(OsStr::new(""))), sibling);
    assert_eq!(resolve(None), sibling);
    std::fs::remove_file(&sibling)?;
    std::fs::create_dir(&sibling)?;
    assert_eq!(resolve(None), Path::new("flea"));
    Ok(())
}

#[test]
fn fresh_state_opens_list_and_saved_words_survive() {
    assert_eq!(
        Settings::from_json(flea::uistate::from_file("{}")).view,
        View::List
    );
    for (word, want) in [
        ("list", View::List),
        ("grid", View::Grid),
        ("columns", View::Columns),
        ("dual", View::Dual),
    ] {
        let data = flea::jsondoc::parse(&format!(r#"{{"view":"{word}"}}"#)).unwrap();
        assert_eq!(Settings::from_json(data).view, want, "saved {word}");
    }
    assert_eq!(
        Settings::from_json(flea::jsondoc::parse(r#"{"view":"bogus"}"#).unwrap()).view,
        View::List
    );
    assert_eq!(
        Settings::from_json(flea::jsondoc::parse("{}").unwrap()).view,
        View::List
    );
}
