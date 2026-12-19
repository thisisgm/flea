use super::*;

#[test]
fn airdrop_folder_write_resolves_the_cli_for_a_fresh_profile() {
    let root = std::env::temp_dir().join(format!("flea-airdrop-profile-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    std::fs::write(root.join(".flea-test-sandbox"), "").unwrap();
    let config = root.join("folder");
    let exe = root.join("flea-airdrop");
    let script = format!(
        "#!/bin/sh\ncase \"$1\" in\n config) printf '%s' \"$4\" > '{}' ;;\n status) cat '{}' ;;\nesac\n",
        config.display(), config.display(),
    );
    flea::executable_file::write(&exe, script.as_bytes(), 0o755).unwrap();
    let folder = root.join("Selected Inbox");
    let args = vec![
        "config".into(),
        "set".into(),
        "--dir".into(),
        folder.to_str().unwrap().into(),
    ];
    assert!(!config.exists());
    let program = || {
        cli::resolve(Some(&root.join("flea-gui")), None)
            .map(|path| path.to_str().unwrap().to_string())
    };
    let written = futures_lite::future::block_on(capture_write(String::new(), args, program));
    assert!(matches!(written, Ok((0, _))));
    let reopened = capture(&cli::query_argv(&program().unwrap(), &["status"])).unwrap();
    assert_eq!(reopened, (0, folder.to_str().unwrap().into()));
    assert!(root.is_absolute() && root.join(".flea-test-sandbox").is_file());
    std::fs::remove_dir_all(root).unwrap();
}
