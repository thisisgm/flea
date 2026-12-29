use super::*;
use crate::backend::testdir::TestDir;

#[test]
fn native_jail_binds_the_held_font_and_only_its_output_directory() {
    if crate::backend::sandboxprobe::skipped() {
        return;
    }
    let d = TestDir::new("native-font-jail");
    let font = d.file("font.ttf", "selected font");
    let sibling = d.file("sibling.ttf", "private sibling");
    let out = d.dir("out");
    let input = File::open(&font).unwrap();
    let output = File::open(&out).unwrap();
    let script = concat!(
        "set -eu; test ! -e /proc/$$/fd/0; test ! -e /proc/$$/fd/1; ",
        "test \"$(cat \"$1\")\" = 'selected font'; ",
        "test ! -e \"$2\"; ",
        "if (printf x > \"$1\") 2>/dev/null; then exit 27; fi; ",
        "test \"$PWD\" = \"$3\"; ",
        "printf png > 0.png"
    );
    let inner = [
        WORKER,
        "-c",
        script,
        "test",
        INPUT,
        sibling.to_str().unwrap(),
        OUTPUT,
    ]
    .map(str::to_owned);
    let shell = Path::new("/usr/bin/bash");
    let full = boxed(&inner, shell);
    assert!(full.iter().any(|flag| flag == "--cpu=5"));
    assert!(full.iter().any(|flag| flag == "--as=536870912"));
    assert!(full.iter().any(|flag| flag == "--fsize=8388608"));
    // Replace the original path after the descriptor was opened.
    let held_font = d.join("held.ttf");
    std::fs::rename(&font, &held_font).unwrap();
    std::fs::create_dir(&font).unwrap();
    let held_output = d.join("held-output");
    std::fs::rename(&out, &held_output).unwrap();
    std::fs::create_dir(&out).unwrap();
    let mut child = start(&inner, shell, &input, output).unwrap();
    assert!(child.child.wait().unwrap().success());
    assert_eq!(std::fs::read(held_font).unwrap(), b"selected font");
    assert_eq!(std::fs::read(held_output.join("0.png")).unwrap(), b"png");
    assert!(!out.join("0.png").exists());
}
