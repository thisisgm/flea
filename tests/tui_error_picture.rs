use std::process::Command;

fn run(mode: &str) {
    let output = Command::new("python3")
        .args([
            "-B",
            "-c",
            include_str!("tui_error_picture.py"),
            env!("CARGO_BIN_EXE_flea"),
            mode,
        ])
        .output()
        .unwrap();
    print!("{}", String::from_utf8_lossy(&output.stdout));
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}
#[test]
fn a_kitty_picture_makes_room_for_a_long_error_and_comes_back() {
    run("kitty");
}
#[test]
fn a_sixel_picture_makes_room_for_a_long_error_and_comes_back() {
    run("sixel");
}
#[test]
fn a_playing_video_makes_room_for_a_long_error_and_plays_on_from_there() {
    run("video");
}
