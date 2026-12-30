//! The Trash strip's count beside its two buttons, in every width a pane can have.
use super::rig::{Place, Rig, Sidebar, SIZES};
use crate::{g2::trash_browser::pane::TrashPane, list::bench::real_cx};

/// Trash's count gives up its size and then itself, and never ends on the separator before a size it has no room for.
#[test]
fn a_narrow_trash_count_ends_on_a_word() {
    let mut cx = real_cx();
    let mut rig = Rig::new(&mut cx, SIZES[2]);
    rig.sidebar(Sidebar::Hidden);
    rig.enter(Place::Trash, 0);
    let pane = rig.edit(|shell, _, _| shell.trash.as_ref().unwrap().pane.clone());
    let count = |rig: &mut Rig| {
        pane.update_in(&mut rig.cx, |pane: &mut TrashPane, window, _| {
            pane.strip_count(window).map(|text| text.to_string())
        })
    };
    let mut seen = Vec::new();
    for width in (200..=900).rev().step_by(4) {
        rig.resize(width as f32, 700.);
        let text = count(&mut rig);
        if seen.last() != Some(&text) {
            seen.push(text);
        }
    }
    let whole = seen[0].clone().expect("a wide strip counts");
    let bare = whole.split(' ').take(2).collect::<Vec<_>>().join(" ");
    // Restore leaves the narrowest strips, and the count takes its room.
    let steps = [Some(whole), Some(bare), None];
    assert_eq!(seen, [steps.clone(), steps].concat());
    rig.done();
}
