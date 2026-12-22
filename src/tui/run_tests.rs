// Losing the TUI's one-arena call warns nowhere, so its place before the first thread is pinned here.
#[test]
fn the_tui_keeps_one_malloc_arena_from_before_its_first_thread() {
    let source: String = include_str!("run.rs")
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n");
    let arena = source
        .find("crate::heap::one_arena();")
        .expect("tui::run keeps one arena");
    let wire = source
        .find("wire::Wire::start(")
        .expect("tui::run starts the backend wire");
    let gvfs = source
        .find("warm::start(")
        .expect("tui::run starts the gvfs head start");
    assert!(
        arena < wire,
        "the arena is fixed before the wire's reader thread starts"
    );
    assert!(
        arena < gvfs,
        "the arena is fixed before the gvfs head start can spawn its helper"
    );
}

// The readback starts before the loop and nothing waits for it, each pass publishes what arrived before it paints, and a resume asks again.
#[test]
fn ey_tui_keycaps_run_wires_the_adapter_without_holding_the_first_draw_and_on_resume() {
    let source: String = include_str!("run.rs")
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n");
    let at = |needle: &str| {
        source
            .find(needle)
            .unwrap_or_else(|| panic!("tui::run lacks {needle}"))
    };
    let start = at("keycaps::Keycaps::start()");
    let opened = at("while !model.quit");
    let apply = at("keycaps.apply(&mut model, &map);");
    let resume = at("keycaps.resume();");
    assert!(start < opened && at("model.hints = keymap::Hints::new(") < opened);
    assert_eq!(
        source[start..opened].matches("keycaps").count(),
        1,
        "between its start and the loop nothing may wait on the readback"
    );
    assert!(opened < apply && apply < at("render::draw("));
    assert!(at("if terminal.take_resumed() {") < resume && resume < at("wire.drain_wake();"));
}
