use super::*;
use crate::backend::{jail, sandboxprobe, testdir::TestDir};
use std::io::Write;
use std::process::Stdio;

#[test]
fn missing_json_argv_uses_text_with_no_formatted_line_count() {
    let source = Source::File("minified.json".into());
    let (argv, formatted) = colour_argv(&source, "/usr/bin/bat", "1:400", None);
    assert_eq!(
        argv,
        text_argv("/usr/bin/bat", "minified.json", "", "1:400")
    );
    assert!(!formatted);
}

#[test]
fn json_formatting_requires_all_four_visible_programs() {
    for missing in ["sh", "cat", "jq", "wc"] {
        assert!(
            json_argv_with("/usr/bin/bat", "1:400", |name| {
                (name != missing).then(|| format!("/usr/bin/{name}"))
            })
            .is_none(),
            "{missing}"
        );
    }
}

#[test]
fn json_runs_with_programs_only_in_a_nix_profile() {
    if sandboxprobe::skipped() {
        return;
    }
    let path = std::env::var_os("PATH").unwrap_or_default();
    let sources: Vec<_> = ["sh", "cat", "jq", "wc"]
        .map(|name| sandbox::programs::candidates(&path, name).find_map(sandbox::programs::visible))
        .into_iter()
        .collect::<Option<_>>()
        .expect("the JSON jail fixture needs sh, cat, jq and wc");
    let root = TestDir::new("codereq-nix-json");
    let profile = "/run/current-system/sw/bin";
    let bat = root.script(
        "bat",
        &format!("#!{profile}/sh\n[ \"$HOME\" = /tmp ] || exit 1\nfor arg do :; done\nexec {profile}/cat \"$arg\"\n"),
    );
    let inner = json_argv_with(&format!("{profile}/bat"), "1:400", |name| {
        Some(format!("{profile}/{name}"))
    })
    .unwrap();
    let mut full = jail_argv(&inner);
    let programs: Vec<_> = ["sh", "cat", "jq", "wc", "bat"]
        .into_iter()
        .zip(sources.iter().chain([&bat]).map(|path| path.as_path()))
        .collect();
    let mounts = sandbox::programs::profile_only_mounts(&programs);
    let at = full.len() - inner.len();
    full.splice(at..at, mounts);
    let mut jailed = jail::spawn_jailed(&full, |cmd| {
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
    })
    .unwrap();
    jailed
        .child
        .stdin
        .take()
        .unwrap()
        .write_all(br#"{"a":1}"#)
        .unwrap();
    let output = jailed.child.wait_with_output().unwrap();
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"3\n{\n  \"a\": 1\n}\n");
}

#[test]
fn both_bat_routes_keep_literal_tabs_for_selection() {
    let argv = text_argv("/usr/bin/bat", "Makefile", "", "1:2");
    assert!(argv.iter().any(|arg| arg == "--tabs=0"));
    let json = json_argv_with("/usr/bin/bat", "1:2", |name| Some(format!("/bin/{name}")))
        .expect("all formatter programs");
    assert!(json[2].contains("--tabs=0"));
}
