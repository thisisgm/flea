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

fn child_runtime(test: &str) -> Option<PathBuf> {
    const CHILD: &str = "FLEA_TEST_RAWTHUMB_CHILD";
    if std::env::var_os(CHILD).as_deref() != Some(test.as_ref()) {
        let sandbox = TestDir::new("rawthumb");
        let runtime = sandbox.join("runtime");
        DirBuilder::new().mode(0o700).create(&runtime).unwrap();
        let exact = format!("{}::{test}", module_path!().split_once("::").unwrap().1);
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", &exact, "--nocapture"])
            .env(CHILD, test)
            .env("XDG_RUNTIME_DIR", runtime)
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            output.status.success() && stdout.contains("1 passed"),
            "{stdout}\n{stderr}"
        );
        return None;
    }

    let runtime = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").unwrap());
    assert!(runtime.is_absolute());
    assert!(runtime
        .parent()
        .is_some_and(|p| p.join(".flea-test-sandbox").is_file()));
    Some(runtime)
}

#[test]
fn one_shot_handoff_guards() {
    let Some(runtime) = child_runtime("one_shot_handoff_guards") else {
        return;
    };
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

fn seed_raw(dir: &Path, count: usize, bytes: u64) {
    let now = SystemTime::now();
    for i in 0..count {
        let file = File::create(dir.join(format!("seed-{i:03}.bgra"))).unwrap();
        file.set_len(bytes).unwrap();
        file.set_modified(now - Duration::from_secs((count - i) as u64))
            .unwrap();
    }
}

fn raw_usage(dir: &Path) -> (usize, u64) {
    fs::read_dir(dir)
        .unwrap()
        .map(Result::unwrap)
        .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "bgra"))
        .fold((0, 0), |(count, bytes), entry| {
            (count + 1, bytes + entry.metadata().unwrap().len())
        })
}

#[test]
fn first_publication_trims_preexisting_byte_overflow() {
    let Some(runtime) = child_runtime("first_publication_trims_preexisting_byte_overflow") else {
        return;
    };
    fs::remove_file(exclusive_pak_temp().unwrap()).unwrap();
    let directory = runtime.join(DIR_NAME);
    let bytes = MAX_HANDOFF_BYTES / 4;
    seed_raw(&directory, 5, bytes);
    let png = runtime.join(NAME);
    fs::write(&png, PNG).unwrap();

    let raw = publish(&png);

    assert_eq!(
        raw_usage(&directory),
        (4, 3 * bytes + (RAW_HEADER_LEN + BGRA.len()) as u64)
    );
    assert!(!directory.join("seed-000.bgra").exists());
    assert!(!directory.join("seed-001.bgra").exists());
    assert!(directory.join("seed-002.bgra").is_file());
    assert!(raw.is_file());
}

fn publish_square(runtime: &Path, dir: &Path, i: usize, pixels: &[u8]) -> PathBuf {
    let png = runtime.join(format!("{i:032x}.png"));
    fs::write(&png, PNG).unwrap();
    let meta = fs::metadata(&png).unwrap();
    publish_raw(&png, &meta, 256, 256, pixels);
    raw_path(dir, hex_stem(&png).unwrap(), &meta)
}

fn assert_within_limits(dir: &Path) -> (usize, u64) {
    let (count, bytes) = raw_usage(dir);
    assert!(count <= MAX_HANDOFF_FILES, "{count} BGRA files");
    assert!(bytes <= MAX_HANDOFF_BYTES, "{bytes} BGRA bytes");
    (count, bytes)
}

#[test]
fn every_publication_respects_count_and_byte_limits() {
    let Some(runtime) = child_runtime("every_publication_respects_count_and_byte_limits") else {
        return;
    };
    fs::remove_file(exclusive_pak_temp().unwrap()).unwrap();
    let directory = runtime.join(DIR_NAME);
    let pixels = vec![17; 256 * 256 * 4];
    for (batch, seeded) in [0, 127].into_iter().enumerate() {
        reclaim_pressure();
        seed_raw(&directory, seeded, 1);
        for i in 0..140 {
            let raw = publish_square(&runtime, &directory, batch * 140 + i, &pixels);
            assert!(raw.is_file(), "publication {i} failed");
            assert_within_limits(&directory);
        }
    }
}

#[test]
fn concurrent_publications_respect_count_and_byte_limits() {
    let Some(runtime) = child_runtime("concurrent_publications_respect_count_and_byte_limits")
    else {
        return;
    };
    fs::remove_file(exclusive_pak_temp().unwrap()).unwrap();
    let directory = runtime.join(DIR_NAME);
    seed_raw(&directory, MAX_HANDOFF_FILES, 1);
    let pixels = vec![17; 256 * 256 * 4];
    let start = std::sync::Barrier::new(8);
    std::thread::scope(|scope| {
        for thread in 0..8 {
            let (runtime, directory, pixels, start) = (&runtime, &directory, &pixels, &start);
            scope.spawn(move || {
                start.wait();
                for i in 0..20 {
                    publish_square(runtime, directory, thread * 20 + i, pixels);
                }
            });
        }
    });
    assert_eq!(assert_within_limits(&directory).0, 127);
}

