use super::*;
use crate::backend::testdir::TestDir;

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
        attributes(page);
        urls(page);
        base_of(page);
    }
    assert_eq!(unescaped("a&amp;b&#39;c&#x64;&none;"), "a&b'cd&none;");
}
