use super::*;
use std::ffi::CString;
use std::os::unix::fs::symlink;

#[test]
fn reading_a_fifo_fails_without_waiting_for_a_writer() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("airdrop.toml");
    let name = CString::new(path.as_os_str().as_encoded_bytes()).unwrap();
    // SAFETY: name is a NUL-terminated path in the private test directory.
    assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
    assert!(read_doc(&path).unwrap_err().to_string().contains("regular"));
    assert!(Config::set_at(&path, Changes::default()).is_err());
}

#[test]
fn reading_an_oversized_config_fails() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("airdrop.toml");
    fs::write(&path, vec![b' '; (64 << 10) + 1]).unwrap();
    assert!(read_doc(&path).unwrap_err().to_string().contains("64 KiB"));
}

#[test]
fn set_writes_through_a_symlink_in_the_target_directory() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("dotfiles");
    fs::create_dir(&dir).unwrap();
    let target = dir.join("config.toml");
    let config = root.path().join("airdrop.toml");
    fs::write(&target, "# preserve this\nname = 'old'\n").unwrap();
    fs::set_permissions(&target, fs::Permissions::from_mode(0o640)).unwrap();
    symlink("dotfiles/config.toml", &config).unwrap();
    Config::set_at(
        &config,
        Changes {
            name: Some("new".into()),
            ..Changes::default()
        },
    )
    .unwrap();
    assert_eq!(
        fs::read_link(&config).unwrap(),
        Path::new("dotfiles/config.toml")
    );
    assert_eq!(read_doc(&config).unwrap()["name"].as_str(), Some("new"));
    assert!(fs::read_to_string(&target)
        .unwrap()
        .starts_with("# preserve this\n"));
    assert_eq!(
        fs::metadata(&target).unwrap().permissions().mode() & 0o777,
        0o640
    );
}