#[test]
fn startup_reclaims_before_first_pak_allocation() {
    let Some(runtime) = child_runtime("startup_reclaims_before_first_pak_allocation") else {
        return;
    };
    let dir = runtime.join(DIR_NAME);
    DirBuilder::new().mode(0o700).create(&dir).unwrap();
    seed_raw(&dir, MAX_HANDOFF_FILES + 2, 1);
    let pid = std::process::id();
    for seq in 1..=TEMP_TRIES {
        let path = dir.join(format!(".pak-{pid}-{seq}.tmp"));
        File::create_new(path)
            .unwrap()
            .set_modified(SystemTime::now() - STALE_TMP_AGE - Duration::from_secs(1))
            .unwrap();
    }

    let pak = exclusive_pak_temp().unwrap();

    assert_eq!(pak, dir.join(format!(".pak-{pid}-1.tmp")));
    assert_eq!(
        raw_usage(&dir),
        (MAX_HANDOFF_FILES, MAX_HANDOFF_FILES as u64)
    );
    assert!(!dir.join(format!(".pak-{pid}-2.tmp")).exists());
    let lock = fs::symlink_metadata(dir.join(".trim.lock")).unwrap();
    assert!(lock.is_file());
    assert_eq!(lock.mode() & 0o777, 0o600);
}

#[test]
fn pak_allocation_failure_reclaims_and_retries_once() {
    let Some(_runtime) = child_runtime("pak_allocation_failure_reclaims_and_retries_once") else {
        return;
    };
    fs::remove_file(exclusive_pak_temp().unwrap()).unwrap();
    let dir = handoff_dir(false).unwrap();
    seed_raw(&dir, 2, 1);
    let pid = std::process::id();
    let seq = NEXT_ID.load(Ordering::Relaxed);
    for id in seq..seq + TEMP_TRIES as u64 {
        File::create_new(dir.join(format!(".pak-{pid}-{id}.tmp"))).unwrap();
    }

    let pak = exclusive_pak_temp().unwrap();

    let retried = seq + TEMP_TRIES as u64;
    assert_eq!(pak, dir.join(format!(".pak-{pid}-{retried}.tmp")));
    assert_eq!(raw_usage(&dir), (0, 0));
    assert!(dir.join(format!(".pak-{pid}-{seq}.tmp")).is_file());
}

#[test]
fn trim_sweeps_only_stale_handoff_temps() {
    let sandbox = TestDir::new("rawthumb-sweep");
    let dir = sandbox.join("runtime");
    fs::create_dir(&dir).unwrap();
    let now = SystemTime::now();
    let stale = now - STALE_TMP_AGE - Duration::from_secs(1);
    for (name, modified) in [
        (".pak-1-1.tmp", stale),
        (".raw-1-2.tmp", stale),
        (".pak-2-1.tmp", now),
        (".raw-2-2.tmp", now),
        (".other-1-1.tmp", stale),
    ] {
        File::create(dir.join(name))
            .unwrap()
            .set_modified(modified)
            .unwrap();
    }

    let _lock = lock_trim(&dir).unwrap();
    trim_handoff_dir(&dir, 0).unwrap();
    assert!(dir.join(".trim.lock").is_file());

    assert!(!dir.join(".pak-1-1.tmp").exists());
    assert!(!dir.join(".raw-1-2.tmp").exists());
    assert!(dir.join(".pak-2-1.tmp").is_file());
    assert!(dir.join(".raw-2-2.tmp").is_file());
    assert!(dir.join(".other-1-1.tmp").is_file());
}

#[test]
fn trim_lock_rejects_untrusted_files() {
    let sandbox = TestDir::new("rawthumb-lock");
    let path = sandbox.join(".trim.lock");
    let target = sandbox.file("target", "untouched");
    symlink(&target, &path).unwrap();
    assert!(lock_trim(sandbox.path()).is_none());
    assert_eq!(fs::read(&target).unwrap(), b"untouched");

    fs::remove_file(&path).unwrap();
    fs::create_dir(&path).unwrap();
    assert!(lock_trim(sandbox.path()).is_none());
    fs::remove_dir(&path).unwrap();

    fs::write(&path, b"public lock").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
    assert!(lock_trim(sandbox.path()).is_none());
    assert_eq!(fs::read(&path).unwrap(), b"public lock");
}
