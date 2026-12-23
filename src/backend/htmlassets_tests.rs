use super::*;
use crate::backend::{fifotest, testdir::TestDir};

fn names(page: &str, folder: &Path) -> Vec<String> {
    of(page.as_bytes(), folder)
        .iter()
        .map(|asset| asset.at.display().to_string())
        .collect()
}

#[test]
fn a_page_sees_what_it_names_and_nothing_beside_it() {
    let root = TestDir::new("htmlassets");
    let site = root.dir("site");
    for folder in ["site/css", "site/img", "site/.git", "private"] {
        root.dir(folder);
    }
    let write = |name: &str, body: &str| std::fs::write(root.join(name), body).unwrap();
    for name in [
        "img/a b.png",
        "img/two.webp",
        "img/two@2x.webp",
        "img/bg.jpg",
        "font.woff2",
        "clip.mp4",
        "poster.gif",
        "in.svg",
    ] {
        write(&format!("site/{name}"), "x");
    }
    write("site/css/main.css", "@import 'more.css'; @font-face { src: URL( \"../font.woff2\" ) } b { background: url(../img/bg.jpg) }");
    write(
        "site/css/more.css",
        "@import url(main.css); i { background: url('../../private/out.png') }",
    );
    for name in [
        "site/passwords.kdbx",
        "site/notes.txt",
        "site/.env",
        "site/unnamed.png",
        "site/.git/x.png",
        "private/out.png",
    ] {
        write(name, "secret");
    }
    std::os::unix::fs::symlink(root.join("private/out.png"), site.join("link.png")).unwrap();
    std::os::unix::fs::symlink(".env", site.join("env.png")).unwrap();
    std::os::unix::fs::symlink("notes.txt", site.join("notes.png")).unwrap();
    let page = r#"<link rel=stylesheet href="css/main.css?v=3"><IMG SRC='img\a%20b.png'><img srcset="img/two.webp 1x, img/two@2x.webp 2x">
        <video src=clip.mp4 poster = "poster.gif"></video><p style="background:url(&quot;in.svg#x&quot;)">
        <a href="passwords.kdbx">k</a><img src="notes.txt"><img src=".env"><img src=".git/x.png"><img src="link.png"><img src="env.png"><img src="notes.png">
        <img src="../private/out.png"><img src="/etc/passwd"><img src="https://example.org/a.png"><img src="file:///etc/passwd"><img src="missing.png">"#;
    let mut seen = names(page, &site);
    seen.sort();
    assert_eq!(
        seen,
        [
            "clip.mp4",
            "css/main.css",
            "css/more.css",
            "font.woff2",
            "img/a b.png",
            "img/bg.jpg",
            "img/two.webp",
            "img/two@2x.webp",
            "in.svg",
            "poster.gif"
        ]
    );
}

