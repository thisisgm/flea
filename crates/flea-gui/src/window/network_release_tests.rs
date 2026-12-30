//! Ctrl+E on a share: from a listing inside a mounted share or from the rail's cursor row it unmounts through the network owner (ui/js/Eject.js release).
use super::*;

/// A mounted rclone share, released by fusermount3 with no gio listing needed.
fn fuse() -> RailEntry {
    RailEntry {
        path: "/mnt/rclone".into(),
        uri: "/mnt/rclone".into(),
        fstype: "fuse.rclone".into(),
        mounted: true,
        ..share()
    }
}

fn at(shell: &Entity<Shell>, path: &str, rows: Vec<RailEntry>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            shell.network_publish(Some(rows), cx);
            let host = shell.panes[0].as_mut().unwrap();
            host.path = path.into();
            host.pane.swap.pending = None;
            shell.focus_side = 0;
            shell.rail_focus(false, cx);
            shell.keyboard.context = flea::keys::Context::Listing;
            window.focus(&shell.focus, cx);
        })
    });
    frame(cx);
}

fn releases(recorder: &Recorder) -> Vec<Vec<String>> {
    recorder
        .jobs
        .borrow()
        .iter()
        .filter(|job| {
            job.argv.first().map(String::as_str) == Some("fusermount3")
                || job.argv.iter().any(|arg| arg == "-u")
        })
        .map(|job| job.argv.clone())
        .collect()
}

