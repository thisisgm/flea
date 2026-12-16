use super::{argv, clamp_rg_threads, Ask, Path};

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
