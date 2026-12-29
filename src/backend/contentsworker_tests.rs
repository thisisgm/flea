use super::{argv, clamp_rg_threads, collect, jail, Ask, Hit, Path};
use std::process::Stdio;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

#[test]
fn argv_uses_available_rg_threads() {
    let ask = Ask::parse(r#"{"path":"/tmp","query":"needle","gen":1}"#).unwrap();
    let args = argv(&ask, Path::new("/usr/bin/rg"));
    let threads = std::thread::available_parallelism().map_or(1, |cpus| cpus.get().min(4));
    let expected = format!("--threads={threads}");
    let flags: Vec<_> = args
        .iter()
        .map(String::as_str)
        .filter(|arg| arg.starts_with("--threads="))
        .collect();
    assert_eq!(flags, [expected.as_str()]);
}

#[test]
fn rg_threads_clamp_to_one_through_four() {
    for (cpus, expected) in [(0, 1), (1, 1), (2, 2), (4, 4), (16, 4)] {
        assert_eq!(clamp_rg_threads(cpus), expected);
    }
}

fn fake_helper(records: &[&str]) -> Result<(Vec<Hit>, usize, bool), String> {
    let mut args = vec![
        "/bin/sh".to_owned(),
        "-c".to_owned(),
        "printf '%s\\n' \"$@\"".to_owned(),
        "fake-rg".to_owned(),
    ];
    args.extend(records.iter().map(|&line| line.to_owned()));
    let mut child = jail::spawn_jailed(&args, |cmd| {
        cmd.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
    })
    .unwrap();
    let mut reaped = false;
    let result = collect(
        "needle",
        &mut child,
        &AtomicBool::new(false),
        Instant::now(),
        &mut reaped,
    );
    if !reaped {
        jail::kill_tree(&mut child);
    }
    result.map(|outcome| outcome.expect("worker was not cancelled"))
}

#[test]
fn duplicate_type_cannot_supply_a_summary_at_eof() {
    let record = r#"{"type":"summary","data":{"stats":{"searches":1}},"t\u0079pe":"begin"}"#;
    let error = fake_helper(&[record]).expect_err("missing final summary");
    assert!(error.starts_with("ripgrep exit status: 0"), "{error}");
}

#[test]
fn duplicate_type_turns_begin_into_a_binary_end_that_removes_the_hit() {
    let hit = r#"{"type":"match","data":{"path":{"text":"./a"},"line_number":1,"lines":{"text":"needle\n"},"submatches":[{"match":{"text":"needle"},"start":0}]}}"#;
    let end = r#"{"type":"begin","data":{"path":{"text":"./a"},"binary_offset":0},"type":"end"}"#;
    let summary = r#"{"type":"summary","data":{"stats":{"searches":1}}}"#;
    assert_eq!(fake_helper(&[hit, summary]).unwrap().0.len(), 1);
    let (hits, searched, partial) = fake_helper(&[hit, end, summary]).unwrap();
    assert!(hits.is_empty());
    assert_eq!(searched, 1);
    assert!(!partial);
}

#[test]
fn duplicate_stats_cannot_supply_a_summary_at_eof() {
    let record = r#"{"data":{"stats":{"searches":1},"st\u0061ts":{}},"type":"summary"}"#;
    let error = fake_helper(&[record]).expect_err("missing search count");
    assert_eq!(error, "missing ripgrep search count");
}
