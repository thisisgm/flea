use super::*;
use crate::backend::archive::Formats;
use crate::backend::archiveops::listfile::{self, JAIL_LIST_PATH};
use crate::backend::archivework::{last_jail, Work};
use crate::backend::testdir::TestDir;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::process::Command;

static NO_CANCEL: AtomicBool = AtomicBool::new(false);

fn tool(name: &str, probe: &str) -> bool {
    Command::new(name)
        .arg(probe)
        .output()
        .is_ok_and(|o| o.status.success())
}

#[test]
fn large_selection_stays_far_below_bwrap_arg_cap_for_every_writer() {
    let d = TestDir::new("arclistcap");
    let names: Vec<String> = (0..9_100).map(|i| format!("file_{i:05}.txt")).collect();
    let formats = Formats::from_tools(true, true);
    for format in ["tar.zst", "zip", "7z"] {
        let work = Work::new(d.path(), "arc").unwrap();
        let staged = work.dir.join(format!("archive.{format}"));
        let target = listfile::Target {
            format,
            staged: &staged,
            parent: d.path(),
            names: &names,
            skipped: &[],
        };
        let prep = listfile::prepare_plain(&formats, &target, &work).unwrap();
        assert!(prep.inner.len() < 32, "{format}: {}", prep.inner.len());
        let mut full = crate::backend::sandbox::wrap_archive(&prep.inner, d.path(), &work.dir);
        let at = full.len() - prep.inner.len();
        full.splice(at..at, prep.jail_extra.clone());
        crate::backend::sandbox::add_status(&mut full, prep.inner.len());
        assert!(full.len() < 80, "{format} jail len: {}", full.len());
        assert_eq!(
            full.windows(3)
                .filter(|w| w[0] == "--ro-bind" && w[2] == JAIL_LIST_PATH)
                .count(),
            1
        );
        assert_eq!(full.iter().filter(|a| *a == "--bind").count(), 1);
    }
    let work = Work::new(d.path(), "arc").unwrap();
    let staged = work.dir.join("archive.zip");
    let target = listfile::Target {
        format: "zip",
        staged: &staged,
        parent: d.path(),
        names: &names,
        skipped: &[],
    };
    let pw = listfile::prepare_password("7z", &target, false, &work).unwrap();
    assert!(pw.inner.len() < 32, "password zip len: {}", pw.inner.len());
}

#[test]
fn seven_zip_keeps_only_line_broken_and_non_utf8_names_on_argv() {
    let d = TestDir::new("arclistodd");
    let raw_name = flea::bytename::name_text(b"raw_\xff.txt").into_owned();
    let names = vec![
        "plain.txt".into(),
        "-dash.txt".into(),
        "@at.txt".into(),
        "star*.txt".into(),
        "with \"quotes\" ".into(),
        "line\nbreak.txt".into(),
        "cr\rbreak.txt".into(),
        raw_name.clone(),
    ];
    let work = Work::new(d.path(), "arc").unwrap();
    let staged = work.dir.join("archive.zip");
    let target = listfile::Target {
        format: "zip",
        staged: &staged,
        parent: d.path(),
        names: &names,
        skipped: &["dir/fifo".into()],
    };
    let prep = listfile::prepare_plain(&Formats::from_tools(true, true), &target, &work).unwrap();
    let term = prep.inner.iter().position(|a| a == "--").expect("--");
    let excl = prep
        .inner
        .iter()
        .position(|a| a == "-x!dir/fifo")
        .expect("-x!");
    assert!(excl < term, "exclusions must precede --: {:?}", prep.inner);
    assert_eq!(
        &prep.inner[term + 1..],
        &[
            "./line\nbreak.txt".to_string(),
            "./cr\rbreak.txt".to_string(),
            format!("./{raw_name}"),
        ]
    );
}

