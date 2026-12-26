use super::*;
use crate::backend::archive::Formats;
use crate::backend::archiveops::extract;
use crate::backend::testdir::TestDir;
use std::sync::atomic::AtomicBool;

static NO_CANCEL: AtomicBool = AtomicBool::new(false);

fn incompressible(len: usize) -> Vec<u8> {
    let mut state: u64 = 0x1234_5678_9abc_def0;
    (0..len)
        .map(|_| {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
            (state >> 33) as u8
        })
        .collect()
}

// `from` packed by xz in 64 KiB blocks, which is what sends an archive to the parallel reader.
fn pack_blocks(from: &Path, to: &Path) -> std::path::PathBuf {
    let out = Command::new("xz").args(["-c", "-T2", "--block-size=65536"]).arg(from).output().unwrap();
    assert!(out.status.success());
    std::fs::write(to, &out.stdout).unwrap();
    assert!(file_allows_xz(to), "{} must reach the parallel reader", to.display());
    to.to_path_buf()
}

fn blocks_of(d: &TestDir, name: &str, payload: &[u8]) -> std::path::PathBuf {
    std::fs::write(d.join("blob.bin"), payload).unwrap();
    let raw = d.join("raw.tar");
    assert!(Command::new("bsdtar").arg("-cf").arg(&raw).arg("-C").arg(d.path()).arg("blob.bin").status().unwrap().success());
    pack_blocks(&raw, &d.join(name))
}

// The index that feeds the name, room and password checks is known, and the one member arrives whole.
fn reads_whole(formats: &Formats, archive: &Path, dest: &Path, payload: &[u8]) {
    let index = crate::backend::extractindex::read(formats, archive, None, &NO_CANCEL);
    assert_eq!((index.known, index.total, index.bytes), (true, 1, payload.len() as u64));
    extract(formats, archive, dest, &NO_CANCEL, None).expect("bsdtar alone must extract the archive");
    assert_eq!(std::fs::read(dest.join("blob.bin")).unwrap(), payload);
}

#[test]
fn command_for_bounds_threads_and_memory_and_skips_one_core() {
    let mib = 1024 * 1024;
    let gib = 1024 * mib;
    assert_eq!(command_for("/usr/bin/xz", 1, Some(16 * gib)), None);
    assert_eq!(command_for("", 8, Some(16 * gib)), None);
    for odd in ["/my bin/xz", "/a'b/xz", "/a\"b/xz", "/a\\b/xz", "/a\tb/xz", "/a\u{1}b/xz"] {
        assert_eq!(command_for(odd, 8, Some(16 * gib)), None, "{odd:?}");
    }
    assert_eq!(
        command_for("/usr/bin/xz", 2, Some(16 * gib)),
        Some("/usr/bin/xz -dc -qq -T2 --memlimit-mt-decompress=1024MiB".into())
    );
    assert_eq!(
        command_for("/usr/bin/xz", 8, Some(8 * gib)),
        Some("/usr/bin/xz -dc -qq -T8 --memlimit-mt-decompress=1024MiB".into())
    );
    assert_eq!(
        command_for("/usr/bin/xz", 32, Some(16 * gib)),
        Some("/usr/bin/xz -dc -qq -T8 --memlimit-mt-decompress=1024MiB".into())
    );
    assert_eq!(
        command_for("/usr/bin/xz", 8, None),
        Some("/usr/bin/xz -dc -qq -T8 --memlimit-mt-decompress=1024MiB".into())
    );
    assert_eq!(
        command_for("/usr/bin/xz", 8, Some(gib)),
        Some("/usr/bin/xz -dc -qq -T8 --memlimit-mt-decompress=512MiB".into())
    );
    assert_eq!(command_for("/usr/bin/xz", 8, Some(100 * mib)), None);
}

