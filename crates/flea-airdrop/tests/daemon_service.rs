use std::process::{Child, Command, Stdio};
use std::time::Duration;

use flea_airdrop::daemon::{
    api,
    service::{serve, Options},
};
use flea_airdrop::radio::fake::{self, Fake};
use futures_util::StreamExt;
use tokio::sync::oneshot;
use tokio::time::{sleep, timeout};

struct Bus(Child);
impl Drop for Bus {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[tokio::test]
async fn expiry_owner_disconnect_and_explicit_release_restore_the_radio() {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("bus");
    let address = format!("unix:path={}", socket.display());
    let _bus = Bus(Command::new("dbus-daemon")
        .args(["--session", "--nofork", "--nopidfile"])
        .arg(format!("--address={address}"))
        .stdout(Stdio::null())
        .spawn()
        .unwrap());
    let observer = timeout(Duration::from_secs(5), async {
        loop {
            if let Ok(connection) = api::connect(Some(&address)).await {
                break connection;
            }
            sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    let system_bus = zbus::fdo::DBusProxy::new(&observer).await.unwrap();
    let mut announced = system_bus
        .receive_name_owner_changed_with_args(&[(0, api::NAME)])
        .await
        .unwrap();
    let (stop, stopped) = oneshot::channel();
    let service = tokio::spawn(serve(
        Fake::new(dir.path()),
        fake::probe,
        Options {
            bus: Some(address.clone()),
            polkit: false,
        },
        async {
            let _ = stopped.await;
        },
    ));
    timeout(Duration::from_secs(5), announced.next())
        .await
        .unwrap()
        .unwrap();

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
    stop.send(()).unwrap();
    timeout(Duration::from_secs(5), service)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
}
