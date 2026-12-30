use super::*;

#[test]
fn the_window_binary_links_no_decoder_library() {
    let needed = elf::needed(Path::new(env!("CARGO_BIN_EXE_flea-gui")));
    assert!(
        !needed.is_empty(),
        "flea-gui names no libraries, so the reader is wrong"
    );
    let linked: Vec<&String> = needed.iter().filter(|name| is_decoder(name)).collect();
    assert!(linked.is_empty(), "flea-gui links {linked:?}");
}