#[test]
fn tar_xz_and_txz_argvs_name_the_parallel_reader_and_others_do_not() {
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    let probed = Formats::probe();
    if cores <= 1 || probed.bsdtar().is_none() || probed.xz().is_none() {
        return;
    }
    let d = TestDir::new("xz-argv");
    let packed = std::fs::read(blocks_of(&d, "source.tar.xz", &incompressible(220_000))).unwrap();
    for leaf in ["archive.tar.xz", "ARCHIVE.TAR.XZ", "archive.txz", "ARCHIVE.TXZ"] {
        let archive = d.join(leaf);
        std::fs::write(&archive, &packed).unwrap();
        let name = archive.display();
        let ext = probed.extract_argv(&archive, Path::new("/out")).unwrap();
        let pos = ext
            .iter()
            .position(|a| a == USE_COMPRESS_PROGRAM)
            .unwrap_or_else(|| panic!("{name} extract must use parallel xz: {ext:?}"));
        assert!(ext[pos + 1].contains("-dc -qq -T") && ext[pos + 1].contains("--memlimit-mt-decompress="), "{ext:?}");
        let (list, _) = probed.list_argv(&archive).unwrap();
        let lpos = list
            .iter()
            .position(|a| a == USE_COMPRESS_PROGRAM)
            .unwrap_or_else(|| panic!("{name} list must use parallel xz: {list:?}"));
        assert_eq!(list[lpos + 1], ext[pos + 1]);
    }
    for other in ["/x/a.tar.zst", "/x/a.tar.gz", "/x/a.tar.bz2", "/x/a.tar", "/x/a.zip"] {
        let ext = probed.extract_argv(Path::new(other), Path::new("/out")).unwrap();
        assert!(!ext.iter().any(|a| a == USE_COMPRESS_PROGRAM), "{other}: {ext:?}");
        let (list, _) = probed.list_argv(Path::new(other)).unwrap();
        assert!(!list.iter().any(|a| a == USE_COMPRESS_PROGRAM), "{other}: {list:?}");
    }
    let without_xz = Formats::from_tools(true, false);
    let real = d.join("archive.tar.xz");
    assert!(!without_xz.extract_argv(&real, Path::new("/out")).unwrap().iter().any(|a| a == USE_COMPRESS_PROGRAM));
    assert!(!without_xz.list_argv(&real).unwrap().0.iter().any(|a| a == USE_COMPRESS_PROGRAM));
    // An archive that is gone proves nothing about its blocks, so bsdtar alone gets it and says so.
    let gone = d.join("gone.tar.xz");
    assert!(!file_allows_xz(&gone));
    assert!(!probed.list_argv(&gone).unwrap().0.iter().any(|a| a == USE_COMPRESS_PROGRAM));
}

#[test]
fn only_a_failure_of_the_program_itself_is_retried() {
    for said in [
        "bsdtar: Error opening archive: Can't initialize filter; unable to run program \"/usr/bin/xz -dc -qq -T2\"",
        "bsdtar: Error opening archive: Unrecognized archive format",
        "./f000: Child process exited with status 1: Unknown error -1",
        "Can't launch external program: xz",
    ] {
        assert!(is_program_failure(said), "{said}");
    }
    for said in ["a.txt: Lzma library error: Corrupted input data", "a.txt: Write failed: No space left on device", ""] {
        assert!(!is_program_failure(said), "{said}");
    }
}

#[test]
fn each_xz_path_is_asked_for_itself() {
    let probed = Formats::probe();
    let Some(xz) = probed.xz() else { return };
    assert!(!supports_mt("/nonexistent/flea-test/xz"));
    assert_eq!(supports_mt(xz), probe_mt(xz));
    assert!(!supports_mt("/nonexistent/flea-test/xz"));
}

#[test]
fn an_xz_the_jail_cannot_start_leaves_the_archive_to_bsdtar() {
    if crate::backend::sandboxprobe::skipped() {
        return;
    }
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    let probed = Formats::probe();
    let Some(xz) = probed.xz().filter(|_| cores > 1 && probed.bsdtar().is_some()) else { return };
    let d = TestDir::new("xz-unlaunchable");
    // The link answers the probe outside the jail and does not exist inside it, like an xz whose package has just moved.
    let link = d.join("xz");
    std::os::unix::fs::symlink(xz, &link).unwrap();
    let formats = Formats::probe().with_xz(Some(link.display().to_string()));
    let payload = incompressible(220_000);
    let archive = blocks_of(&d, "good.tar.xz", &payload);
    assert!(formats.list_argv(&archive).unwrap().0.iter().any(|a| a == USE_COMPRESS_PROGRAM));
    reads_whole(&formats, &archive, &d.join("out"), &payload);
}

#[test]
fn a_packed_tar_packed_again_with_xz_still_extracts() {
    if crate::backend::sandboxprobe::skipped() {
        return;
    }
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    let probed = Formats::probe();
    if cores <= 1 || probed.bsdtar().is_none() || probed.xz().is_none() {
        return;
    }
    let d = TestDir::new("xz-over-gzip");
    let payload = incompressible(220_000);
    std::fs::write(d.join("blob.bin"), &payload).unwrap();
    let inner = d.join("inner.tar.gz");
    assert!(Command::new("bsdtar").arg("-czf").arg(&inner).arg("-C").arg(d.path()).arg("blob.bin").status().unwrap().success());
    let archive = pack_blocks(&inner, &d.join("twice.tar.xz"));
    assert!(probed.extract_argv(&archive, &d.join("out")).unwrap().iter().any(|a| a == USE_COMPRESS_PROGRAM));
    reads_whole(&probed, &archive, &d.join("out"), &payload);
}

