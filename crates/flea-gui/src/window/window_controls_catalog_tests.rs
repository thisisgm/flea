use super::drive::catalog;

#[test]
fn a_catalog_fixture_never_touches_a_folder_it_did_not_make() {
    const CHILD: &str = "FLEA_WINDOW_CATALOG_SENTINEL";
    if let Some(root) = std::env::var_os(CHILD) {
        let theirs =
            std::path::PathBuf::from(root).join(format!("flea-controls-{}-ar", std::process::id()));
        std::fs::create_dir(&theirs).unwrap();
        std::fs::write(theirs.join("keep"), "theirs").unwrap();
        catalog("ar");
        assert_eq!(
            std::fs::read_to_string(theirs.join("keep")).unwrap(),
            "theirs"
        );
        return;
    }
    let root = crate::window::user_keys_tests::scratch();
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .arg("--exact")
        .arg(
            concat!(
                module_path!(),
                "::a_catalog_fixture_never_touches_a_folder_it_did_not_make"
            )
            .trim_start_matches("flea_gui::"),
        )
        .env("TMPDIR", &root)
        .env(CHILD, &root)
        .output()
        .unwrap();
    crate::window::user_keys_tests::cleanup(&root);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && stdout.contains("1 passed"),
        "{stdout}"
    );
}