#[test]
fn a_base_moves_the_page_and_a_picture_without_an_ending_is_known_by_its_bytes() {
    let root = TestDir::new("htmlassets-base");
    root.dir("files");
    std::fs::write(
        root.join("files/640"),
        b"GIF89a\x02\x00\x02\x00\x00\x00\x00;",
    )
    .unwrap();
    std::fs::write(root.join("files/key"), "-----BEGIN PRIVATE KEY-----").unwrap();
    let page = r#"<base href="files/index.html"><img src="640"><img src="key">"#;
    assert_eq!(names(page, root.path()), ["files/640"]);
    assert_eq!(
        names(r#"<base href="files/"><img src=640>"#, root.path()),
        ["files/640"]
    );
    assert!(names(r#"<!-- <base href="files/"> --><img src=640>"#, root.path()).is_empty());
    assert!(names(r#"<!-- <base href="files/"><img src=640>"#, root.path()).is_empty());
    assert!(names(r#"<baseline href="files/"><img src=640>"#, root.path()).is_empty());
    for page in [
        r#"<!-- <base href="old/"> --><base target="_blank"><base href="files/"><img src=640>"#,
        r#"<!--><BASE HREF="files/"><img src=640>"#,
        r#"<!---><base href="files/"><img src=640>"#,
        r#"<!-- x --!><base href="files/"><img src=640>"#,
    ] {
        assert_eq!(names(page, root.path()), ["files/640"], "{page}");
    }
}

#[test]
fn a_page_naming_thousands_of_files_gets_the_first_of_them() {
    let root = TestDir::new("htmlassets-many");
    let mut page = String::new();
    for n in 0..MAX_ASSETS + 20 {
        std::fs::write(root.join(&format!("{n}.png")), "x").unwrap();
        page.push_str(&format!("<img src={n}.png>"));
    }
    assert_eq!(names(&page, root.path()).len(), MAX_ASSETS);
    let dead: String = (0..200_000)
        .map(|n| format!("<img src=no{n}.png>"))
        .collect();
    assert!(names(&dead, root.path()).is_empty());
    // Every one of these is unclosed, so an unbounded read would pass over the megabyte each time.
    let started = std::time::Instant::now();
    assert!(names(&"url(".repeat(250_000), root.path()).is_empty());
    assert!(started.elapsed() < std::time::Duration::from_secs(5));
}

// Text cut anywhere, or in no encoding at all, is read without a panic.
#[test]
fn odd_markup_is_read_to_its_end() {
    for page in [
        "src=",
        "é=src=\"é",
        "<base",
        "<base href",
        "url(",
        "@import",
        "style=\"url(&#xZZ;&",
        "=",
        "&;=&amp",
        "\u{1F600}src='\u{1F600}",
    ] {
        assert!(names(page, Path::new("/nonexistent")).is_empty());
        attributes(page, DRAWN_HREFS);
        urls(page);
        base_of(page);
    }
    assert_eq!(unescaped("a&amp;b&#39;c&#x64;&none;"), "a&b'cd&none;");
}

// CSS Syntax 3: up to six hex digits and one whitespace after them, or the next character as it is.
#[test]
fn css_escapes_are_decoded_before_the_file_is_looked_for() {
    for (css, address) in [
        (r#"url("my\20 image.png")"#, "my image.png"),
        (r#"url("my\000020image.png")"#, "my image.png"),
        ("url(my\\20\r\nimage.png)", "my image.png"),
        (r"url(my\ image\(1\).png)", "my image(1).png"),
        (r#"@import "caf\e9  a.css""#, "caf\u{e9} a.css"),
        (r#"url("a\"b.png")"#, "a\"b.png"),
        ("url('long\\\nname.png')", "longname.png"),
        (
            r"url(\0 \d800 \110000 .png)",
            "\u{fffd}\u{fffd}\u{fffd}.png",
        ),
        ("url(end\\", "end"),
    ] {
        assert_eq!(urls(css), [address], "{css}");
    }
    let root = TestDir::new("htmlassets-escape");
    std::fs::write(root.join("my image.png"), "x").unwrap();
    for page in [
        r#"<style>b { background: url("my\20 image.png") }</style>"#,
        r"<p style='background: url(my\20 image.png)'>",
    ] {
        assert_eq!(names(page, root.path()), ["my image.png"], "{page}");
    }
}

// Each value runs to the address limit and holds a thousand more like it, so reading it once per equals sign takes minutes.
#[test]
fn a_megabyte_of_repeated_attributes_is_read_once() {
    for unit in [
        "style=&",
        "src=&&",
        "style=\"&",
        "href='&src=\"&",
        "<a href=&",
        "<link href='&",
        "alt=<",
    ] {
        let page = unit.repeat(1_048_576 / unit.len());
        // The best of three, so a busy box does not count as a slow read.
        let took = (0..3).map(|_| {
            let started = std::time::Instant::now();
            attributes(&page, DRAWN_HREFS);
            started.elapsed()
        });
        let took = took.min().unwrap();
        // Still 30x below the quadratic blowup (>60 s), while tolerating loaded debug CI runners.
        assert!(took.as_millis() < 2000, "{unit} took {took:?}");
    }
    for unit in [
        "<base ",
        "<base/",
        "<base x=",
        "<base x=<",
        "<!--",
        "<!-- -->",
        "<!-->",
        "<!-- x --!>",
    ] {
        let page = unit.repeat(1_048_576 / unit.len());
        let took = (0..3)
            .map(|_| {
                let started = std::time::Instant::now();
                base_of(&page);
                started.elapsed()
            })
            .min()
            .unwrap();
        assert!(took.as_millis() < 2000, "base_of {unit} took {took:?}");
    }
}

#[test]
fn an_equals_sign_inside_a_value_names_nothing_and_an_unclosed_quote_hides_nothing() {
    let read = |text: &str| attributes(text, DRAWN_HREFS);
    let page = r#"<a href="?src=no.png"><img src = 'a=b.png'alt=""><img src=c.png>"#;
    assert_eq!(read(page), ["a=b.png", "c.png"]);
    let read = read(r#"src=" <img src='a.png'><img src=b.png>"#);
    assert_eq!(read[1..], ["a.png", "b.png"]);
}

#[test]
fn a_folder_swapped_for_a_link_since_the_path_was_resolved_is_refused() {
    let root = TestDir::new("htmlassets-folder");
    let real = root.dir("elsewhere").canonicalize().unwrap();
    std::fs::write(real.join("a.png"), "secret").unwrap();
    std::os::unix::fs::symlink(&real, root.join("img")).unwrap();
    assert!(hold(&real.join("a.png")).is_some());
    let base = root.path().canonicalize().unwrap();
    assert!(hold(&base.join("img/a.png")).is_none());
}

#[test]
fn files_past_what_the_jail_may_copy_are_left_out() {
    let root = TestDir::new("htmlassets-large");
    for (name, bytes) in [
        ("over.mp4", MAX_ASSET_TOTAL + 1),
        ("most.mp4", MAX_ASSET_TOTAL - 1),
        ("two.png", 2),
        ("one.png", 1),
    ] {
        File::create(root.join(name))
            .unwrap()
            .set_len(bytes)
            .unwrap();
    }
    let page = "<video src=over.mp4><video src=most.mp4><img src=two.png><img src=one.png>";
    assert_eq!(names(page, root.path()), ["most.mp4", "one.png"]);
}

// A link is somewhere to go: the clip or archive behind it is never copied for a picture of the page.
#[test]
fn an_href_names_a_file_only_on_an_element_that_draws_it() {
    let root = TestDir::new("htmlassets-href");
    for name in [
        "clip.mp4",
        "area.png",
        "deep.mp4",
        "quoted.png",
        "style.css",
        "pic.png",
        "old.png",
        "icons.svg",
    ] {
        std::fs::write(root.join(name), "x").unwrap();
    }
    let drawn = r##"<link rel="stylesheet" href="style.css"><svg><image href="pic.png"/><IMAGE width=1
        xlink:href='old.png'/><use href="icons.svg#a"/></svg>"##;
    let linked = r##"<a href="clip.mp4">clip</a><area shape=rect href=area.png><a title="x" xlink:href='deep.mp4'>
        <a class=link href="quoted.png?src=icons.svg">"##;
    assert!(names(linked, root.path()).is_empty());
    let wanted = ["style.css", "pic.png", "old.png", "icons.svg"];
    for page in [format!("{linked}{drawn}"), format!("{drawn}{linked}")] {
        assert_eq!(names(&page, root.path()), wanted);
    }
}

#[test]
fn a_page_on_a_network_or_phone_mount_is_held_to_a_smaller_total() {
    for kind in ["fuse.gvfsd-fuse", "fuse.rclone", "cifs", "nfs4", "fuse"] {
        assert_eq!(limit_on(Some(kind)), MAX_REMOTE_TOTAL, "{kind}");
    }
    for kind in [Some("ext4"), Some("btrfs"), Some("fuseblk"), None] {
        assert_eq!(limit_on(kind), MAX_ASSET_TOTAL, "{kind:?}");
    }
    let root = TestDir::new("htmlassets-remote");
    let sized = |name: &str, bytes| {
        let file = File::create(root.join(name)).unwrap();
        file.set_len(bytes).unwrap();
    };
    sized("clip.mp4", MAX_REMOTE_TOTAL);
    sized("a.png", 1);
    let page = b"<img src=a.png><video src=clip.mp4>";
    let named = |limit| of_within(page, root.path().canonicalize().unwrap(), limit).len();
    assert_eq!(named(MAX_REMOTE_TOTAL), 1);
    assert_eq!(named(MAX_ASSET_TOTAL), 2);
}

// Opening the read end lets a waiting writer through, and closing it again ends that writer with SIGPIPE.
#[test]
fn a_fifo_a_page_names_is_never_opened() {
    let root = TestDir::new("htmlassets-fifo");
    let fifo = root.join("pipe.png");
    fifotest::mkfifo(&fifo);
    let (tx, through) = std::sync::mpsc::channel();
    let end = fifo.clone();
    std::thread::spawn(move || tx.send(std::fs::write(end, "whole").is_ok()));
    // Many looks across the time the writer needs to reach its open, so one of them finds it waiting.
    for _ in 0..50 {
        assert!(names("<img src=pipe.png>", root.path()).is_empty());
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert!(through.try_recv().is_err(), "the writer still waits");
    assert_eq!(fifotest::peek(fifo), b"whole");
    assert!(through.recv_timeout(fifotest::BOUND).unwrap());
}