#[test]
fn strip_program_removes_only_the_compress_program_pair() {
    let argv: Vec<String> = [
        "/usr/bin/bsdtar", "-x", USE_COMPRESS_PROGRAM, "/usr/bin/xz -dc -qq -T4 --memlimit-mt-decompress=512MiB",
        "-f", "/a.tar.xz", "-C", "/out",
    ]
    .map(String::from)
    .to_vec();
    assert_eq!(
        strip_program(&argv),
        Some(["/usr/bin/bsdtar", "-x", "-f", "/a.tar.xz", "-C", "/out"].map(String::from).to_vec())
    );
    assert_eq!(strip_program(&["bsdtar".into(), "-x".into()]), None);
}

#[test]
fn small_and_wrong_named_files_skip_xz_and_extract_cleanly() {
    if crate::backend::sandboxprobe::skipped() {
        return;
    }
    let probed = Formats::probe();
    if probed.bsdtar().is_none() || probed.xz().is_none() {
        return;
    }
    let d = TestDir::new("xz-wrong-name");
    let src = d.dir("src");
    // Incompressible so even gzip exceeds SMALL_XZ_BYTES and exercises the magic check directly.
    let payload = incompressible(SMALL_XZ_BYTES as usize + 32_768);
    std::fs::write(src.join("data.bin"), &payload).unwrap();

    // Small real .tar.xz (< SMALL_XZ_BYTES) stays on plain bsdtar.
    std::fs::write(src.join("tiny.txt"), b"tiny").unwrap();
    let small_xz = d.join("small.tar.xz");
    assert!(Command::new("bsdtar").args(["-cJf"]).arg(&small_xz).args(["-C"]).arg(&src).arg("tiny.txt").status().unwrap().success());
    assert!(small_xz.metadata().unwrap().len() < SMALL_XZ_BYTES);
    assert!(!probed.list_argv(&small_xz).unwrap().0.iter().any(|a| a == USE_COMPRESS_PROGRAM));
    assert!(!probed.extract_argv(&small_xz, &d.join("out-s")).unwrap().iter().any(|a| a == USE_COMPRESS_PROGRAM));

    // Large gzip and plain tar misnamed .tar.xz still extract cleanly.
    let gz_misnamed = d.join("actually-gzip.tar.xz");
    assert!(Command::new("bsdtar").args(["-czf"]).arg(&gz_misnamed).args(["-C"]).arg(&src).arg("data.bin").status().unwrap().success());
    assert!(gz_misnamed.metadata().unwrap().len() >= SMALL_XZ_BYTES);
    assert!(!file_allows_xz(&gz_misnamed));
    let dest_gz = d.join("out-gz");
    extract(&probed, &gz_misnamed, &dest_gz, &NO_CANCEL, None).expect("gzip named .tar.xz must extract");
    assert_eq!(std::fs::read(dest_gz.join("data.bin")).unwrap(), payload);

    let tar_misnamed = d.join("actually-tar.tar.xz");
    assert!(Command::new("bsdtar").args(["-cf"]).arg(&tar_misnamed).args(["-C"]).arg(&src).arg("data.bin").status().unwrap().success());
    assert!(tar_misnamed.metadata().unwrap().len() >= SMALL_XZ_BYTES);
    assert!(!file_allows_xz(&tar_misnamed));
    let dest_tar = d.join("out-tar");
    extract(&probed, &tar_misnamed, &dest_tar, &NO_CANCEL, None).expect("plain tar named .tar.xz must extract");
    assert_eq!(std::fs::read(dest_tar.join("data.bin")).unwrap(), payload);

    // Empty .tar.xz still extracts to an empty directory, as today.
    let empty = d.file("empty.tar.xz", "");
    let dest_empty = d.join("out-empty");
    extract(&probed, &empty, &dest_empty, &NO_CANCEL, None).expect("empty .tar.xz must extract");
    assert!(dest_empty.is_dir());

    // A FIFO named .tar.xz never blocks file_allows_xz.
    let fifo = d.join("pipe.tar.xz");
    assert!(Command::new("mkfifo").arg(&fifo).status().unwrap().success());
    assert!(!file_allows_xz(&fifo));
}

