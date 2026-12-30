//! M4: a launch lsblk that misses the mount still fills DEVICES, in frame one when it can and before the rail's own poll.
use super::*;
use crate::g2::device_rail::source::seed::{ReadyProbe, Seed};

const DEVICES: [&str; 4] = ["testhost", "Archive", "Backup", "Photos"];

fn seed(listing: &str) -> Seed {
    Seed {
        listing: listing.into(),
        hostname: "testhost\n".into(),
        witness: None,
    }
}

fn follow(shell: &Entity<Shell>, probe: ReadyProbe, cx: &mut VisualTestContext) {
    source(shell, cx).update(cx, |source, cx| source.follow_late(probe, cx));
}

fn devices(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<String> {
    labels(shell, cx).split_off(3)
}

#[gpui::test]
fn an_answer_between_the_mount_and_the_first_draw_is_in_frame_one(cx: &mut TestAppContext) {
    let (shell, _service, mut cx) = open("{}", cx);
    let (send, _held, probe) = ReadyProbe::fixture();
    let painted = cx.update(|window, cx| {
        shell.update(cx, |shell, cx| {
            let join = shell.rail.as_mut().unwrap();
            // The network join is what the first render builds, so this frame is that render again.
            join.network = None;
            join.devices
                .update(cx, |source, cx| source.follow_late(probe, cx));
        });
        send.try_send(seed(BLOCKS)).ok().unwrap();
        // One draw in the same turn: no task has run, so only the retry before the draw can have taken the answer.
        window.refresh();
        window.draw(cx);
        let producer = shell.read(cx).rail.as_ref().unwrap().places.read(cx);
        let laid = producer.laid.borrow();
        let rows = laid.rows.iter().map(|row| row.label.to_string());
        rows.collect::<Vec<_>>()
    });
    assert_eq!(painted[painted.len() - 4..], DEVICES, "{painted:?}");
}

#[gpui::test]
fn a_late_answer_fills_devices_while_the_rails_own_listing_still_runs(cx: &mut TestAppContext) {
    let (shell, service, mut cx) = open("{}", cx);
    let (send, held, probe) = ReadyProbe::fixture();
    follow(&shell, probe, &mut cx);
    frame(&mut cx);
    assert!(devices(&shell, &mut cx).is_empty());
    assert!(!held.is_closed(), "the probe outlives the mount");
    send.try_send(seed(BLOCKS)).ok().unwrap();
    frame(&mut cx);
    assert_eq!(devices(&shell, &mut cx), DEVICES);
    assert!(held.is_closed(), "an answered probe is let go");
    // The rail's own listing is still the owner of what the rail shows next.
    service.answer("lsblk", 0, r#"{"blockdevices":[]}"#);
    frame(&mut cx);
    assert!(devices(&shell, &mut cx).is_empty());
}

#[gpui::test]
fn the_rails_own_answer_releases_a_probe_that_is_still_running(cx: &mut TestAppContext) {
    let (shell, service, mut cx) = open("{}", cx);
    let (send, held, probe) = ReadyProbe::fixture();
    follow(&shell, probe, &mut cx);
    service.answer("lsblk", 0, BLOCKS);
    frame(&mut cx);
    assert_eq!(devices(&shell, &mut cx), DEVICES);
    assert!(held.is_closed(), "a probe nobody needs is cancelled");
    let _ = send.try_send(seed(r#"{"blockdevices":[]}"#));
    frame(&mut cx);
    assert_eq!(
        devices(&shell, &mut cx),
        DEVICES,
        "an older answer never replaces a newer one"
    );
}
