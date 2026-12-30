use super::*;

const PRINT_CANCEL_WAIT: Duration = Duration::from_secs(5);
const PRINT_CANCEL_POLL: Duration = Duration::from_millis(5);
const THREE_FRAME_MAGICK: &str = r#"#!/bin/sh
set -eu
root=${FLEA_PRINT_TEST_ROOT:?}
case "$root" in /*) test -f "$root/.flea-test-sandbox" ;; *) exit 98 ;; esac
(
 "$root/bin/flock" -x 9
 printf '%s\0' magick-stub "$@"
 printf '\n'
) 9>> "$root/calls" >&9
last=
for last do :; done
last=${last#png:}
case "$last" in "$root"/*.png) ;; *) exit 97 ;; esac
set -C
for frame in 0 1 2; do
 printf 'frame %s\n' "$frame" > "${last%.png}-$frame.png"
done
"#;

#[test]
fn print_r3_cancelled_stderr_is_an_ordinary_refusal() {
    let mut rig = Rig::new(true);
    let first = rig.dir.file("first.pdf", "%PDF first");
    let middle = rig.dir.file("stderr-cancelled.pdf", "%PDF middle");
    let last = rig.dir.file("last.pdf", "%PDF last");
    let command = format!(r#"{{"c":"print","requestId":74,"paths":["{}","{}","{}"],"printer":"Brother"}}"#, first.display(), middle.display(), last.display());
    let replies = rig.ask(&command, "printdone");
    let results: Vec<_> = replies.iter().filter(|line| field_str(line, "t").as_deref() == Some("printed")).collect();
    assert_eq!(results.len(), 3, "a tool's stderr must not cancel the batch: {replies:?}");
    assert_eq!(results.iter().map(|line| field_bool(line, "ok")).collect::<Vec<_>>(), [true, false, true]);
    assert_eq!(field_str(results[1], "path").as_deref(), middle.to_str());
    assert_eq!(field_str(results[2], "path").as_deref(), last.to_str());
    let refusal = "stderr-cancelled.pdf was not printed: cancelled.";
    assert_eq!(field_str(results[1], "message").as_deref(), Some(refusal));
    let done = replies.last().unwrap();
    assert!(!field_bool(done, "ok"));
    assert_eq!(field_usize(done, "sent"), Some(2));
    assert_eq!(field_str(done, "err").as_deref(), Some(refusal));
    let calls = rig.calls();
    let lp: Vec<_> = calls.lines().filter(|line| line.starts_with("lp\0")).collect();
    assert_eq!(lp.len(), 3);
    assert!(lp[2].contains(last.to_str().unwrap()));
}

#[test]
fn print_r3_cancelled_last_file_has_no_refusal() {
    for count in [1, 3] {
        let mut rig = Rig::new(true);
        let paths: Vec<_> = (0..count).map(|n| {
            rig.dir.file(&if n + 1 == count { "hold.pdf".into() } else { format!("file-{n}.pdf") }, "%PDF fixture")
        }).collect();
        let sources: Vec<_> = paths.iter().map(|path| path.display().to_string()).collect();
        rig.send(&format!(r#"{{"c":"print","requestId":75,"paths":{},"printer":"Brother"}}"#, crate::json::string_array(&sources)));
        let entered = rig.dir.join("lp-held");
        let end = Instant::now() + PRINT_CANCEL_WAIT;
        while !entered.is_file() && Instant::now() < end {
            std::thread::sleep(PRINT_CANCEL_POLL);
        }
        assert!(entered.is_file(), "the last file reached lp before cancellation");
        rig.send(r#"{"c":"quit"}"#);
        let replies = rig.until("printdone");
        let done = replies.last().unwrap();
        assert_eq!(field_str(done, "err").as_deref(), Some("cancelled"), "last file of {count}: {replies:?}");
        assert!(!field_bool(done, "ok"));
        assert_eq!(field_usize(done, "sent"), Some(count - 1));
        let results: Vec<_> = replies.iter().filter(|line| field_str(line, "t").as_deref() == Some("printed")).collect();
        assert_eq!(results.len(), count - 1, "a user cancellation must not emit a refusal: {replies:?}");
        assert!(results.iter().all(|line| field_bool(line, "ok")));
        assert!(replies.iter().all(|line| !line.contains("was not printed")), "cancellation is not a refusal: {replies:?}");
        let calls = rig.calls();
        let lp: Vec<_> = calls.lines().filter(|line| line.starts_with("lp\0")).collect();
        assert_eq!(lp.len(), count);
        assert!(lp.last().unwrap().contains(paths.last().unwrap().to_str().unwrap()));
    }
}

#[test]
fn print_cancelled_middle_file_stops_batch() {
    let mut rig = Rig::new(true);
    let first = rig.dir.file("first.pdf", "%PDF first");
    let middle = rig.dir.file("hold.pdf", "%PDF middle");
    let last = rig.dir.file("last.pdf", "%PDF last");
    rig.send(&format!(r#"{{"c":"print","requestId":73,"paths":["{}","{}","{}"],"printer":"Brother"}}"#, first.display(), middle.display(), last.display()));
    let entered = rig.dir.join("lp-held");
    let end = Instant::now() + PRINT_CANCEL_WAIT;
    while !entered.is_file() && Instant::now() < end {
        std::thread::sleep(PRINT_CANCEL_POLL);
    }
    assert!(entered.is_file(), "the second file reached lp before cancellation");
    rig.send(r#"{"c":"quit"}"#);
    let replies = rig.until("printdone");
    let done = replies.last().unwrap();
    assert_eq!(field_str(done, "err").as_deref(), Some("cancelled"), "{replies:?}");
    assert!(!field_bool(done, "ok"));
    assert_eq!(field_usize(done, "sent"), Some(1));
    let results: Vec<_> = replies.iter().filter(|line| field_str(line, "t").as_deref() == Some("printed")).collect();
    assert_eq!(results.len(), 1, "cancellation must produce no refusal or receipt for the third file");
    assert_eq!(field_str(results[0], "path").as_deref(), first.to_str());
    assert!(field_bool(results[0], "ok"));
    assert!(replies.iter().all(|line| !line.contains("was not printed")), "cancellation is not a refusal");
    let calls = rig.calls();
    let lp: Vec<_> = calls.lines().filter(|line| line.starts_with("lp\0")).collect();
    assert_eq!(lp.len(), 2);
    assert!(lp[0].contains(first.to_str().unwrap()));
    assert!(lp[1].contains(middle.to_str().unwrap()));
    assert!(lp.iter().all(|line| !line.contains(last.to_str().unwrap())), "the third file never reaches lp");
}

#[test]
fn adv_e_r1_print_reports_every_file_after_a_middle_refusal() {
    let mut rig = Rig::new(true);
    let first = rig.dir.file("first.pdf", "%PDF first");
    let refused = rig.dir.file("refuse.pdf", "%PDF middle");
    let last = rig.dir.file("last.pdf", "%PDF last");
    let command = format!(r#"{{"c":"print","requestId":71,"paths":["{}","{}","{}"],"printer":"Brother"}}"#, first.display(), refused.display(), last.display());
    let replies = rig.ask(&command, "printdone");
    let results: Vec<_> = replies.iter().filter(|line| field_str(line, "t").as_deref() == Some("printed")).collect();
    assert_eq!(results.len(), 3, "each selected file needs a result: {replies:?}");
    for (line, path) in results.iter().zip([&first, &refused, &last]) {
        assert_eq!(field_str(line, "path").as_deref(), path.to_str());
    }
    assert_eq!(results.iter().map(|line| field_bool(line, "ok")).collect::<Vec<_>>(), [true, false, true]);
    assert_eq!(field_str(results[1], "message").as_deref(), Some("refuse.pdf was not printed: printer is paused."));
    let done = replies.last().unwrap();
    assert!(!field_bool(done, "ok"));
    assert_eq!(field_usize(done, "sent"), Some(2));
    assert!(field_str(done, "err").unwrap().contains("printer is paused"));
    let calls = rig.calls();
    let lp: Vec<_> = calls.lines().filter(|line| line.starts_with("lp\0")).collect();
    assert_eq!(lp.len(), 3);
    assert!(lp[2].contains(last.to_str().unwrap()));
}

#[test]
fn adv_e_r1_three_frame_tiff_keeps_one_progress_total() {
    let mut rig = Rig::with_magick(THREE_FRAME_MAGICK);
    let source = rig.dir.file("three.tiff", "three-frame TIFF stub input\n");
    let replies = rig.ask(&format!(r#"{{"c":"convertbatch","requestId":72,"path":"{}","format":"png"}}"#, source.display()), "convertdone");
    let done = replies.last().unwrap();
    assert!(field_bool(done, "ok"), "{replies:?}");
    let outputs = crate::json::field_str_array(done, "paths");
    assert_eq!(outputs.len(), 3, "every TIFF frame is published");
    for (frame, path) in outputs.iter().enumerate() {
        rig.dir.assert_contains(std::path::Path::new(path));
        assert_eq!(std::fs::read_to_string(path).unwrap(), format!("frame {frame}\n"));
    }
    assert!(rig.calls().lines().any(|line| line.starts_with("magick-stub\0")), "the private Magick stub must run");
    let progress: Vec<_> = replies.iter().filter(|line| field_str(line, "t").as_deref() == Some("convertprogress"))
        .map(|line| (field_usize(line, "done").unwrap(), field_usize(line, "total").unwrap())).collect();
    println!("three-frame TIFF progress (done,total): {progress:?}");
    assert!(progress.len() >= 3, "conversion and publication both report progress");
    let total = progress[0].1;
    assert!(total > 0 && progress.iter().all(|(done, count)| *count == total && *done <= total), "one fixed total: {progress:?}");
    assert!(progress.windows(2).all(|pair| pair[0].0 <= pair[1].0), "progress never regresses");
    assert_eq!(progress.last().unwrap().0, total, "successful publication completes the job");
}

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
phase=$(cat "$root/phase")
slot="$root/active-$phase.$$"
: > "$slot"
i=0
while [ "$i" -lt 40 ]; do
  set -- "$root/active-$phase".*
  if [ "$#" -ge 2 ]; then
    printf '%s\n' "$#" >> "$root/peaks-$phase"
    break
  fi
  sleep 0.01
  i=$((i + 1))
done
set -- "$root/active-$phase".*
printf '%s\n' "$#" >> "$root/peaks-$phase"
unlink "$slot"
printf 'ok %s\n' "$tool" > "$last"
"#;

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
    let peak = |dir: &TestDir, phase: &str| -> usize {
        std::fs::read_to_string(dir.join(&format!("peaks-{phase}")))
            .unwrap_or_default()
            .lines()
            .filter_map(|l| l.trim().parse::<usize>().ok())
            .max()
            .unwrap_or(0)
    };
    let tiny_jpg: &[u8] = &[0xFF, 0xD8, 0xFF, 0xC0, 0, 11, 8, 0, 16, 0, 16, 1, 1, 0x11, 0, 0xFF, 0xD9];
    let imgs: Vec<_> = ["d.jpg", "a.jpg", "c.jpg", "b.jpg"].into_iter().map(|name| {
        let p = rig.dir.join(name); std::fs::write(&p, tiny_jpg).unwrap(); p
    }).collect();
    std::fs::write(rig.dir.join("phase"), "single").unwrap();
    let single = rig.ask(
        &format!(r#"{{"c":"convertbatch","requestId":90,"paths":["{}"],"format":"png","combine":false}}"#, imgs[0].display()),
        "convertdone",
    );
    assert!(field_bool(single.last().unwrap(), "ok"), "{single:?}");
    let single_bwrap: Vec<_> = rig.calls().lines().filter(|l| l.starts_with("bwrap\0")).map(str::to_owned).collect();
    assert!(single_bwrap.iter().all(|l| !l.contains("MAGICK_THREAD_LIMIT")), "single image keeps default threads");

    std::fs::write(rig.dir.join("phase"), "images").unwrap();
    let list = imgs.iter().map(|p| format!(r#""{}""#, p.display())).collect::<Vec<_>>().join(",");
    let many = rig.ask(
        &format!(r#"{{"c":"convertbatch","requestId":91,"paths":[{list}],"format":"png","combine":false}}"#),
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
    assert!(peak(&rig.dir, "images") >= expected, "images peak {} < {expected}", peak(&rig.dir, "images"));
    if expected >= 2 {
        assert!(
            rig.calls().lines().any(|l| l.starts_with("bwrap\0") && l.contains("--setenv\0MAGICK_THREAD_LIMIT\x001")),
            "parallel batch caps tool threads in jail"
        );
    }

    let pdf = rig.dir.file("doc.pdf", "%PDF");
    std::fs::write(rig.dir.join("phase"), "pdf").unwrap();
    let pages = rig.ask(
        &format!(r#"{{"c":"convertbatch","requestId":92,"path":"{}","format":"png","pages":"1-3"}}"#, pdf.display()),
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
    assert!(peak(&rig.dir, "pdf") >= expected, "pdf peak {} < {expected}", peak(&rig.dir, "pdf"));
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
        .map(|name| rig.dir.file(name, name))
        .collect();
    std::fs::write(rig.dir.join("phase"), "joinpdf").unwrap();
    let list = imgs.iter().map(|p| format!(r#""{}""#, p.display())).collect::<Vec<_>>().join(",");
    let replies = rig.ask(
        &format!(r#"{{"c":"convertbatch","requestId":93,"paths":[{list}],"format":"pdf","combine":true}}"#),
        "convertdone",
    );
    let done = replies.last().unwrap();
    assert!(field_bool(done, "ok"), "{replies:?}");
    let out = rig.dir.join("first (converted).pdf");
    assert_eq!(crate::json::field_str_array(done, "paths"), [out.to_string_lossy()]);
    let peak = std::fs::read_to_string(rig.dir.join("peaks-joinpdf"))
        .unwrap_or_default()
        .lines()
        .filter_map(|l| l.trim().parse::<usize>().ok())
        .max()
        .unwrap_or(0);
    assert!(peak >= expected, "joined pdf peak {peak} < {expected}");
    let unite: Vec<_> = rig.calls().lines().filter(|l| l.starts_with("pdfunite\0")).map(str::to_owned).collect();
    assert_eq!(unite.len(), 1, "pdfunite must join the per-page PDFs once");
    let joined = unite[0].as_str();
    let pos: Vec<_> = (0..4).map(|n| joined.find(&format!("page-{n}.pdf")).expect("page in pdfunite")).collect();
    assert!(pos.windows(2).all(|w| w[0] < w[1]), "pdfunite pages must keep selection order: {pos:?}");

    // Without pdfunite on PATH, combine=true falls back to the single magick command.
    let mut fallback = Rig::with_magick(STUB);
    std::fs::remove_file(fallback.dir.join("bin/pdfunite")).unwrap();
    std::os::unix::fs::symlink("/bin/cat", fallback.dir.join("bin/cat")).unwrap();
    let a = fallback.dir.file("x.png", "first page\n");
    let b = fallback.dir.file("y.png", "second page\n");
    let fb = fallback.ask(
        &format!(r#"{{"c":"convertbatch","requestId":94,"paths":["{}","{}"],"format":"pdf","combine":true}}"#, a.display(), b.display()),
        "convertdone",
    );
    assert!(field_bool(fb.last().unwrap(), "ok"), "{fb:?}");
    let body = std::fs::read_to_string(fallback.dir.join("x (converted).pdf")).unwrap();
    assert!(body.find("first page").unwrap() < body.find("second page").unwrap());
    assert!(fallback.calls().lines().all(|l| !l.starts_with("pdfunite\0")), "fallback must not invoke pdfunite");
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
            e.file_name().to_string_lossy().starts_with(".flea-work-convert-")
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
    let imgs: Vec<_> = ["a.jpg", "b.jpg", "c.jpg"].into_iter().map(|n| rig.dir.file(n, n)).collect();
    let list = imgs.iter().map(|p| format!(r#""{}""#, p.display())).collect::<Vec<_>>().join(",");
    let replies = rig.ask(
        &format!(r#"{{"c":"convertbatch","requestId":95,"paths":[{list}],"format":"pdf","combine":true}}"#),
        "convertdone",
    );
    let done = replies.last().unwrap();
    assert!(!field_bool(done, "ok"), "truncated pdfunite must fail: {replies:?}");
    assert!(crate::json::field_str_array(done, "paths").is_empty(), "broken PDF must not publish: {done}");
    assert!(!rig.dir.join("a (converted).pdf").exists(), "broken PDF file must not exist");
    assert!(!work_left(rig.dir.path()), "temp work dir must be cleaned up after rejection");
    assert!(rig.calls().lines().any(|l| l.starts_with("pdfinfo\0")), "pdfinfo must verify joined output");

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
        &format!(r#"{{"c":"convertbatch","requestId":96,"paths":[{list}],"format":"pdf","combine":true}}"#),
        "convertdone",
    );
    let sdone = short.last().unwrap();
    assert!(!field_bool(sdone, "ok"), "short page count must fail: {short:?}");
    assert!(field_str(sdone, "err").unwrap_or_default().contains("2 pages instead of 3"), "{sdone}");
    assert!(!rig.dir.join("a (converted).pdf").exists(), "short PDF must not publish");
    assert!(!work_left(rig.dir.path()), "temp work dir must be cleaned up after mismatch");

    // Case 3: without pdfinfo, combine=true falls back to single magick even when pdfunite is present.
    let mut no_info = Rig::with_magick(STUB);
    std::fs::remove_file(no_info.dir.join("bin/pdfinfo")).unwrap();
    std::os::unix::fs::symlink("/bin/cat", no_info.dir.join("bin/cat")).unwrap();
    let x = no_info.dir.file("x.png", "p1\n");
    let y = no_info.dir.file("y.png", "p2\n");
    let fb = no_info.ask(
        &format!(r#"{{"c":"convertbatch","requestId":97,"paths":["{}","{}"],"format":"pdf","combine":true}}"#, x.display(), y.display()),
        "convertdone",
    );
    assert!(field_bool(fb.last().unwrap(), "ok"), "{fb:?}");
    assert!(no_info.calls().lines().all(|l| !l.starts_with("pdfunite\0")), "missing pdfinfo must fall back");
}
