//! Fast D-Bus short-circuit for empty `gio mount -li` listings so idle launches avoid gio's 500 ms sleep.
use super::process::{Job, Outcome};
use async_io::Timer;
use futures_lite::future;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use zbus::{
    zvariant::{OwnedObjectPath, OwnedValue, Structure, Value},
    Connection, Proxy,
};

const TIMEOUT: Duration = Duration::from_millis(250);
const DBUS_SERVICE: &str = "org.freedesktop.DBus";
const DBUS_PATH: &str = "/org/freedesktop/DBus";
const DBUS_IFACE: &str = "org.freedesktop.DBus";
const DAEMON: &str = "org.gtk.vfs.Daemon";
const TRACKER_PATH: &str = "/org/gtk/vfs/mounttracker";
const TRACKER_IFACE: &str = "org.gtk.vfs.MountTracker";
const MONITOR_PATH: &str = "/org/gtk/Private/RemoteVolumeMonitor";
const MONITOR_IFACE: &str = "org.gtk.Private.RemoteVolumeMonitor";
const UDISKS2_MONITOR: &str = "org.gtk.vfs.UDisks2VolumeMonitor";

// Exact D-Bus wire signature for org.gtk.vfs.MountTracker.ListMounts2: a(sossssssbay(aya{sv})ay).
type GvfsMount = (
    String,
    OwnedObjectPath,
    String,
    String,
    String,
    String,
    String,
    String,
    bool,
    Vec<u8>,
    (Vec<u8>, HashMap<String, OwnedValue>),
    Vec<u8>,
);

/// Short-circuits `gio mount -li` over D-Bus when active GVFS services prove zero mounts/volumes exist;
/// otherwise delegates to `fallback`.
pub(super) fn run_fast_or(
    job: Job,
    control: &super::process::Control,
    send: &async_channel::Sender<super::process::Event>,
    fallback: fn(Job, &super::process::Control, &async_channel::Sender<super::process::Event>),
) {
    if let Some(outcome) = fast_empty_gio_listing(&job, &control.kill) {
        let _ = send.send_blocking(super::process::Event::Started);
        let _ = send.send_blocking(super::process::Event::Exited(outcome));
        return;
    }
    fallback(job, control, send);
}

/// Returns `Some(empty Outcome)` when active GVFS D-Bus services prove zero mounts and zero phone/remote volumes exist.
/// Any present mount/volume, cancellation, or D-Bus error returns `None` to fall back to `gio mount -li`.
fn fast_empty_gio_listing(job: &Job, cancelled: &AtomicBool) -> Option<Outcome> {
    if !is_gio_mount_list(job) || cancelled.load(Ordering::SeqCst) {
        return None;
    }
    let empty = future::block_on(future::or(
        async { query_all_empty(cancelled).await },
        async {
            Timer::after(TIMEOUT).await;
            false
        },
    ));
    (empty && !cancelled.load(Ordering::SeqCst)).then(|| Outcome {
        code: 0,
        stdout: String::new(),
        stderr: String::new(),
    })
}

fn is_gio_mount_list(job: &Job) -> bool {
    job.argv.len() == 3
        && job.argv[0] == "gio"
        && job.argv[1] == "mount"
        && job.argv[2] == "-li"
        && job.native_args.is_empty()
        && job.stdin.is_none()
}

async fn query_all_empty(cancelled: &AtomicBool) -> bool {
    let Ok(conn) = Connection::session().await else {
        return false;
    };
    if cancelled.load(Ordering::SeqCst) {
        return false;
    }
    let Ok((names, activatable)) = bus_names(&conn).await else {
        return false;
    };
    // If any GVFS daemon or volume monitor is activatable but not yet owned on the bus,
    // fall back to `gio mount -li` so D-Bus activation can discover attached phones/remotes.
    if has_unowned_activatable_gvfs(&names, &activatable) {
        return false;
    }
    if names.iter().any(|name| name == DAEMON) && !mount_tracker_empty(&conn).await {
        return false;
    }
    for service in names.iter().filter(|name| is_volume_monitor(name)) {
        if cancelled.load(Ordering::SeqCst) {
            return false;
        }
        let check_volumes = service != UDISKS2_MONITOR;
        if !monitor_empty(&conn, service, check_volumes).await {
            return false;
        }
    }
    true
}

