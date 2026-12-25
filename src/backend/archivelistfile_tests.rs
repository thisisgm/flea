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
