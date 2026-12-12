use super::*;

// N1: 7z reads a bare -p as an empty password and never reads stdin, so an extract carries none.
#[test]
fn a_password_extract_argv_carries_no_password_flag() {
    let f = Formats::from_tools(true, true);
    let got = extract_argv(&f, Path::new("/x/a.7z"), Path::new("/out"))
        .expect("a 7z extract has an argv");
    assert_eq!(got[0], "7z");
    assert!(
        !got.iter().any(|a| a.starts_with("-p")),
        "an extract with -p reads an empty password: {:?}",
        got
    );
    assert!(
        extract_argv(&f, Path::new("/x/a.tar.gz"), Path::new("/out")).is_none(),
        "a tar never takes a password"
    );
}

// A compress is the other way round: 7z reads one stdin line only when -p is bare on its argv.
#[test]
fn a_password_compress_argv_keeps_the_bare_prompt_flag() {
    let names = vec!["a.txt".to_string()];
    let got = compress_argv(
        "7zz",
        "7z",
        Path::new("/w/archive.7z"),
        Path::new("/src"),
        &names,
        false,
    );
    assert_eq!(got[0], "7zz");
    assert!(
        got.iter().any(|a| a == "-p"),
        "a compress needs the bare prompt flag: {:?}",
        got
    );
    assert!(
        !got.iter().any(|a| a.starts_with("-p") && a != "-p"),
        "no value beside it: {:?}",
        got
    );
}

// A password name holding * or ? is taken literally too: the password argv carries -spd like the plain one.
#[test]
fn a_password_compress_takes_names_literally() {
    let names = vec!["report*".to_string()];
    for (format, dest) in [("7z", "/w/archive.7z"), ("zip", "/w/archive.zip")] {
        let got = compress_argv(
            "7z",
            format,
            Path::new(dest),
            Path::new("/src"),
            &names,
            true,
        );
        assert!(
            got.iter().any(|a| a == "-spd"),
            "a password {} compress must disable wildcard matching: {:?}",
            format,
            got
        );
    }
}

#[test]
fn header_encryption_is_a_flag_of_7z_alone() {
    let names = vec!["a.txt".to_string()];
    let on = compress_argv(
        "7z",
        "7z",
        Path::new("/w/archive.7z"),
        Path::new("/src"),
        &names,
        true,
    );
    assert!(on.iter().any(|a| a == "-mhe=on"), "{:?}", on);
    let off = compress_argv(
        "7z",
        "7z",
        Path::new("/w/archive.7z"),
        Path::new("/src"),
        &names,
        false,
    );
    assert!(!off.iter().any(|a| a == "-mhe=on"), "{:?}", off);
}

// AA3: zip's default ZipCrypto is broken, so a password zip is written with AES-256.
#[test]
fn a_password_zip_is_written_with_aes_256() {
    let names = vec!["a.txt".to_string()];
    let zip = compress_argv(
        "7z",
        "zip",
        Path::new("/w/archive.zip"),
        Path::new("/src"),
        &names,
        true,
    );
    assert!(
        zip.iter().any(|a| a == "-mem=AES256"),
        "a password zip needs AES-256: {:?}",
        zip
    );
    let seven = compress_argv(
        "7z",
        "7z",
        Path::new("/w/archive.7z"),
        Path::new("/src"),
        &names,
        true,
    );
    assert!(
        !seven.iter().any(|a| a == "-mem=AES256"),
        "7z is AES-256 already: {:?}",
        seven
    );
    assert!(
        zip.iter().any(|a| a == "-snl") && seven.iter().any(|a| a == "-snl"),
        "links stay links: {:?} {:?}",
        zip,
        seven
    );
}
