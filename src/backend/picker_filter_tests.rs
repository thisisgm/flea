use super::*;
use crate::json::escape;

fn naive_matches(name: &str, globs: &[CString], mimes: &[String], db: &Db) -> bool {
    CString::new(name).is_ok_and(|cname| {
        globs.iter().any(|glob| {
            // SAFETY: `glob` and `cname` are live `CString` values for the duration of the
            // `fnmatch` call, so both pointers are valid, non-null, and NUL-terminated.
            unsafe { fnmatch(glob.as_ptr(), cname.as_ptr(), FNM_CASEFOLD) == 0 }
        })
    }) || (!mimes.is_empty()
        && db.lookup(name).is_some_and(|mime| {
            mimes.iter().any(|wanted| {
                wanted == mime
                    || wanted
                        .strip_suffix("/*")
                        .is_some_and(|prefix| mime.starts_with(&format!("{prefix}/")))
            })
        }))
}

fn filter_line(globs: &[&str], mimes: &[&str]) -> String {
    let g: Vec<String> = globs
        .iter()
        .map(|s| format!(r#""{}""#, escape(s)))
        .collect();
    let m: Vec<String> = mimes
        .iter()
        .map(|s| format!(r#""{}""#, escape(s)))
        .collect();
    format!(
        r#"{{"pickerGlobs":[{}],"pickerMimes":[{}]}}"#,
        g.join(","),
        m.join(",")
    )
}

#[test]
fn plain_extension_globs_skip_fnmatch_for_ascii_names() {
    let globs: Vec<String> = (0..50).map(|i| format!("*.ext{i}")).collect();
    let glob_refs: Vec<&str> = globs.iter().map(String::as_str).collect();
    let line = filter_line(&glob_refs, &[]);
    let filter = FileFilter::from_line(&line).unwrap();
    let db = Db::from_str("");
    reset_fnmatch_calls();
    let mut kept = 0usize;
    for i in 0..500 {
        let name = if i % 5 == 0 {
            format!("item_{i}.EXT{}", i % 50)
        } else {
            format!("item_{i}.other")
        };
        if filter.keeps(&name, false, &db) {
            kept += 1;
        }
    }
    assert_eq!(kept, 100);
    assert_eq!(
        fnmatch_calls(),
        0,
        "plain *.ext globs must not call fnmatch on ASCII names"
    );
}

#[test]
fn fast_filter_matches_fnmatch_across_specials_case_unicode_and_raw_bytenames() {
    let db = Db::from_str(
        "50:image/png:*.png\n50:image/jpeg:*.jpg\n50:text/plain:*.txt\n50:application/x-tar:*.tar\n50:a/b/c:*.abc\n",
    );
    let raw_png = flea::bytename::name_text(b"scan-\xff.png").into_owned();
    let raw_txt = flea::bytename::name_text(b"notes-\xfe.TXT").into_owned();
    let long_ext = format!("big.{}", "x".repeat(80));
    let long_ext_upper = format!("big.{}", "X".repeat(80));
    let long_glob = format!("*.{}", "x".repeat(80));
    let names = vec![
        "a.png".to_string(),
        "a.PNG".to_string(),
        ".png".to_string(),
        "a.b.png".to_string(),
        "dir/sub.PNG".to_string(),
        "a.tar.gz".to_string(),
        "a.TAR.GZ".to_string(),
        "README".to_string(),
        "Makefile".to_string(),
        "foo.".to_string(),
        "".to_string(),
        "x.[p]ng".to_string(),
        "x.p?g".to_string(),
        "x.p*g".to_string(),
        r"x.p\ng".to_string(),
        "a!b.png".to_string(),
        "a(1).txt".to_string(),
        "a+b.abc".to_string(),
        "caf\u{00e9}.PNG".to_string(),
        "caf\u{00e9}.t\u{00e9}xt".to_string(),
        "kelvin.\u{212a}".to_string(),
        "dotI.\u{0130}".to_string(),
        "dotless.\u{0131}".to_string(),
        "sharp.\u{00df}".to_string(),
        "nul\0in.png".to_string(),
        raw_png,
        raw_txt,
        long_ext,
        long_ext_upper,
    ];
    let cases: Vec<(Vec<&str>, Vec<&str>)> = vec![
        (vec!["*.png", "*.PNG", "*.txt"], vec![]),
        (vec!["*.k", "*.i", "*.ss", "*.t\u{00e9}xt"], vec![]),
        (vec!["*.[pP]ng", "*.p?g", r"*.p\ng", "*.*", "*."], vec![]),
        (vec!["*.tar.gz", "Makefile", "dir/*", "*.png"], vec![]),
        (vec![long_glob.as_str(), "*.png"], vec![]),
        (vec!["*.png\0bad", "*.txt"], vec![]),
        (vec![], vec!["image/*", "text/plain", "a/b/*"]),
        (vec!["*.png", "*.[a-z]*"], vec!["image/*", "text/*"]),
    ];
    for (globs, mimes) in cases {
        let line = filter_line(&globs, &mimes);
        let filter = FileFilter::from_line(&line).unwrap();
        let c_globs: Vec<CString> = globs.iter().filter_map(|g| CString::new(*g).ok()).collect();
        let mime_vec: Vec<String> = mimes.iter().map(|s| (*s).to_string()).collect();
        for name in &names {
            let want = naive_matches(name, &c_globs, &mime_vec, &db);
            let got = filter.keeps(name, false, &db);
            assert_eq!(got, want, "name={name:?} globs={globs:?} mimes={mimes:?}");
        }
    }
}
