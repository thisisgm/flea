#[test]
fn mtp_transfers_through_the_backend() {
    let output = std::process::Command::new("python3")
        .args([
            "-B",
            "-c",
            include_str!("mtp-gio.py"),
            env!("CARGO_BIN_EXE_flea"),
        ])
        .output()
        .expect("protocol test needs python3");
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    print!("{}", String::from_utf8_lossy(&output.stdout));
}
