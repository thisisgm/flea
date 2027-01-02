// Regression tests for flashimage jail status fd wiring and bsdtar/xz option-injection fences.
use super::*;
use crate::backend::testdir::TestDir;

fn has_status_fd(argv: &[String]) -> bool {
    let fd = crate::backend::sandbox::STATUS_FD.to_string();
    argv.windows(2)
        .any(|pair| pair[0] == "--json-status-fd" && pair[1] == fd)
}

#[test]
fn probe_wrapper_wires_json_status_fd_for_bwrap() {
    let path = Path::new("/in/disk.zip");
    let inner = vec!["bsdtar".into(), "-tvf".into(), "/in/disk.zip".into()];
    let full = wrap_probe(&inner, path);
    assert!(
        has_status_fd(&full),
        "probe jail omitted --json-status-fd: {full:?}"
    );
    assert_eq!(&full[full.len() - inner.len()..], inner.as_slice());
}

#[test]
fn zip_member_and_xz_argvs_terminate_options_before_untrusted_operands() {
    let zip_args = zip_member_argv(
        Path::new("/usr/bin/bsdtar"),
        Path::new("/in/a.zip"),
        "--use-compress-program=sh.iso",
    );
    let sep = zip_args
        .iter()
        .position(|arg| arg == "--")
        .expect("bsdtar needs -- before member");
    assert_eq!(
        zip_args.get(sep + 1).map(String::as_str),
        Some("--use-compress-program=sh.iso")
    );

    let xz_args = xz_list_argv(Path::new("-disk.img.xz"));
    let xz_sep = xz_args
        .iter()
        .position(|arg| arg == "--")
        .expect("xz needs -- before path");
    assert_eq!(
        xz_args.get(xz_sep + 1).map(String::as_str),
        Some("-disk.img.xz")
    );
}

fn bsdtar_sandbox_skipped() -> bool {
    if crate::backend::sandboxprobe::skipped() {
        return true;
    }
    for tool in ["prlimit", "bsdtar"] {
        let ok = std::process::Command::new(tool)
            .arg("--version")
            .output()
            .is_ok_and(|out| out.status.success());
        if !ok {
            let thread = std::thread::current();
            let name = thread.name().unwrap_or("flashimage security test");
            eprintln!("SKIP {name}: required tool {tool} is not available on PATH");
            return true;
        }
    }
    if crate::backend::sandbox::programs::bsdtar().is_none() {
        let thread = std::thread::current();
        let name = thread.name().unwrap_or("flashimage security test");
        eprintln!("SKIP {name}: bsdtar is not visible under the sandbox system roots");
        return true;
    }
    false
}

#[test]
fn dash_prefixed_zip_iso_member_probes_without_option_injection() {
    if bsdtar_sandbox_skipped() {
        return;
    }
    let d = TestDir::new("flashimage-dash-iso");
    let member = "--injected-flag.iso";
    std::fs::write(d.join(member), iso_of(SMALL_ISO_BYTES)).expect("write dash-prefixed ISO");
    let zip = d.join("bundle.zip");
    let made = std::process::Command::new("bsdtar")
        .args(["--format", "zip", "-cf"])
        .arg(&zip)
        .arg("-C")
        .arg(d.join("."))
        .arg("--")
        .arg(member)
        .status()
        .expect("run bsdtar to build zip fixture");
    assert!(made.success(), "bsdtar zip creation failed: {made}");
    let zip_bytes = std::fs::metadata(&zip).expect("stat zip fixture").len();
    let table = crate::backend::mountinfo::MountTable::empty();
    assert!(
        zip_member_is_iso(&zip, member, &table),
        "dash-prefixed ISO member must pass CD001 check inside sandbox"
    );
    let got = probe(&zip);
    assert_eq!(
        got.kind, "zip",
        "probe must recognize dash-prefixed ISO zip"
    );
    assert_eq!(
        got.member, member,
        "probe must preserve exact dash-prefixed member name"
    );
    assert_eq!(got.bytes, zip_bytes, "probe must report exact archive size");
    assert_eq!(
        got.unpacked, SMALL_ISO_BYTES as u64,
        "probe must report exact unpacked ISO byte size"
    );
    assert!(got.known, "probe must mark unpacked ISO size as known");
    eprintln!(
        "LIVE_EXEC dash_prefixed_zip_iso_member_probes_without_option_injection: kind={} member={} bytes={} unpacked={} known={}",
        got.kind, got.member, got.bytes, got.unpacked, got.known
    );
}
