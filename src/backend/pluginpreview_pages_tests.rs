use super::*;
use crate::backend::plugins::{Env, Installed};

fn install(dir: &TestDir, env: &Env, output: &str, pages: &str, script: &str) -> Installed {
    install_previewer(dir, "example.pages", output, pages, script);
    super::super::plugins::write(
        env,
        &flea::ui_logic_plugin_settings::store::enable_patch("example.pages", true),
    )
    .unwrap();
    super::super::plugins::find(env, "example.pages").unwrap()
}

fn at(path: &Path, page: &str) -> Json {
    jsondoc::parse(&format!(
        r#"{{"op":"preview","paths":["{}"],"page":{page}}}"#,
        path.display()
    ))
    .unwrap()
}

#[test]
fn plugin_preview_pages_manifest_rejects_non_booleans() {
    let manifest = |pages| {
        format!(
            r#"{{"schemaVersion":1,"id":"example.pages","name":"Pages","version":"1","author":"Example","description":"Pages","kinds":["previewer"],"entryPoints":{{"run":"bin/run"}},"previewer":{{"mime":["text/*"],"output":"text"{pages}}}}}"#
        )
    };
    for pages in ["", r#","pages":true"#, r#","pages":false"#] {
        assert!(flea::ui_logic_plugin_settings::manifest::parse(&manifest(pages), false).is_ok());
    }
    for pages in [r#","pages":"yes""#, r#","pages":1"#, r#","pages":null"#] {
        let error =
            flea::ui_logic_plugin_settings::manifest::parse(&manifest(pages), false).unwrap_err();
        assert_eq!((error.code, error.detail.as_str()), ("block", "pages"));
    }
}

#[test]
fn plugin_preview_pages_text_receives_index_and_returns_count() {
    if !sandboxed("plugin_preview_pages_text_receives_index_and_returns_count") {
        return;
    }
    let dir = TestDir::new("plugin-preview-pages-text");
    let env = env(&dir);
    let script = r#"#!/bin/sh
read hello
echo '{"op":"ready"}'
read -r req
case "$req" in
    *'"page":0'*) echo '{"op":"preview","text":"first","pages":2}' ;;
    *'"page":1'*) echo '{"op":"preview","text":"second","pages":2}' ;;
    *) echo '{"op":"error","message":"missing page"}' ;;
esac
"#;
    let found = install(&dir, &env, "text", r#","pages":true"#, script);
    let file = dir.file("a.txt", "hello\n");
    let limits = limits(&dir);
    let first = preview_with(&env, &found, &request(&file), &limits).unwrap();
    assert_eq!(
        first.message.get("text").and_then(Json::as_str),
        Some("first")
    );
    assert_eq!(first.message.get("pages").and_then(Json::as_f64), Some(2.));
    let second = preview_with(&env, &found, &at(&file, "1"), &limits).unwrap();
    assert_eq!(
        second.message.get("text").and_then(Json::as_str),
        Some("second")
    );
    assert_eq!(second.message.get("pages").and_then(Json::as_f64), Some(2.));
}

#[test]
fn plugin_preview_pages_rejects_invalid_indices_before_sandbox_start() {
    let dir = TestDir::new("plugin-preview-page-indices");
    let env = env(&dir);
    let found = install(
        &dir,
        &env,
        "text",
        r#","pages":true"#,
        "#!/bin/sh\nexit 1\n",
    );
    let file = dir.file("a.txt", "hello");
    let limits = limits(&dir);
    for page in [
        "-1",
        "-0",
        "1.0",
        "1e0",
        "10000",
        "4294967296",
        "\"1\"",
        "false",
        "null",
    ] {
        let error = preview_with(&env, &found, &at(&file, page), &limits)
            .err()
            .unwrap();
        assert_eq!(error.code, "request", "page {page}");
    }
    assert!(
        !limits.root.join("shown").exists(),
        "no sandbox work started"
    );
}

#[test]
fn plugin_preview_pages_checks_reply_count_and_legacy_compatibility() {
    if !sandboxed("plugin_preview_pages_checks_reply_count_and_legacy_compatibility") {
        return;
    }
    let dir = TestDir::new("plugin-preview-pages-count");
    let env = env(&dir);
    let file = dir.file("a.txt", "hello");
    let limits = limits(&dir);
    let script = r#"#!/bin/sh
read hello
echo '{"op":"ready"}'
read -r req
case "$req" in
    *'"page":0'*) echo '{"op":"preview","text":"single"}' ;;
    *'"page":1'*) echo '{"op":"preview","text":"too few","pages":1}' ;;
    *'"page":2'*) echo '{"op":"preview","text":"omitted"}' ;;
    *'"page":3'*) echo '{"op":"preview","text":"zero","pages":0}' ;;
    *'"page":4'*) echo '{"op":"preview","text":"negative","pages":-1}' ;;
    *'"page":5'*) echo '{"op":"preview","text":"fractional","pages":5.5}' ;;
    *'"page":6'*) echo '{"op":"preview","text":"too many","pages":10001}' ;;
    *'"page":7'*) echo '{"op":"preview","text":"string","pages":"8"}' ;;
    *'"page":9999'*) echo '{"op":"preview","text":"last","pages":10000}' ;;
