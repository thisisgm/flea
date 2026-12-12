use super::*;
use crate::backend::{jail, sandboxprobe, testdir::TestDir};
use std::io::Write;
use std::process::Stdio;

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
    let mut mounts = vec![
        "--tmpfs".to_owned(),
        "/usr/bin".to_owned(),
        "--setenv".to_owned(),
        "PATH".to_owned(),
        "/usr/bin".to_owned(),
    ];
    for (name, source) in ["sh", "cat", "jq", "wc", "bat"]
        .into_iter()
        .zip(sources.into_iter().chain([bat]))
    {
        mounts.extend([
            "--ro-bind".into(),
            source.exact_text().into_owned(),
            format!("{profile}/{name}"),
        ]);
    }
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
