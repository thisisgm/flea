use super::*;

#[path = "print_cancel_tests.rs"]
mod cancel;

const TINY_JPG: &[u8] = &[
    0xFF, 0xD8, 0xFF, 0xC0, 0, 11, 8, 0, 16, 0, 16, 1, 1, 0x11, 0, 0xFF, 0xD9,
];

const OVERLAP_STUB: &str = r#"#!/bin/sh
set -eu
root=${FLEA_PRINT_TEST_ROOT:?}
case "$root" in /*) test -f "$root/.flea-test-sandbox" ;; *) exit 98 ;; esac
tool=${0##*/}
last=
for last do :; done
test "$tool" != pdftoppm || last=$last.png
case "$last" in png:/*|webp:/*|jpg:/*|pdf:/*) last=${last#*:} ;; esac
case "$last" in "$root"/*) ;; *) exit 97 ;; esac
read -r phase need < "$root/phase"
slot="$root/active-$phase.$$"
trap 'unlink "$slot" 2>/dev/null || :' EXIT
: > "$slot"
now_cs() { read -r up _ < /proc/uptime; c=${up#*.}; NOW=$((${up%.*} * 100 + ${c#0})); }
(
  "$root/bin/flock" -x 9
  n=0
  for p in "$root/active-$phase".*; do
    if test -e "$p"; then n=$((n + 1)); fi
  done
  printf '%s\n' "$n" >> "$root/peaks-$phase"
  if [ "$n" -ge "$need" ]; then : > "$root/met-$phase"; fi
) 9>> "$root/overlap.lock"
if [ "$need" -gt 1 ] && [ ! -e "$root/met-$phase" ]; then
  now_cs
  end=$((NOW + 250))
  while [ ! -e "$root/met-$phase" ]; do
    now_cs
    [ "$NOW" -lt "$end" ] || break
    sleep 0.01
  done
fi
unlink "$slot"
printf 'ok %s\n' "$tool" > "$last"
"#;

fn set_overlap_phase(dir: &TestDir, phase: &str, need: usize) {
    std::fs::write(dir.join("phase"), format!("{phase} {need}\n")).unwrap();
}

fn overlap_peak(dir: &TestDir, phase: &str) -> usize {
    std::fs::read_to_string(dir.join(&format!("peaks-{phase}")))
        .unwrap_or_default()
        .lines()
        .filter_map(|l| l.trim().parse::<usize>().ok())
        .max()
        .unwrap_or(0)
}

#[test]
fn convert_many_images_and_pdf_pages_overlap_by_counting() {
    let expected = std::thread::available_parallelism().map_or(1, |n| n.get().min(2));
    let mut rig = Rig::new(true);
    let stub = rig.dir.script("overlap-stub", OVERLAP_STUB);
    for tool in ["magick", "pdftoppm"] {
        let link = rig.dir.join(&format!("bin/{tool}"));
        std::fs::remove_file(&link).unwrap();
        std::os::unix::fs::symlink(&stub, &link).unwrap();
    }
    let imgs: Vec<_> = ["d.jpg", "a.jpg", "c.jpg", "b.jpg"]
        .into_iter()
        .map(|name| {
            let p = rig.dir.join(name);
            std::fs::write(&p, TINY_JPG).unwrap();
            p
        })
        .collect();
    set_overlap_phase(&rig.dir, "single", 1);
    let single = rig.ask(
        &format!(
            r#"{{"c":"convertbatch","requestId":90,"paths":["{}"],"format":"png","combine":false}}"#,
            imgs[0].display()
        ),
        "convertdone",
    );
    assert!(field_bool(single.last().unwrap(), "ok"), "{single:?}");
    let single_bwrap: Vec<_> = rig
        .calls()
        .lines()
        .filter(|l| l.starts_with("bwrap\0"))
        .map(str::to_owned)
        .collect();
    assert!(
        single_bwrap
            .iter()
            .all(|l| !l.contains("MAGICK_THREAD_LIMIT")),
        "single image keeps default threads"
    );

    set_overlap_phase(&rig.dir, "images", expected);
    let list = imgs
        .iter()
        .map(|p| format!(r#""{}""#, p.display()))
        .collect::<Vec<_>>()
        .join(",");
    let many = rig.ask(
        &format!(
            r#"{{"c":"convertbatch","requestId":91,"paths":[{list}],"format":"png","combine":false}}"#
        ),
        "convertdone",
    );
    let done = many.last().unwrap();
    assert!(field_bool(done, "ok"), "{many:?}");
    assert_eq!(
        crate::json::field_str_array(done, "paths"),
        [
            rig.dir.join("d (converted) copy.png").to_string_lossy(),
            rig.dir.join("a (converted).png").to_string_lossy(),
            rig.dir.join("c (converted).png").to_string_lossy(),
            rig.dir.join("b (converted).png").to_string_lossy(),
        ]
    );
    assert!(
        overlap_peak(&rig.dir, "images") >= expected,
        "images peak {} < {expected}",
        overlap_peak(&rig.dir, "images")
    );
    if expected >= 2 {
        assert!(
            rig.calls().lines().any(|l| {
                l.starts_with("bwrap\0") && l.contains("--setenv\0MAGICK_THREAD_LIMIT\x001")
            }),
            "parallel batch caps tool threads in jail"
        );
    }

    let pdf = rig.dir.file("doc.pdf", "%PDF");
    set_overlap_phase(&rig.dir, "pdf", expected);
    let pages = rig.ask(
        &format!(
            r#"{{"c":"convertbatch","requestId":92,"path":"{}","format":"png","pages":"1-3"}}"#,
            pdf.display()
        ),
        "convertdone",
    );
    let pdone = pages.last().unwrap();
    assert!(field_bool(pdone, "ok"), "{pages:?}");
    assert_eq!(
        crate::json::field_str_array(pdone, "paths"),
        [
            rig.dir.join("doc (page 1).png").to_string_lossy(),
            rig.dir.join("doc (page 2).png").to_string_lossy(),
            rig.dir.join("doc (page 3).png").to_string_lossy(),
        ]
    );
    assert!(
        overlap_peak(&rig.dir, "pdf") >= expected,
        "pdf peak {} < {expected}",
        overlap_peak(&rig.dir, "pdf")
    );
}

#[test]
fn convert_combined_pdf_joins_pages_side_by_side_and_falls_back_without_pdfunite() {
    let expected = std::thread::available_parallelism().map_or(1, |n| n.get().min(2));
    let mut rig = Rig::new(true);
    let stub = rig.dir.script("overlap-stub", OVERLAP_STUB);
    let link = rig.dir.join("bin/magick");
    std::fs::remove_file(&link).unwrap();
    std::os::unix::fs::symlink(&stub, &link).unwrap();
    let imgs: Vec<_> = ["first.jpg", "second.jpg", "third.jpg", "fourth.jpg"]
        .into_iter()
        .map(|name| {
            let p = rig.dir.join(name);
            std::fs::write(&p, TINY_JPG).unwrap();
            p
        })
        .collect();
    set_overlap_phase(&rig.dir, "joinpdf", expected);
    let list = imgs
        .iter()
        .map(|p| format!(r#""{}""#, p.display()))
        .collect::<Vec<_>>()
        .join(",");
    let replies = rig.ask(
        &format!(
            r#"{{"c":"convertbatch","requestId":93,"paths":[{list}],"format":"pdf","combine":true}}"#
        ),
        "convertdone",
    );
    let done = replies.last().unwrap();
    assert!(field_bool(done, "ok"), "{replies:?}");
    let out = rig.dir.join("first (converted).pdf");
    assert_eq!(
        crate::json::field_str_array(done, "paths"),
        [out.to_string_lossy()]
    );
    let peak = overlap_peak(&rig.dir, "joinpdf");
    assert!(peak >= expected, "joined pdf peak {peak} < {expected}");
    let unite: Vec<_> = rig
        .calls()
        .lines()
        .filter(|l| l.starts_with("pdfunite\0"))
        .map(str::to_owned)
        .collect();
    assert_eq!(unite.len(), 1, "pdfunite must join the per-page PDFs once");
    let joined = unite[0].as_str();
    let pos: Vec<_> = (0..4)
        .map(|n| {
            joined
                .find(&format!("page-{n}.pdf"))
                .expect("page in pdfunite")
        })
        .collect();
    assert!(
        pos.windows(2).all(|w| w[0] < w[1]),
        "pdfunite pages must keep selection order: {pos:?}"
    );

    // Without pdfunite on PATH, combine=true falls back to the single magick command.
    let mut fallback = Rig::with_magick(STUB);
    std::fs::remove_file(fallback.dir.join("bin/pdfunite")).unwrap();
    std::os::unix::fs::symlink("/bin/cat", fallback.dir.join("bin/cat")).unwrap();
    let a = fallback.dir.file("x.png", "first page\n");
    let b = fallback.dir.file("y.png", "second page\n");
    let fb = fallback.ask(
        &format!(
            r#"{{"c":"convertbatch","requestId":94,"paths":["{}","{}"],"format":"pdf","combine":true}}"#,
            a.display(),
            b.display()
        ),
        "convertdone",
    );
    assert!(field_bool(fb.last().unwrap(), "ok"), "{fb:?}");
    let body = std::fs::read_to_string(fallback.dir.join("x (converted).pdf")).unwrap();
    assert!(body.find("first page").unwrap() < body.find("second page").unwrap());
    assert!(
        fallback
            .calls()
            .lines()
            .all(|l| !l.starts_with("pdfunite\0")),
        "fallback must not invoke pdfunite"
    );
}

#[test]
fn convert_combined_pdf_rejects_truncated_and_short_pdfunite_and_cleans_up() {
    let replace_pdfunite = |rig: &Rig, name: &str, body: &str| {
        let stub = rig.dir.script(name, body);
        let link = rig.dir.join("bin/pdfunite");
        std::fs::remove_file(&link).unwrap();
        std::os::unix::fs::symlink(&stub, &link).unwrap();
    };
    let work_left = |dir: &std::path::Path| {
        std::fs::read_dir(dir).unwrap().flatten().any(|e| {
            e.file_name()
                .to_string_lossy()
                .starts_with(".flea-work-convert-")
        })
    };

    // Case 1: pdfunite writes a partial/truncated file and exits 0 (ENOSPC / /dev/full); pdfinfo rejects it.
    let mut rig = Rig::new(true);
    replace_pdfunite(
        &rig,
        "pdfunite-truncated",
        r#"#!/bin/sh
set -eu
last=
for last do :; done
printf '%s\n' '%PDF-1.4 truncated' > "$last"
exit 0
"#,
    );
    let imgs: Vec<_> = ["a.jpg", "b.jpg", "c.jpg"]
        .into_iter()
        .map(|n| rig.dir.file(n, n))
        .collect();
    let list = imgs
        .iter()
        .map(|p| format!(r#""{}""#, p.display()))
        .collect::<Vec<_>>()
        .join(",");
    let replies = rig.ask(
        &format!(
            r#"{{"c":"convertbatch","requestId":95,"paths":[{list}],"format":"pdf","combine":true}}"#
        ),
        "convertdone",
    );
    let done = replies.last().unwrap();
    assert!(
        !field_bool(done, "ok"),
        "truncated pdfunite must fail: {replies:?}"
    );
    assert!(
        crate::json::field_str_array(done, "paths").is_empty(),
        "broken PDF must not publish: {done}"
    );
    assert!(
        !rig.dir.join("a (converted).pdf").exists(),
        "broken PDF file must not exist"
    );
    assert!(
        !work_left(rig.dir.path()),
        "temp work dir must be cleaned up after rejection"
    );
    assert!(
        rig.calls().lines().any(|l| l.starts_with("pdfinfo\0")),
        "pdfinfo must verify joined output"
    );

    // Case 2: pdfunite exits 0 with a readable PDF missing pages (2 instead of 3).
    replace_pdfunite(
        &rig,
        "pdfunite-short",
        r#"#!/bin/sh
set -eu
last=
for last do :; done
printf 'Pages: 2\n' > "$last"
exit 0
"#,
    );
    let short = rig.ask(
        &format!(
            r#"{{"c":"convertbatch","requestId":96,"paths":[{list}],"format":"pdf","combine":true}}"#
        ),
        "convertdone",
    );
    let sdone = short.last().unwrap();
    assert!(
        !field_bool(sdone, "ok"),
        "short page count must fail: {short:?}"
    );
    assert!(
        field_str(sdone, "err")
            .unwrap_or_default()
            .contains("2 pages instead of 3"),
        "{sdone}"
    );
    assert!(
        !rig.dir.join("a (converted).pdf").exists(),
        "short PDF must not publish"
    );
    assert!(
        !work_left(rig.dir.path()),
        "temp work dir must be cleaned up after mismatch"
    );

    // Case 3: without pdfinfo, combine=true falls back to single magick even when pdfunite is present.
    let mut no_info = Rig::with_magick(STUB);
    std::fs::remove_file(no_info.dir.join("bin/pdfinfo")).unwrap();
    std::os::unix::fs::symlink("/bin/cat", no_info.dir.join("bin/cat")).unwrap();
    let x = no_info.dir.file("x.png", "p1\n");
    let y = no_info.dir.file("y.png", "p2\n");
    let fb = no_info.ask(
        &format!(
            r#"{{"c":"convertbatch","requestId":97,"paths":["{}","{}"],"format":"pdf","combine":true}}"#,
            x.display(),
            y.display()
        ),
        "convertdone",
    );
    assert!(field_bool(fb.last().unwrap(), "ok"), "{fb:?}");
    assert!(
        no_info
            .calls()
            .lines()
            .all(|l| !l.starts_with("pdfunite\0")),
        "missing pdfinfo must fall back"
    );
}