esac
"#;
    let found = install(&dir, &env, "text", r#","pages":true"#, script);
    let first = preview_with(&env, &found, &at(&file, "0"), &limits).unwrap();
    assert!(
        first.message.get("pages").is_none(),
        "missing count stays absent"
    );
    for index in 1..=7 {
        let error = preview_with(&env, &found, &at(&file, &index.to_string()), &limits)
            .err()
            .unwrap();
        if index <= 2 {
            assert_eq!(
                error.code, "request",
                "a shrinking count does not fail the plugin"
            );
        } else {
            assert_eq!(error.code, "start", "a malformed count fails the reply");
        }
    }
    let last = preview_with(&env, &found, &at(&file, "9999"), &limits).unwrap();
    assert_eq!(
        last.message.get("pages").and_then(Json::as_f64),
        Some(10000.)
    );

    let script = r#"#!/bin/sh
read hello
echo '{"op":"ready"}'
read -r req
case "$req" in
    *'"page"'*) echo '{"op":"error","message":"unexpected page"}' ;;
    *) echo '{"op":"preview","text":"legacy","pages":"ignored"}' ;;
esac
"#;
    for pages in ["", r#","pages":false"#] {
        let dir = TestDir::new("plugin-preview-pages-legacy");
        let env = super::env(&dir);
        let found = install(&dir, &env, "text", pages, script);
        let answer = preview_with(&env, &found, &at(&file, "42"), &limits).unwrap();
        assert_eq!(
            answer.message.get("text").and_then(Json::as_str),
            Some("legacy")
        );
        assert!(answer.message.get("pages").is_none());
    }
}

#[test]
fn plugin_preview_pages_png_publishes_each_size_and_bounds_retention() {
    if !sandboxed("plugin_preview_pages_png_publishes_each_size_and_bounds_retention") {
        return;
    }
    let dir = TestDir::new("plugin-preview-pages-png");
    let env = env(&dir);
    let script = r#"#!/bin/sh
read hello
echo '{"op":"ready"}'
read -r req
case "$req" in
    *'"page":0'*) cp "${0%/*}/first.png" /out/preview.png ;;
    *'"page":1'*) cp "${0%/*}/second.png" /out/preview.png ;;
    *) exit 1 ;;
esac
echo '{"op":"preview","png":"/out/preview.png","pages":2}'
"#;
    let found = install(&dir, &env, "png", r#","pages":true"#, script);
    for (name, width) in [("first", 2), ("second", 3)] {
        let mut png = Vec::new();
        let mut encoder = png::Encoder::new(&mut png, width, 1);
        encoder.set_color(png::ColorType::Grayscale);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer
            .write_image_data(&[0, 255, 128][..width as usize])
            .unwrap();
        writer.finish().unwrap();
        std::fs::write(
            dir.join(&format!("config/flea/plugins/example.pages/bin/{name}.png")),
            png,
        )
        .unwrap();
    }
    // The two fixture images are part of the plugin checkout's identity.
    let found = super::super::plugins::find(&env, &found.plugin.manifest.id).unwrap();
    let file = dir.file("a.txt", "hello");
    let limits = limits(&dir);
    let mut shown = Vec::new();
    for turn in 0..=8 {
        let index = turn % 2;
        let answer = preview_with(&env, &found, &at(&file, &index.to_string()), &limits)
            .unwrap()
            .message;
        assert_eq!(answer.get("pages").and_then(Json::as_f64), Some(2.));
        assert_eq!(
            answer.get("width").and_then(Json::as_f64),
            Some(f64::from(index + 2))
        );
        shown.push(answer.get("png").and_then(Json::as_str).unwrap().to_owned());
    }
    assert!(!Path::new(&shown[0]).exists(), "old output is evicted");
    assert!(shown[1..].iter().all(|path| Path::new(path).is_file()));
    assert_eq!(
        std::fs::read_dir(limits.root.join("shown"))
            .unwrap()
            .count(),
        8
    );
}
