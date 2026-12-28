//! A page over a pane stops the hidden listing's work: no column is built and no picture or preview is asked for until it leaves.
use super::rig::{Place, Rig, SIZES};
use crate::window::{
    dispatch::test_shell::{land, row, sent},
    startup::View,
};
use gpui::TestAppContext;

/// The folder lists again with other rows while something may stand over it, and its cursor rests on a picture or a folder.
fn relist(rig: &mut Rig, listing: usize) {
    let rows = (0..40)
        .map(|at| {
            let mut facts = row(&format!("shot-{listing}-{at:02}.png"), at == 4);
            facts.icon = if at == 4 { "folder" } else { "image-png" }.into();
            facts.size = 4096;
            facts.mtime = listing as i64;
            facts
        })
        .collect();
    let (shell, cx) = (rig.shell.clone(), &mut *rig.cx);
    land(&shell, cx, "/files", rows, listing);
}

/// The requests a drawn listing makes for its own rows.
fn work(rig: &mut Rig) -> Vec<String> {
    for _ in 0..3 {
        rig.cx
            .executor()
            .advance_clock(std::time::Duration::from_millis(400));
        rig.paint();
        rig.cx.run_until_parked();
    }
    let hidden = ["peek", "thumb", "thumbs", "preview", "meta", "dirsize"];
    sent()
        .into_iter()
        .filter(|line| {
            hidden
                .iter()
                .any(|name| line.contains(&format!(r#""c":"{name}""#)))
        })
        .collect()
}

fn cursor(rig: &mut Rig, at: usize) {
    rig.edit(|shell, _, cx| {
        shell.panes[0].as_mut().unwrap().pane.cursor = at;
        cx.notify();
    });
    rig.paint();
}

#[gpui::test]
fn a_covered_listing_asks_for_nothing_until_it_is_shown(cx: &mut TestAppContext) {
    for view in [View::Columns, View::Grid, View::List] {
        for place in [Place::Trash, Place::Flash, Place::Shares] {
            let at = format!("{view:?} under {place:?}");
            let mut rig = Rig::new(cx, SIZES[2]);
            rig.view(view);
            if view == View::List {
                rig.edit(|shell, window, cx| {
                    shell.settings_action("togglePreview", window, cx);
                });
                rig.draw();
            }
            relist(&mut rig, 3);
            work(&mut rig);
            rig.enter(place, 0);
            sent();
            relist(&mut rig, 4);
            for row in [4, 1, 6] {
                cursor(&mut rig, row);
            }
            assert_eq!(work(&mut rig), [""; 0], "{at}: asked while hidden");
            if view == View::Columns {
                let built = rig.edit(|shell, _, _| {
                    let columns = shell.panes[0].as_ref().unwrap().columns.as_ref().unwrap();
                    (columns.area.visible, columns.timer.is_some())
                });
                assert_eq!(built, (false, false), "{at}: the columns stand still");
            }
            rig.leave(place, 0);
            assert_ne!(work(&mut rig), [""; 0], "{at}: the reveal asks again");
            rig.done();
        }
    }
}

/// The view buttons and Preview act on the folder, so they wait greyed until the page over it leaves.
#[gpui::test]
fn the_view_buttons_wait_for_the_folder(cx: &mut TestAppContext) {
    for place in [Place::Trash, Place::Flash, Place::Shares] {
        let mut rig = Rig::new(cx, SIZES[2]);
        rig.enter(place, 0);
        let before = rig.edit(|shell, _, _| shell.launch.settings.render().preview(shell.view));
        for action in ["viewColumns", "viewGrid", "viewList", "togglePreview"] {
            rig.edit(|shell, window, cx| shell.chrome_action(action, window, cx));
            rig.draw();
            let (view, preview) = rig.edit(|shell, _, _| {
                (
                    shell.view,
                    shell.launch.settings.render().preview(shell.view),
                )
            });
            assert_eq!(view, View::List, "{place:?}: {action} waits");
            assert_eq!(preview, before, "{place:?}: {action} waits");
            assert!(rig.shows(place, 0), "{place:?} stays after {action}");
        }
        rig.done();
    }
}