#[test]
fn corrupted_concat_and_trailing_zero_tar_xz_match_bsdtar() {
    if crate::backend::sandboxprobe::skipped() {
        return;
    }
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    let probed = Formats::probe();
    if cores <= 1 || probed.bsdtar().is_none() || probed.xz().is_none() {
        return;
    }
    let d = TestDir::new("xz-corrupt-msg");
    let src = d.dir("src");
    let payload = incompressible(220_000);
    std::fs::write(src.join("blob.bin"), &payload).unwrap();
    let raw_tar = d.join("raw.tar");
    assert!(Command::new("bsdtar").args(["-cf"]).arg(&raw_tar).args(["-C"]).arg(&src).arg("blob.bin").status().unwrap().success());
    let tar_bytes = std::fs::read(&raw_tar).unwrap();

    // Single-block >128 KiB .tar.xz skips external xz so single-block archives pay no pipe overhead.
    let single = d.join("single.tar.xz");
    let out_s = Command::new("xz").args(["-c", "-T1"]).arg(&raw_tar).output().unwrap();
    assert!(out_s.status.success());
    std::fs::write(&single, &out_s.stdout).unwrap();
    assert!(single.metadata().unwrap().len() >= SMALL_XZ_BYTES);
    assert!(!file_allows_xz(&single));
    assert!(!probed.extract_argv(&single, &d.join("check-s")).unwrap().iter().any(|a| a == USE_COMPRESS_PROGRAM));

    // Multi-block >128 KiB .tar.xz enters the parallel xz path.
    let good = d.join("good.tar.xz");
    let out_g = Command::new("xz").args(["-c", "-T2", "--block-size=65536"]).arg(&raw_tar).output().unwrap();
    assert!(out_g.status.success());
    std::fs::write(&good, &out_g.stdout).unwrap();
    assert!(good.metadata().unwrap().len() >= SMALL_XZ_BYTES);
    assert!(probed.extract_argv(&good, &d.join("check")).unwrap().iter().any(|a| a == USE_COMPRESS_PROGRAM));

    // A cut file never enters the parallel path; a damaged block does, and both give bsdtar's own message.
    let bytes = std::fs::read(&good).unwrap();
    let trunc = d.join("trunc.tar.xz");
    std::fs::write(&trunc, &bytes[..bytes.len() - 64]).unwrap();
    assert!(!file_allows_xz(&trunc));
    let damaged = d.join("damaged.tar.xz");
    let mut flipped = bytes.clone();
    let middle = flipped.len() / 2;
    flipped[middle..middle + 16].iter_mut().for_each(|b| *b ^= 0xff);
    std::fs::write(&damaged, &flipped).unwrap();
    assert!(file_allows_xz(&damaged));
    let plain = Formats::from_tools(true, false);
    for (name, broken) in [("trunc", &trunc), ("damaged", &damaged)] {
        let err_plain = extract(&plain, broken, &d.join(&format!("out-{name}-plain")), &NO_CANCEL, None).unwrap_err();
        let err_xz = extract(&probed, broken, &d.join(&format!("out-{name}-xz")), &NO_CANCEL, None).unwrap_err();
        assert_eq!(err_xz.msg, err_plain.msg, "{name}: fallback must preserve bsdtar's exact message");
        assert!(!err_xz.msg.contains("Child process exited"), "{name}: {err_xz:?}");
    }

    // Good archive extracts byte-for-byte identically via the parallel path.
    let dest_good = d.join("out-good");
    extract(&probed, &good, &dest_good, &NO_CANCEL, None).expect("parallel xz extract must succeed");
    assert_eq!(std::fs::read(dest_good.join("blob.bin")).unwrap(), payload);

    // Concatenated xz streams extract identically.
    let mid = tar_bytes.len() / 2;
    let xz_one = |name: &str, part: &[u8]| {
        let p = d.join(name);
        std::fs::write(&p, part).unwrap();
        let out = Command::new("xz").arg("-c").arg(&p).output().unwrap();
        assert!(out.status.success());
        out.stdout
    };
    let mut concat_bytes = xz_one("part1.tar", &tar_bytes[..mid]);
    concat_bytes.extend_from_slice(&xz_one("part2.tar", &tar_bytes[mid..]));
    let concat = d.join("concat.tar.xz");
    std::fs::write(&concat, &concat_bytes).unwrap();
    let dest_concat = d.join("out-concat");
    extract(&probed, &concat, &dest_concat, &NO_CANCEL, None).expect("concatenated xz streams must extract");
    assert_eq!(std::fs::read(dest_concat.join("blob.bin")).unwrap(), payload);

    // Trailing 4 KiB zeros after xz stream extract identically.
    let mut trail_bytes = bytes;
    trail_bytes.extend_from_slice(&[0u8; 4096]);
    let trail = d.join("trail.tar.xz");
    std::fs::write(&trail, &trail_bytes).unwrap();
    assert!(!file_allows_xz(&trail));
    let dest_trail = d.join("out-trail");
    extract(&probed, &trail, &dest_trail, &NO_CANCEL, None).expect("trailing-zero xz must extract");
    assert_eq!(std::fs::read(dest_trail.join("blob.bin")).unwrap(), payload);
}
