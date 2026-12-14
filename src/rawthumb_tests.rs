use super::*;
use crate::backend::testdir::TestDir;
use std::os::unix::fs::{symlink, PermissionsExt};

const NAME: &str = "0123456789abcdef0123456789abcdef.png";
const BGRA: &[u8] = &[3, 2, 1, 255, 30, 20, 10, 0];
const PNG: &[u8] = b"png payload";

#[test]
fn packed_rgb_and_rgba_round_trip() {
    for (src, channels, alpha) in [
        (&[1, 2, 3, 10, 20, 30][..], 3, 255),
        (&[1, 2, 3, 255, 10, 20, 30, 0][..], 4, 0),
    ] {
        let pak = pack_bgra_and_png(src, 2, 1, channels, PNG).unwrap();
        assert_eq!(
            unpack_pak(&pak),
            Some((2, 1, &[3, 2, 1, 255, 30, 20, 10, alpha][..], PNG))
        );
    }
}

#[test]
fn rejects_malformed_packs() {
    let valid = pack_bgra_and_png(&[1, 2, 3], 1, 1, 3, PNG).unwrap();
    for (offset, bad) in [(0, 0), (8, 0), (9, 5), (16, 3)] {
        let mut corrupt = valid.clone();
        corrupt[offset] = bad;
        assert!(unpack_pak(&corrupt).is_none());
    }
    assert!(unpack_pak(&valid[..PAK_HEADER_LEN + 4]).is_none());
    assert!(unpack_pak(&vec![0; MAX_PAK_BYTES + 1]).is_none());
    assert!(pack_bgra_and_png(&[1, 2, 3], 0, 1, 3, PNG).is_none());
    assert!(pack_bgra_and_png(&[1, 2, 3], 1, MAX_DIM + 1, 3, PNG).is_none());
    assert!(pack_bgra_and_png(&[1, 2], 1, 1, 3, PNG).is_none());
    assert!(pack_bgra_and_png(&[1, 2, 3], 1, 1, 3, &[]).is_none());
}

#[test]
fn read_pak_file_checks_type_permissions_and_bound() {
    let sandbox = TestDir::new("read-pak");
    let path = sandbox.join("pak");
    let mut pak = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&path)
        .unwrap();
    pak.write_all(PNG).unwrap();
    assert_eq!(read_pak_file(&path).as_deref(), Some(PNG));
    let link = sandbox.join("link");
    symlink(&path, &link).unwrap();
    assert!(read_pak_file(&link).is_none());
    fs::set_permissions(&path, fs::Permissions::from_mode(0o604)).unwrap();
    assert!(read_pak_file(&path).is_none());
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    pak.set_len(MAX_PAK_BYTES as u64 + 1).unwrap();
    assert!(read_pak_file(&path).is_none());
    let fifo = sandbox.join("fifo");
    assert!(std::process::Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .unwrap()
        .success());
    assert!(read_pak_file(&fifo).is_none());
}

fn publish(path: &Path) -> PathBuf {
    let png_meta = fs::metadata(path).unwrap();
    publish_raw(path, &png_meta, 2, 1, BGRA);
    raw_path(
        &handoff_dir(false).unwrap(),
        hex_stem(path).unwrap(),
        &png_meta,
    )
}

#[test]
fn one_shot_handoff_guards() {
    const CHILD: &str = "FLEA_TEST_RAWTHUMB_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let sandbox = TestDir::new("rawthumb");
        let runtime = sandbox.join("runtime");
        DirBuilder::new().mode(0o700).create(&runtime).unwrap();
        let test = format!(
            "{}::one_shot_handoff_guards",
            module_path!().split_once("::").unwrap().1
        );
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", &test, "--nocapture"])
            .env(CHILD, "1")
            .env("XDG_RUNTIME_DIR", runtime)
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            output.status.success() && stdout.contains("1 passed"),
            "{stdout}\n{stderr}"
        );
        return;
    }

    let runtime = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").unwrap());
    assert!(runtime.is_absolute());
    assert!(runtime
        .parent()
        .is_some_and(|p| p.join(".flea-test-sandbox").is_file()));
    let directory = runtime.join(DIR_NAME);
    fs::create_dir(&directory).unwrap();
    fs::set_permissions(&directory, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(exclusive_pak_temp().is_none());
    fs::remove_dir(&directory).unwrap();
    let redirected = runtime.join("redirected");
    DirBuilder::new().mode(0o700).create(&redirected).unwrap();
    symlink(&redirected, &directory).unwrap();
    assert!(exclusive_pak_temp().is_none());
    fs::remove_file(&directory).unwrap();
    assert!(exclusive_pak_temp().unwrap().is_file());
    assert_eq!(
        fs::symlink_metadata(&directory).unwrap().mode() & 0o777,
        0o700
    );

    let normal = runtime.join("normal");
    let large = runtime.join("large");
    fs::create_dir(&normal).unwrap();
    fs::create_dir(&large).unwrap();
    let first = normal.join(NAME);
    let second = large.join(NAME);
    fs::write(&first, PNG).unwrap();
    fs::write(&second, PNG).unwrap();
    let first_raw = publish(&first);
    let second_raw = publish(&second);
    assert_ne!(first_raw, second_raw);
    assert_eq!(take_raw(&first), Some((2, 1, BGRA.to_vec())));
    assert!(!first_raw.exists());
    assert!(take_raw(&first).is_none());
    assert!(second_raw.is_file());

    let first_raw = publish(&first);
    let replacement = normal.join("replacement.png");
    fs::write(&replacement, PNG).unwrap();
    fs::rename(replacement, &first).unwrap();
    assert!(take_raw(&first).is_none());
    assert!(first_raw.is_file());
    assert_eq!(take_raw(&second), Some((2, 1, BGRA.to_vec())));

    publish(&first);
    fs::write(&first, b"changed length").unwrap();
    assert!(take_raw(&first).is_none());

    let raw = publish(&first);
    fs::set_permissions(&raw, fs::Permissions::from_mode(0o644)).unwrap();
    assert!(take_raw(&first).is_none());

    fs::hard_link(publish(&first), &second_raw).unwrap();
    fs::remove_file(&raw).unwrap();
    symlink(&second_raw, &raw).unwrap();
    assert!(take_raw(&first).is_none());
    assert!(second_raw.is_file());
}
