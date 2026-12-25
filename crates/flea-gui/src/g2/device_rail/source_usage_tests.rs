//! Replacement drives at the same mount point never inherit the previous drive usage on Pending.
use super::super::super::process::{Event as ChildEvent, Handle, Job, Outcome, Runner};
use super::super::Source;
use flea::drive_usage::{MountIdentity, MountProbe, ProbeOutcome};
use flea::jsondoc;
use flea::ui_logic_device_rail::usage::DriveUsage;
use gpui::{AppContext, Entity, TestAppContext};
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

const STICK_A: &str = r#"{"blockdevices":[{"name":"sda1","path":"/dev/sda1","type":"part","label":"USB","mountpoints":["/run/media/gm/USB"],"fstype":"vfat","rm":true,"size":64000000000}]}"#;
const STICK_B: &str = r#"{"blockdevices":[{"name":"sdb1","path":"/dev/sdb1","type":"part","label":"USB","mountpoints":["/run/media/gm/USB"],"fstype":"ext4","rm":true,"size":128000000000}]}"#;

struct SwapRunner {
    lsblk: RefCell<String>,
}

impl SwapRunner {
    fn new(initial: &str) -> Self {
        Self {
            lsblk: RefCell::new(initial.into()),
        }
    }

    fn set_lsblk(&self, body: &str) {
        *self.lsblk.borrow_mut() = body.into();
    }
}

impl Runner for SwapRunner {
    fn start(&self, job: Job) -> Handle {
        let (handle, send) = Handle::detached();
        let stdout = if job.argv.first().is_some_and(|p| p == "lsblk") {
            self.lsblk.borrow().clone()
        } else {
            String::new()
        };
        let _ = send.try_send(ChildEvent::Exited(Outcome {
            stdout,
            ..Outcome::default()
        }));
        handle
    }
}

fn id(mount_id: &str, dev: &str) -> MountIdentity {
    MountIdentity {
        mount_id: mount_id.into(),
        dev: dev.into(),
    }
}

fn usage_for(source: &Entity<Source>, cx: &mut TestAppContext, path: &str) -> Option<DriveUsage> {
    source.read_with(cx, |source, _| {
        source
            .sections
            .iter()
            .flat_map(|section| section.rows.iter())
            .find(|row| row.path == path)
            .and_then(|row| row.usage)
    })
}

fn start_source(cx: &mut TestAppContext, initial: &str) -> (Rc<SwapRunner>, Entity<Source>) {
    let runner = Rc::new(SwapRunner::new(initial));
    let state = jsondoc::parse(r#"{"places":{"driveUsage":true}}"#).unwrap();
    let source = cx.new(|_| Source::new(runner.clone(), Some("host".into()), &state));
    (runner, source)
}

#[gpui::test]
fn replacement_device_at_same_mount_point_never_inherits_old_drive_usage_on_pending(
    cx: &mut TestAppContext,
) {
    let (runner, source) = start_source(cx, STICK_A);
    let phase = Arc::new(AtomicUsize::new(0));
    let phase_ref = Arc::clone(&phase);
    source.update(cx, |source, cx| {
        source.set_mount_probe_reader(Arc::new(move |paths: &[String]| {
            let step = phase_ref.load(Ordering::SeqCst);
            paths
                .iter()
                .map(|path| match step {
                    0 => MountProbe {
                        path: path.clone(),
                        mount: Some(id("35", "8:1")),
                        outcome: ProbeOutcome::Usage(DriveUsage::from_percent(80)),
                    },
                    1 => MountProbe {
                        path: path.clone(),
                        mount: Some(id("48", "8:17")),
                        outcome: ProbeOutcome::Pending,
                    },
                    _ => MountProbe {
                        path: path.clone(),
                        mount: Some(id("48", "8:17")),
                        outcome: ProbeOutcome::Usage(DriveUsage::from_percent(20)),
                    },
                })
                .collect()
        }));
        source.set_polling(true, cx);
    });
    cx.run_until_parked();
    assert_eq!(
        usage_for(&source, cx, "/run/media/gm/USB"),
        Some(DriveUsage::from_percent(80))
    );

    // Swap in a different drive at the same mount point while its first probe returns Pending.
    phase.store(1, Ordering::SeqCst);
    runner.set_lsblk(STICK_B);
    source.update(cx, |source, cx| source.poll_now(cx));
    cx.run_until_parked();
    assert_eq!(usage_for(&source, cx, "/run/media/gm/USB"), None);

    // Once the replacement probe completes, the new drive usage is shown.
    phase.store(2, Ordering::SeqCst);
    source.update(cx, |source, cx| source.poll_now(cx));
    cx.run_until_parked();
    assert_eq!(
        usage_for(&source, cx, "/run/media/gm/USB"),
        Some(DriveUsage::from_percent(20))
    );
}

#[gpui::test]
fn remount_with_new_mount_identity_and_same_device_drops_old_drive_usage_on_pending(
    cx: &mut TestAppContext,
) {
    let (_runner, source) = start_source(cx, STICK_A);
    let phase = Arc::new(AtomicUsize::new(0));
    let phase_ref = Arc::clone(&phase);
    source.update(cx, |source, cx| {
        source.set_mount_probe_reader(Arc::new(move |paths: &[String]| {
            let step = phase_ref.load(Ordering::SeqCst);
            paths
                .iter()
                .map(|path| match step {
                    0 => MountProbe {
                        path: path.clone(),
                        mount: Some(id("35", "8:1")),
                        outcome: ProbeOutcome::Usage(DriveUsage::from_percent(80)),
                    },
                    1 => MountProbe {
                        path: path.clone(),
                        mount: Some(id("35", "8:1")),
                        outcome: ProbeOutcome::Pending,
                    },
                    _ => MountProbe {
                        path: path.clone(),
                        mount: Some(id("42", "8:1")),
                        outcome: ProbeOutcome::Pending,
                    },
                })
                .collect()
        }));
        source.set_polling(true, cx);
    });
    cx.run_until_parked();
    assert_eq!(
        usage_for(&source, cx, "/run/media/gm/USB"),
        Some(DriveUsage::from_percent(80))
    );

    // Pending on the SAME mount identity keeps the cached percentage.
    phase.store(1, Ordering::SeqCst);
    source.update(cx, |source, cx| source.poll_now(cx));
    cx.run_until_parked();
    assert_eq!(
        usage_for(&source, cx, "/run/media/gm/USB"),
        Some(DriveUsage::from_percent(80))
    );

    // Pending on a DIFFERENT mount identity clears the old drive cached percentage.
    phase.store(2, Ordering::SeqCst);
    source.update(cx, |source, cx| source.poll_now(cx));
    cx.run_until_parked();
    assert_eq!(usage_for(&source, cx, "/run/media/gm/USB"), None);
}
