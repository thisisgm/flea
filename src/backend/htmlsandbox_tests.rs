// The page's files reach the jail as the descriptors the scan checked, so nothing done to their names afterwards counts.
use super::*;
use crate::backend::{jail, sandbox, sandboxprobe, testdir::TestDir};
use std::io::{Read, Seek};
use std::process::Stdio;

// A page naming a picture with no known ending and a style sheet, both of which the scan reads before the jail does.
fn site(tag: &str) -> (TestDir, Vec<Asset>) {
    let root = TestDir::new(tag);
    let site = root.dir("site");
    root.dir("work");
    std::fs::write(root.join("work/input.html"), "page").unwrap();
    std::fs::write(root.join("secret"), "root:x:0:0").unwrap();
    std::fs::write(site.join("640"), PICTURE).unwrap();
    std::fs::write(site.join("a.css"), STYLE).unwrap();
    let page = b"<link rel=stylesheet href=a.css><img src=640>";
    let assets = assets::of(page, &site);
    assert_eq!(assets.len(), 2);
    for name in ["640", "a.css"] {
        std::fs::remove_file(site.join(name)).unwrap();
        std::os::unix::fs::symlink(root.join("secret"), site.join(name)).unwrap();
    }
    (root, assets)
}

const PICTURE: &str = "GIF89a\x02\x00\x02\x00\x00\x00\x00;";
const STYLE: &str = "b { color: red }";

#[test]
fn a_link_swapped_in_after_the_scan_leaves_the_checked_file_held() {
    let (root, assets) = site("htmlsandbox-held");
    let argv = wrap_html(
        &[],
        Path::new("/site/index.html"),
        &root.join("work"),
        &assets,
    );
    let inside = root.join("site").exact_text().into_owned();
    assert!(!argv.iter().any(|word| word.starts_with(&inside)));
    for (asset, wanted) in assets.iter().zip([STYLE, PICTURE]) {
        let mut held = &asset.held;
        assert!(held.as_raw_fd() > sandbox::STATUS_FD);
        assert_eq!(held.stream_position().unwrap(), 0);
        let mut text = String::new();
        held.read_to_string(&mut text).unwrap();
        assert_eq!(text, wanted);
    }
}

#[test]
fn a_link_swapped_in_between_the_scan_and_the_mount_shows_the_page_nothing_new() {
    if sandboxprobe::skipped() {
        return;
    }
    let (root, assets) = site("htmlsandbox-swap");
    let fds = assets
        .iter()
        .map(|asset| asset.held.as_raw_fd().to_string())
        .collect::<Vec<_>>()
        .join(" ");
    let script = format!(
        "cat /page/a.css /page/640; echo; ls /page; for fd in {fds}; do test ! -e /proc/self/fd/$fd || echo leaked:$fd; done; echo fds-ok; (: > /page/640) 2>/dev/null || echo kept"
    );
    let inner = ["/usr/bin/sh", "-c", script.as_str()].map(String::from);
    let page = Path::new("/site/index.html");
    let mut argv = wrap_html(&inner, page, &root.join("work"), &assets);
    sandbox::add_status(&mut argv, inner.len());
    let mut jailed = jail::spawn_jailed(&argv, |cmd| {
        cmd.stdin(Stdio::null()).stdout(Stdio::piped());
        lend_assets(cmd, &assets);
    })
    .unwrap();
    drop(assets);
    let mut said = String::new();
    let mut out = jailed.child.stdout.take().unwrap();
    out.read_to_string(&mut said).unwrap();
    assert!(jailed.child.wait().unwrap().success());
    // None of the lent asset descriptors remain open in the jailed child.
    let wanted = format!("{STYLE}{PICTURE}\n640\na.css\nindex.html\nfds-ok\nkept\n");
    assert_eq!(said, wanted);
}

#[test]
fn a_file_that_grows_after_the_scan_does_not_end_the_page() {
    if sandboxprobe::skipped() {
        return;
    }
    let root = TestDir::new("htmlsandbox-grown");
    root.dir("work");
    std::fs::write(root.join("work/input.html"), "page").unwrap();
    std::fs::write(root.join("clip.mp4"), "x").unwrap();
    let assets = assets::of(b"<video src=clip.mp4>", root.path());
    assert_eq!(assets.len(), 1);
    let grown = assets::MAX_ASSET_TOTAL + 1;
    let clip = root.join("clip.mp4");
    let file = std::fs::File::options().write(true).open(clip).unwrap();
    file.set_len(grown).unwrap();
    let inner = ["/usr/bin/cat", "/page/index.html"].map(String::from);
    let page = Path::new("/site/index.html");
    let mut argv = wrap_html(&inner, page, &root.join("work"), &assets);
    sandbox::add_status(&mut argv, inner.len());
    let mut jailed = jail::spawn_jailed(&argv, |cmd| {
        cmd.stdin(Stdio::null()).stdout(Stdio::null());
        lend_assets(cmd, &assets);
    })
    .unwrap();
    assert!(jailed.child.wait().unwrap().success());
}