fn status(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> String {
    frame(cx);
    shell.read_with(cx, |shell, cx| {
        let footer = shell.surfaces[0].footer.as_ref().unwrap().read(cx);
        let line = footer.line.read(cx);
        line.painted
            .get("primary")
            .map(|drawn| drawn.text.to_string())
            .unwrap_or_default()
    })
}

#[gpui::test]
fn m9_integ_ctrl_e_inside_a_mounted_share_unmounts_it(cx: &mut TestAppContext) {
    let recorder = Rc::new(Recorder::default());
    let (shell, mut cx, _lines) = open(recorder.clone(), cx);
    at(&shell, "/mnt/rclone/docs", vec![fuse()], &mut cx);
    cx.simulate_keystrokes("ctrl-e");
    cx.run_until_parked();
    assert_eq!(
        releases(&recorder),
        [vec!["fusermount3", "-u", "--", "/mnt/rclone"]],
        "Ctrl+E inside the share releases the share's own identity"
    );
}

#[gpui::test]
fn listing_ctrl_e_unmounts_a_share_in_collapsed_network(cx: &mut TestAppContext) {
    let recorder = Rc::new(Recorder::default());
    let (shell, mut cx, _lines) = open(recorder.clone(), cx);
    at(&shell, "/mnt/rclone/docs", vec![fuse()], &mut cx);
    let places = shell.read_with(&cx, |shell, _| shell.rail.as_ref().unwrap().places.clone());
    places.update(&mut cx, |producer, cx| {
        let network = producer
            .sections
            .iter()
            .position(|s| s.heading.is_network())
            .unwrap();
        producer.toggle_heading(network, cx);
        assert!(producer.sections[network].rows.is_empty());
    });
    frame(&mut cx);
    cx.simulate_keystrokes("ctrl-e");
    cx.run_until_parked();
    assert_eq!(
        releases(&recorder),
        [vec!["fusermount3", "-u", "--", "/mnt/rclone"]]
    );
}

#[gpui::test]
fn m9_integ_ctrl_e_in_a_local_folder_never_touches_a_share(cx: &mut TestAppContext) {
    let recorder = Rc::new(Recorder::default());
    let (shell, mut cx, _lines) = open(recorder.clone(), cx);
    at(&shell, "/mnt/rclone-other/docs", vec![fuse()], &mut cx);
    cx.simulate_keystrokes("ctrl-e");
    cx.run_until_parked();
    assert!(
        releases(&recorder).is_empty(),
        "a folder outside every share releases no share: {:?}",
        releases(&recorder)
    );
}

#[gpui::test]
fn m9_integ_ctrl_e_on_the_rail_share_row_unmounts_or_says_nothing_to_release(
    cx: &mut TestAppContext,
) {
    let recorder = Rc::new(Recorder::default());
    let (shell, mut cx, _lines) = open(recorder.clone(), cx);
    for (row, unmounts) in [(fuse(), true), (share(), false)] {
        at(&shell, "/fixture/home", vec![row], &mut cx);
        let producer = cx.update(|_, cx| shell.read(cx).rail.as_ref().unwrap().places.clone());
        cx.update(|_, cx| {
            producer.update(cx, |producer, cx| {
                let index = producer
                    .entries()
                    .iter()
                    .position(|entry| entry.group == Group::Network);
                producer.set_cursor(index.expect("the share is a drawn rail row"), cx);
            });
            shell.update(cx, |shell, cx| {
                shell.keyboard.context = flea::keys::Context::Rail;
                shell.release_device(false, cx);
            });
        });
        cx.run_until_parked();
        if unmounts {
            assert_eq!(
                releases(&recorder),
                [vec!["fusermount3", "-u", "--", "/mnt/rclone"]]
            );
        } else {
            assert_eq!(
                releases(&recorder).len(),
                1,
                "an unmounted share starts no release"
            );
            assert_eq!(
                status(&shell, &mut cx),
                "NAS has nothing to eject or unmount"
            );
        }
    }
}

#[gpui::test]
fn fx_eject2_a_transfer_on_the_share_refuses_its_unmount(cx: &mut TestAppContext) {
    let recorder = Rc::new(Recorder::default());
    let (shell, mut cx, _lines) = open(recorder.clone(), cx);
    let answer = |shell: &Entity<Shell>, line: &str, cx: &mut VisualTestContext| {
        shell.read_with(cx, |shell, _| {
            let backend = shell.panes[1].as_ref().unwrap().backend.as_ref().unwrap();
            if line.starts_with(r#"{"c""#) {
                backend.line(line.into()).unwrap();
            } else {
                backend.test_answered(line);
            }
        })
    };
    let moving =
        r#"{"c":"transfer","op":"move","paths":["/fixture/home/big"],"dest":"/mnt/rclone/docs"}"#;
    answer(&shell, moving, &mut cx);
    answer(
        &shell,
        r#"{"t":"transferstarted","id":12,"n":1,"moving":true}"#,
        &mut cx,
    );
    at(&shell, "/mnt/rclone/docs", vec![fuse()], &mut cx);
    cx.simulate_keystrokes("ctrl-e");
    cx.run_until_parked();
    assert!(releases(&recorder).is_empty(), "{:?}", releases(&recorder));
    assert_eq!(
        status(&shell, &mut cx),
        "A move on NAS is still running. Try again when it finishes.",
        "the refusal names the move"
    );
    answer(
        &shell,
        r#"{"t":"transferdone","id":12,"ok":1,"failed":0}"#,
        &mut cx,
    );
    cx.simulate_keystrokes("ctrl-e");
    cx.run_until_parked();
    assert_eq!(
        releases(&recorder),
        [vec!["fusermount3", "-u", "--", "/mnt/rclone"]],
        "the copy has ended"
    );
}

#[gpui::test]
fn off_thread_volume_lookup_resolves_symlink_share_and_rechecks_navigation(
    cx: &mut TestAppContext,
) {
    use std::os::unix::fs::symlink;
    let unique = format!("flea-gui-link-release-{}", std::process::id());
    let base = std::env::temp_dir().join(unique);
    let _ = std::fs::remove_dir_all(&base);
    let share_dir = base.join("share");
    let link_dir = base.join("nas-link");
    std::fs::create_dir_all(&share_dir).unwrap();
    symlink(&share_dir, &link_dir).unwrap();
    let share_path = share_dir.to_string_lossy().into_owned();
    let link_path = link_dir.to_string_lossy().into_owned();

    let share_row = RailEntry {
        path: share_path.clone(),
        uri: share_path.clone(),
        fstype: "fuse.rclone".into(),
        mounted: true,
        ..fuse()
    };

    let recorder = Rc::new(Recorder::default());
    let (shell, mut cx, _lines) = open(recorder.clone(), cx);
    at(&shell, &link_path, vec![share_row.clone()], &mut cx);

    // Trigger Ctrl+E via symlinked path: resolves on background worker, not synchronously on the GUI thread.
    cx.update(|_, cx| {
        shell.update(cx, |shell, cx| {
            shell.release_device(false, cx);
        });
    });
    assert!(
        releases(&recorder).is_empty(),
        "symlink resolution must run on the background worker, not synchronously on the GUI callback"
    );
    // Navigate away before the background lookup completes: recheck must cancel the stale release.
    at(&shell, "/fixture/home", vec![share_row.clone()], &mut cx);
    cx.run_until_parked();
    assert!(
        releases(&recorder).is_empty(),
        "recheck after background lookup must drop a release when the pane left the folder: {:?}",
        releases(&recorder)
    );

    // Stay in the symlinked folder and trigger Ctrl+E: background lookup finishes and unmounts the share.
    at(&shell, &link_path, vec![share_row], &mut cx);
    cx.simulate_keystrokes("ctrl-e");
    cx.run_until_parked();
    assert_eq!(
        releases(&recorder),
        [vec!["fusermount3", "-u", "--", &share_path]],
        "background VolumeLookup resolves the symlinked folder to its share and unmounts it"
    );

    let _ = std::fs::remove_dir_all(&base);
}

#[gpui::test]
fn off_thread_network_unmount_refuses_symlinked_transfer_and_rechecks_completion(
    cx: &mut TestAppContext,
) {
    use std::os::unix::fs::symlink;
    let unique = format!("flea-gui-unmount-link-{}", std::process::id());
    let base = std::env::temp_dir().join(unique);
    let _ = std::fs::remove_dir_all(&base);
    let share_dir = base.join("share");
    let link_dir = base.join("nas-link");
    std::fs::create_dir_all(&share_dir).unwrap();
    symlink(&share_dir, &link_dir).unwrap();
    let share_path = share_dir.to_string_lossy().into_owned();
    let link_dest = link_dir.join("docs").to_string_lossy().into_owned();

    let share_row = RailEntry {
        path: share_path.clone(),
        uri: share_path.clone(),
        fstype: "fuse.rclone".into(),
        mounted: true,
        ..fuse()
    };

    let recorder = Rc::new(Recorder::default());
    let (shell, mut cx, _lines) = open(recorder.clone(), cx);
    let answer = |shell: &Entity<Shell>, line: &str, cx: &mut VisualTestContext| {
        shell.read_with(cx, |shell, _| {
            let backend = shell.panes[1].as_ref().unwrap().backend.as_ref().unwrap();
            if line.starts_with(r#"{"c""#) {
                backend.line(line.into()).unwrap();
            } else {
                backend.test_answered(line);
            }
        })
    };
    let moving = format!(
        r#"{{"c":"transfer","op":"move","paths":["/fixture/home/big"],"dest":"{}"}}"#,
        link_dest
    );
    answer(&shell, &moving, &mut cx);
    answer(
        &shell,
        r#"{"t":"transferstarted","id":12,"n":1,"moving":true}"#,
        &mut cx,
    );
    at(&shell, &share_path, vec![share_row], &mut cx);
    cx.simulate_keystrokes("ctrl-e");
    cx.run_until_parked();
    assert!(
        releases(&recorder).is_empty(),
        "symlinked transfer into share must refuse unmount: {:?}",
        releases(&recorder)
    );
    assert_eq!(
        status(&shell, &mut cx),
        "A move on NAS is still running. Try again when it finishes."
    );
    answer(
        &shell,
        r#"{"t":"transferdone","id":12,"ok":1,"failed":0}"#,
        &mut cx,
    );
    cx.simulate_keystrokes("ctrl-e");
    cx.run_until_parked();
    assert_eq!(
        releases(&recorder),
        [vec!["fusermount3", "-u", "--", &share_path]],
        "after symlinked transfer finishes, unmount proceeds"
    );
    let _ = std::fs::remove_dir_all(&base);
}