#[test]
fn compressing_over_nine_thousand_files_succeeds_through_real_jail() {
    if crate::backend::sandboxprobe::skipped() || !tool("bsdtar", "--version") {
        return;
    }
    let d = TestDir::new("arc9100");
    let src = d.dir("src");
    let count = 9_100usize;
    let names: Vec<String> = (0..count)
        .map(|i| {
            let name = format!("f{i:05}.txt");
            std::fs::File::create(src.join(&name)).unwrap();
            name
        })
        .collect();
    let formats = Formats::from_tools(true, tool("7z", "i"));
    let mut check = vec!["tar.zst"];
    if formats.has_7z() {
        check.extend(["zip", "7z"]);
    }
    for format in check {
        let dest = d.join(&format!("many.{format}"));
        compress(&formats, &src, &names, format, &dest, &NO_CANCEL, None)
            .unwrap_or_else(|e| panic!("{format} 9100 failed: {e:?}"));
        assert!(dest.is_file(), "{format} wrote archive");
        assert!(last_jail().expect("jail").len() < 100, "{format}");
        let out = Command::new("bsdtar")
            .args(["-tf"])
            .arg(&dest)
            .output()
            .unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout).lines().count(), count);
    }
}

#[test]
fn tricky_names_round_trip_through_listfile_in_every_writer() {
    if crate::backend::sandboxprobe::skipped() || !tool("bsdtar", "--version") {
        return;
    }
    let d = TestDir::new("arclisttricky");
    let src = d.dir("src");
    let raw_names: &[&[u8]] = &[
        b"plain.txt",
        b"with spaces.txt",
        b"trailing space ",
        b" leading space",
        b"with \"double\" and 'single' quotes.txt",
        b"-leading-dash.txt",
        b"@leading-at.txt",
        b"star*.txt",
        b"qmark?.txt",
        b"line1\nline2.txt",
        b"cr\rname.txt",
        b"raw_\xff_\xfe.txt",
    ];
    let names: Vec<String> = raw_names
        .iter()
        .map(|raw| {
            let mut body = b"body:".to_vec();
            body.extend_from_slice(raw);
            std::fs::write(src.join(OsStr::from_bytes(raw)), &body).unwrap();
            flea::bytename::name_text(raw).into_owned()
        })
        .collect();
    let have_7z = tool("7z", "i");
    let mut cases: Vec<(Formats, &str, Option<&str>)> = vec![
        (Formats::from_tools(true, false), "tar.zst", None),
        (Formats::from_tools(true, false), "zip", None),
    ];
    if have_7z {
        cases.push((Formats::from_tools(true, true), "zip", None));
        cases.push((Formats::from_tools(true, true), "7z", None));
        cases.push((Formats::from_tools(true, true), "zip", Some("pw123")));
    }
    let mut expected: Vec<Vec<u8>> = raw_names.iter().map(|b| b.to_vec()).collect();
    expected.sort();
    for (idx, (formats, format, secret)) in cases.iter().enumerate() {
        let dest = d.join(&format!("tricky_{idx}.{format}"));
        let pw = secret.map(|s| Password {
            secret: s,
            encrypt_names: false,
        });
        compress(formats, &src, &names, format, &dest, &NO_CANCEL, pw)
            .unwrap_or_else(|e| panic!("case {idx} {format}: {e:?}"));
        let out = d.dir(&format!("out_{idx}"));
        // bsdtar -xf skips non-UTF-8 zip entries in C.UTF-8, so 7z extracts zip and 7z when available.
        let status = if (*format == "7z" || *format == "zip") && have_7z {
            let mut cmd = Command::new("7z");
            cmd.args(["x", "-bd", "-y"]);
            if let Some(s) = secret {
                cmd.arg(format!("-p{s}"));
            }
            cmd.arg(&dest)
                .arg(format!("-o{}", out.display()))
                .status()
                .unwrap()
        } else {
            Command::new("bsdtar")
                .args(["-xf"])
                .arg(&dest)
                .args(["-C"])
                .arg(&out)
                .status()
                .unwrap()
        };
        assert!(status.success(), "case {idx} {format} extract");
        let mut got: Vec<Vec<u8>> = std::fs::read_dir(&out)
            .unwrap()
            .map(|e| e.unwrap().file_name().as_bytes().to_vec())
            .collect();
        got.sort();
        assert_eq!(got, expected, "case {idx} {format} exact filenames");
        for raw in raw_names {
            let mut want = b"body:".to_vec();
            want.extend_from_slice(raw);
            assert_eq!(
                std::fs::read(out.join(OsStr::from_bytes(raw))).unwrap(),
                want
            );
        }
    }
}

