#[test]
fn dot_hidden_reloads_live_listing() {
    check_protocol("listing");
}

#[test]
fn dot_hidden_updates_recursive_search() {
    check_protocol("search");
}

fn check_protocol(mode: &str) {
    let output = std::process::Command::new("python3")
        .args([
            "-B",
            "-c",
            include_str!("dot-hidden.py"),
            env!("CARGO_BIN_EXE_flea"),
            mode,
        ])
        .output()
        .expect("protocol test needs python3");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}