fn is_volume_monitor(name: &str) -> bool {
    name.starts_with("org.gtk.vfs.") && name.ends_with("VolumeMonitor")
}

fn has_unowned_activatable_gvfs(owned: &[String], activatable: &[String]) -> bool {
    activatable
        .iter()
        .any(|name| (name == DAEMON || is_volume_monitor(name)) && !owned.iter().any(|o| o == name))
}

async fn bus_names(conn: &Connection) -> zbus::Result<(Vec<String>, Vec<String>)> {
    let proxy = Proxy::new(conn, DBUS_SERVICE, DBUS_PATH, DBUS_IFACE).await?;
    let owned: Vec<String> = proxy.call("ListNames", &()).await?;
    let activatable: Vec<String> = proxy.call("ListActivatableNames", &()).await?;
    Ok((owned, activatable))
}

async fn mount_tracker_empty(conn: &Connection) -> bool {
    let Ok(proxy) = Proxy::new(conn, DAEMON, TRACKER_PATH, TRACKER_IFACE).await else {
        return false;
    };
    let reply: zbus::Result<Vec<GvfsMount>> = proxy.call("ListMounts2", &(true,)).await;
    matches!(reply, Ok(mounts) if mounts.is_empty())
}

async fn monitor_empty(conn: &Connection, service: &str, check_volumes: bool) -> bool {
    let Ok(proxy) = Proxy::new(conn, service, MONITOR_PATH, MONITOR_IFACE).await else {
        return false;
    };
    let Ok(reply) = proxy.call_method("List", &()).await else {
        return false;
    };
    let body = reply.body();
    let Ok(fields) = body.deserialize::<Structure<'_>>() else {
        return false;
    };
    monitor_fields_empty(fields.fields(), check_volumes)
}

fn monitor_fields_empty(fields: &[Value<'_>], check_volumes: bool) -> bool {
    let [Value::Array(_drives), Value::Array(volumes), Value::Array(mounts)] = fields else {
        return false;
    };
    mounts.is_empty() && (!check_volumes || volumes.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use zbus::zvariant::{Array, Type};

    #[test]
    fn dbus_signature_matches_gvfs_mount_tracker() {
        assert_eq!(Vec::<GvfsMount>::SIGNATURE, "a(sossssssbay(aya{sv})ay)");
    }

    #[test]
    fn monitor_fields_empty_checks_mounts_and_optional_volumes() {
        let empty = || Value::Array(Array::from(Vec::<String>::new()));
        let non_empty = || Value::Array(Array::from(vec!["x".to_string()]));
        assert!(monitor_fields_empty(
            &[non_empty(), non_empty(), empty()],
            false
        ));
        assert!(!monitor_fields_empty(
            &[empty(), non_empty(), empty()],
            true
        ));
        assert!(!monitor_fields_empty(
            &[empty(), empty(), non_empty()],
            false
        ));
        assert!(monitor_fields_empty(&[empty(), empty(), empty()], true));
    }

    #[test]
    fn unowned_activatable_gvfs_forces_gio_fallback() {
        let activatable = vec![
            DAEMON.to_string(),
            "org.gtk.vfs.MTPVolumeMonitor".to_string(),
            "org.freedesktop.Notifications".to_string(),
        ];
        assert!(has_unowned_activatable_gvfs(&[], &activatable));
        assert!(has_unowned_activatable_gvfs(
            &[DAEMON.to_string()],
            &activatable
        ));
        assert!(!has_unowned_activatable_gvfs(
            &[
                DAEMON.to_string(),
                "org.gtk.vfs.MTPVolumeMonitor".to_string(),
            ],
            &activatable
        ));
    }

    #[test]
    fn fast_path_matches_only_plain_gio_mount_li() {
        let matching = Job::c_locale(vec!["gio".into(), "mount".into(), "-li".into()]);
        assert!(is_gio_mount_list(&matching));
        for other in [
            Job::plain(&["gio", "mount", "-l"]),
            Job::plain(&["gio", "mount", "-u", "/mnt/a"]),
            Job::plain(&["lsblk", "--json"]),
        ] {
            assert!(!is_gio_mount_list(&other));
        }
    }
}