#[test]
fn missing_file_in_list_fails_without_publishing_archive() {
    if crate::backend::sandboxprobe::skipped() || !tool("bsdtar", "--version") {
        return;
    }
    let d = TestDir::new("arclistmiss");
    let src = d.dir("src");
    std::fs::write(src.join("keep.txt"), b"ok").unwrap();
    let names = vec!["keep.txt".into(), "vanished.txt".into()];
    let formats = Formats::from_tools(true, tool("7z", "i"));
    let mut check = vec!["tar.zst"];
    if formats.has_7z() {
        check.extend(["zip", "7z"]);
    }
    for format in check {
        let dest = d.join(&format!("miss.{format}"));
        let err = compress(&formats, &src, &names, format, &dest, &NO_CANCEL, None)
            .expect_err("missing entry must fail");
        assert!(!err.msg.is_empty(), "{format}");
        assert!(dest.symlink_metadata().is_err(), "{format}");
    }
}

#[test]
fn bsdtar_passes_thread_option_only_for_xz_and_zstd() {
    let d = TestDir::new("arcthreads");
    let names = vec!["a.txt".to_string()];
    let formats = Formats::from_tools(true, false);
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    for format in ["tar", "tar.gz", "tar.bz2", "zip", "tar.xz", "tar.zst"] {
        let work = Work::new(d.path(), "arc").unwrap();
        let staged = work.dir.join(format!("archive.{format}"));
        let target = listfile::Target { format, staged: &staged, parent: d.path(), names: &names, skipped: &[] };
        let prep = listfile::prepare_plain(&formats, &target, &work).unwrap();
        let opt = prep.inner.windows(2).find_map(|w| (w[0] == "--options").then_some(w[1].as_str()));
        match format {
            "tar.zst" if cores > 1 => {
                let n: usize = opt.expect("tar.zst must pass --options").strip_prefix("zstd:threads=").unwrap().parse().unwrap();
                assert!((2..=8).contains(&n), "{n}");
            }
            "tar.xz" if cores > 1 => {
                let n: usize = opt.expect("tar.xz must pass --options").strip_prefix("xz:threads=").unwrap().parse().unwrap();
                assert!((2..=8).contains(&n), "{n}");
            }
            _ => assert!(opt.is_none(), "{format} must not pass --options: {:?}", prep.inner),
        }
    }
}

#[test]
fn thread_option_bounds_cores_address_space_and_available_memory() {
    let (gib, mib) = (1024u64 * 1024 * 1024, 1024u64 * 1024);
    for other in ["tar", "tar.gz", "tar.bz2", "zip", "7z", "custom"] {
        assert_eq!(listfile::thread_option_for(other, 8, Some(16 * gib)), None, "{other}");
    }
    assert_eq!(listfile::thread_option_for("tar.zst", 1, Some(16 * gib)), None);
    assert_eq!(listfile::thread_option_for("tar.zst", 2, Some(16 * gib)), Some("zstd:threads=2".into()));
    assert_eq!(listfile::thread_option_for("tar.zst", 4, Some(512 * mib)), Some("zstd:threads=4".into()));
    assert_eq!(listfile::thread_option_for("tar.zst", 32, Some(512 * mib)), Some("zstd:threads=8".into()));
    assert_eq!(listfile::thread_option_for("tar.xz", 1, Some(16 * gib)), None);
    assert_eq!(listfile::thread_option_for("tar.xz", 4, Some(16 * gib)), Some("xz:threads=4".into()));
    assert_eq!(listfile::thread_option_for("tar.xz", 32, Some(16 * gib)), Some("xz:threads=8".into()));
    assert_eq!(listfile::thread_option_for("tar.xz", 8, None), Some("xz:threads=8".into()));
    assert_eq!(listfile::thread_option_for("tar.xz", 8, Some(gib)), Some("xz:threads=4".into()));
    assert_eq!(listfile::thread_option_for("tar.xz", 8, Some(512 * mib)), Some("xz:threads=2".into()));
    assert_eq!(listfile::thread_option_for("tar.xz", 8, Some(200 * mib)), None);
}

