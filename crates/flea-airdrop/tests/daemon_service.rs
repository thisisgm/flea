use std::collections::HashMap;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use flea_airdrop::daemon::{
    api,
    service::{serve, Options},
};
use flea_airdrop::radio::fake::{self, Fake};
use flea_airdrop::radio::types::{Backend, Error, Link};
use futures_util::StreamExt;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;
use tokio::time::{sleep, timeout};
use zbus::Connection;

struct Bus(Child);
impl Drop for Bus {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

const DEADLINE: Duration = Duration::from_secs(10);

async fn private_bus(root: &Path) -> (Bus, String, Connection) {
    let socket = root.join("bus");
    let address = format!("unix:path={}", socket.display());
    let bus = Bus(Command::new("dbus-daemon")
        .args(["--session", "--nofork", "--nopidfile"])
        .arg(format!("--address={address}"))
        .stdout(Stdio::null())
        .spawn()
        .unwrap());
    let observer = timeout(DEADLINE, async {
        loop {
            if let Ok(connection) = api::connect(Some(&address)).await {
                break connection;
            }
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    (bus, address, observer)
}

async fn start_service(
    backend: impl Backend + Sync + 'static,
    address: &str,
    observer: &Connection,
) -> (oneshot::Sender<()>, JoinHandle<Result<(), String>>) {
    let system_bus = zbus::fdo::DBusProxy::new(observer).await.unwrap();
    let mut announced = system_bus
        .receive_name_owner_changed_with_args(&[(0, api::NAME)])
        .await
        .unwrap();
    let (stop, stopped) = oneshot::channel();
    let service = tokio::spawn(serve(
        backend,
        fake::probe,
        Options {
            bus: Some(address.to_string()),
            polkit: false,
        },
        async {
            let _ = stopped.await;
        },
    ));
    timeout(DEADLINE, announced.next()).await.unwrap().unwrap();
    (stop, service)
}

#[tokio::test]
async fn expiry_owner_disconnect_and_explicit_release_restore_the_radio() {
    let dir = tempfile::tempdir().unwrap();
    let (_bus, address, observer) = private_bus(dir.path()).await;
    let (stop, service) = start_service(Fake::new(dir.path()), &address, &observer).await;
    let monitor = api::radio(&observer).await.unwrap();
    let mut changes = monitor.receive_radio_state().await.unwrap();
    let iface = dir.path().join("sys/class/net/awdl0");
    for expected in ["expired", "owner-gone", "released"] {
        let client = api::connect(Some(&address)).await.unwrap();
        let proxy = api::radio(&client).await.unwrap();
        let (lease, _) = proxy
            .acquire(if expected == "expired" { 1 } else { 60 })
            .await
            .unwrap();
        assert!(iface.exists());
        assert_eq!(
            api::api_error(&monitor.release(lease).await.unwrap_err())
                .unwrap()
                .0,
            "StaleLease"
        );
        if expected == "released" {
            proxy.release(lease).await.unwrap();
            assert!(!iface.exists());
        }
        drop(proxy);
        if expected != "expired" {
            drop(client);
        }
        timeout(Duration::from_secs(5), async {
            while let Some(signal) = changes.next().await {
                let args = signal.args().unwrap();
                if args.lease == lease && args.state == "idle" {
                    assert_eq!(args.reason, expected);
                    return;
                }
            }
            panic!("StateChanged stream ended.");
        })
        .await
        .unwrap();
        assert!(!iface.exists());
    }
    for expected in ["released", "expired", "owner-gone"] {
        let browse = api::connect(Some(&address)).await.unwrap();
        let browse_proxy = api::radio(&browse).await.unwrap();
        let (discovery, link) = browse_proxy
            .acquire_shared(if expected == "expired" { 0 } else { 60 })
            .await
            .unwrap();
        let send = api::connect(Some(&address)).await.unwrap();
        let send_proxy = api::radio(&send).await.unwrap();
        let (transfer, shared_link) = send_proxy.acquire_shared(60).await.unwrap();
        assert_ne!(transfer, discovery);
        assert_eq!(
            api::LinkInfo::from_dict(&link),
            api::LinkInfo::from_dict(&shared_link)
        );
        let mut leases = monitor.receive_lease_ended().await.unwrap();
        assert!(send_proxy.release(discovery).await.is_err());
        if expected == "released" {
            browse_proxy.release(discovery).await.unwrap();
        }
        drop(browse_proxy);
        if expected == "owner-gone" {
            drop(browse);
        }
        let signal = timeout(Duration::from_secs(5), leases.next())
            .await
            .unwrap()
            .unwrap();
        let ended = signal.args().unwrap();
        assert_eq!((ended.lease, ended.reason.as_str()), (discovery, expected));
        assert!(iface.exists());
        assert_eq!(monitor.current_state().await.unwrap(), "up");
        assert!(send_proxy.lease_active(transfer).await.unwrap());
        assert!(!send_proxy.lease_active(discovery).await.unwrap());
        send_proxy.release(transfer).await.unwrap();
        assert!(!iface.exists());
    }
    let calls = std::fs::read_to_string(dir.path().join("owly-fake/calls")).unwrap();
    assert_eq!(calls, "up\ndown\n".repeat(6));
    stop.send(()).unwrap();
    timeout(Duration::from_secs(5), service)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
}

async fn owner_rules(observer: &Connection) -> Vec<String> {
    let dbus = zbus::fdo::DBusProxy::new(observer).await.unwrap();
    let daemon = dbus
        .get_name_owner(api::NAME.try_into().unwrap())
        .await
        .unwrap();
    let reply = observer
        .call_method(
            Some("org.freedesktop.DBus"),
            "/org/freedesktop/DBus",
            Some("org.freedesktop.DBus.Debug.Stats"),
            "GetAllMatchRules",
            &(),
        )
        .await
        .unwrap();
    let mut rules: HashMap<String, Vec<String>> = reply.body().deserialize().unwrap();
    rules
        .remove(daemon.as_str())
        .unwrap_or_default()
        .into_iter()
        .filter(|rule| rule.contains("NameOwnerChanged"))
        .collect()
}

async fn churn(address: &str, cycles: usize) {
    for _ in 0..cycles {
        api::connect(Some(address))
            .await
            .unwrap()
            .close()
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn idle_daemon_subscribes_to_no_owner_changes() {
    timeout(DEADLINE, async {
        let dir = tempfile::tempdir().unwrap();
        let (_bus, address, observer) = private_bus(dir.path()).await;
        let (stop, service) = start_service(Fake::new(dir.path()), &address, &observer).await;

        assert!(owner_rules(&observer).await.is_empty());
        churn(&address, 10).await;
        assert!(owner_rules(&observer).await.is_empty());

        let client = api::connect(Some(&address)).await.unwrap();
        let owner = client.unique_name().unwrap();
        let proxy = api::radio(&client).await.unwrap();
        let (first, _) = proxy.acquire_shared(60).await.unwrap();
        let (second, _) = proxy.acquire_shared(60).await.unwrap();
        let rules = owner_rules(&observer).await;
        assert_eq!(rules.len(), 1, "{rules:?}");
        assert!(rules[0].contains(&format!("arg0='{owner}'")), "{rules:?}");
        proxy.release(first).await.unwrap();
        assert_eq!(owner_rules(&observer).await, rules);
        proxy.release(second).await.unwrap();
        assert!(owner_rules(&observer).await.is_empty());

        drop(proxy);
        client.close().await.unwrap();
        churn(&address, 10).await;
        assert!(owner_rules(&observer).await.is_empty());
        stop.send(()).unwrap();
        service.await.unwrap().unwrap();
    })
    .await
    .unwrap();
}

struct SlowUp {
    fake: Fake,
    gate: Option<(oneshot::Sender<()>, oneshot::Receiver<()>)>,
}

impl Backend for SlowUp {
    async fn up(&mut self) -> Result<Link, Error> {
        let (entered, resume) = self.gate.take().unwrap();
        entered.send(()).unwrap();
        resume.await.unwrap();
        self.fake.up().await
    }

    async fn down(&mut self) -> Result<(), Error> {
        self.fake.down().await
    }

    async fn recover(&mut self) -> Result<(), Error> {
        self.fake.recover().await
    }
}

#[tokio::test]
async fn slow_acquire_survives_bus_churn_and_releases_disconnected_holder() {
    timeout(DEADLINE, async {
        let dir = tempfile::tempdir().unwrap();
        let (_bus, address, observer) = private_bus(dir.path()).await;
        let (entered, starting) = oneshot::channel();
        let (resume, waiting) = oneshot::channel();
        let fake = SlowUp {
            fake: Fake::new(dir.path()),
            gate: Some((entered, waiting)),
        };
        let (stop, service) = start_service(fake, &address, &observer).await;
        let client = api::connect(Some(&address)).await.unwrap();
        let proxy = api::radio(&client).await.unwrap();
        let (acquired, ()) = tokio::join!(proxy.acquire_shared(60), async {
            starting.await.unwrap();
            churn(&address, 200).await;
            resume.send(()).unwrap();
        });
        let (lease, _) = acquired.unwrap();

        let monitor = api::radio(&observer).await.unwrap();
        let (other, _) = monitor.acquire_shared(60).await.unwrap();
        let mut ended = monitor.receive_lease_ended().await.unwrap();
        drop(proxy);
        let ((), disconnected) = tokio::join!(churn(&address, 10), async {
            client.close().await.unwrap();
            ended.next().await.unwrap()
        });
        let args = disconnected.args().unwrap();
        assert_eq!((args.lease, args.reason.as_str()), (lease, "owner-gone"));
        assert!(!monitor.lease_active(lease).await.unwrap());
        assert!(monitor.lease_active(other).await.unwrap());
        let rules = owner_rules(&observer).await;
        assert_eq!(rules.len(), 1, "{rules:?}");
        let owner = observer.unique_name().unwrap();
        assert!(rules[0].contains(&format!("arg0='{owner}'")), "{rules:?}");

        monitor.release(other).await.unwrap();
        assert!(owner_rules(&observer).await.is_empty());
        assert!(!dir.path().join("sys/class/net/awdl0").exists());
        assert_eq!(
            std::fs::read_to_string(dir.path().join("owly-fake/calls")).unwrap(),
            "up\ndown\n"
        );
        stop.send(()).unwrap();
        service.await.unwrap().unwrap();
    })
    .await
    .unwrap();
}

#[tokio::test]
async fn radio_restart_waits_for_a_browse_lease_to_end() {
    timeout(DEADLINE, async {
        use tokio::io::{AsyncBufReadExt, BufReader};
        use tokio::process::Command;

        let dir = tempfile::tempdir().unwrap();
        let (_bus, address, observer) = private_bus(dir.path()).await;
        let (stop, service) = start_service(Fake::new(dir.path()), &address, &observer).await;
        let browse = api::radio(&observer).await.unwrap();
        let (lease, _) = browse.acquire_shared(60).await.unwrap();
        let mut radio = Command::new(env!("CARGO_BIN_EXE_flea-airdrop"));
        radio
            .args(["radio", "up", "--json", "--for", "1"])
            .env("XDG_RUNTIME_DIR", dir.path())
            .env("DBUS_SYSTEM_BUS_ADDRESS", &address)
            .kill_on_drop(true);
        let busy = radio.output().await.unwrap();
        assert!(!busy.status.success());
        let event: serde_json::Value = serde_json::from_slice(&busy.stdout).unwrap();
        assert_eq!(event["code"], "busy");

        let mut restart = radio
            .arg("--retry-busy")
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut events = BufReader::new(restart.stdout.take().unwrap()).lines();
        assert!(timeout(Duration::from_millis(320), events.next_line())
            .await
            .is_err());
        browse.release(lease).await.unwrap();
        let ready = events.next_line().await.unwrap().unwrap();
        let ready: serde_json::Value = serde_json::from_str(&ready).unwrap();
        assert_eq!(ready["event"], "ready");
        assert!(restart.wait().await.unwrap().success());
        stop.send(()).unwrap();
        service.await.unwrap().unwrap();
    })
    .await
    .unwrap();
}

#[path = "daemon_service/native.rs"]
mod native;