#[test]
fn available_memory_is_read_from_meminfo() {
    let sample = "MemTotal:       16400120 kB\nMemAvailable:    1048576 kB\n";
    assert_eq!(listfile::parse_mem_available(sample), Some(1024 * 1024 * 1024));
    assert_eq!(listfile::parse_mem_available("MemTotal: 100 kB\n"), None);
}

#[test]
fn older_bsdtar_option_refusal_falls_back_once_when_nothing_written() {
    if crate::backend::sandboxprobe::skipped() || !tool("bsdtar", "--version")
        || std::thread::available_parallelism().map_or(1, usize::from) <= 1 { return; }
    let d = TestDir::new("arcfallback");
    let src = d.dir("src");
    std::fs::write(src.join("hello.txt"), b"hello multi").unwrap();
    let names = vec!["hello.txt".to_string()];
    let run_case = |script: &str, body: &str, format: &str| {
        let bin = d.script(script, body);
        let mut work = Work::new(d.path(), "arc").unwrap();
        let staged = work.dir.join(format!("archive.{format}"));
        let target = listfile::Target { format, staged: &staged, parent: &src, names: &names, skipped: &[] };
        let prog = bin.to_string_lossy().to_string();
        let prep = listfile::prepare_bsdtar(&prog, &target, &work).unwrap();
        let res = listfile::run_with_option_fallback(Some(&prog), prep, &target, &mut work, &NO_CANCEL);
        (res, staged.metadata().map(|m| m.len()).unwrap_or(0))
    };
    let (r1, sz1) = run_case(
        "src/fake-old-bsdtar",
        r#"#!/bin/sh
for a in "$@"; do [ "$a" = "--options" ] && { printf '%s\n' "bsdtar: Undefined option: \`zstd:threads'" >&2; exit 1; }; done
exec /usr/bin/bsdtar "$@"
"#,
        "tar.zst",
    );
    assert!(r1.is_ok() && sz1 > 0, "fallback without --options must succeed: {r1:?} {sz1}");
    let (r2, sz2) = run_case(
        "src/fake-zero-bsdtar",
        r#"#!/bin/sh
out=""; prev=""; has=0
for a in "$@"; do [ "$prev" = "-f" ] && out="$a"; [ "$a" = "--options" ] && has=1; prev="$a"; done
[ "$has" = 1 ] && { : > "$out"; echo 'bsdtar: Internal error initializing compression library: Invalid or unsupported options' >&2; exit 1; }
exec /usr/bin/bsdtar "$@"
"#,
        "tar.xz",
    );
    assert!(r2.is_ok() && sz2 > 0, "fallback after 0-byte staged file must succeed: {r2:?} {sz2}");
    let (r3, _) = run_case(
        "src/fake-partial-bsdtar",
        r#"#!/bin/sh
out=""; prev=""
for a in "$@"; do [ "$prev" = "-f" ] && out="$a"; prev="$a"; done
printf partial > "$out"
printf '%s\n' "bsdtar: Undefined option: \`zstd:threads'" >&2
exit 1
"#,
        "tar.zst",
    );
    assert!(r3.unwrap_err().msg.contains("Undefined option:"), "partial staged output must not retry");
}
