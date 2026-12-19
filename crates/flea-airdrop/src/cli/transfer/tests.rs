use std::net::Ipv6Addr;
use std::process::{Child, Command};

use futures_util::StreamExt;

use crate::daemon::{api, service};
use crate::radio::{
    fake,
    types::{Backend, Error, Link},
};

use crate::net::receiver::{Options, Receiver, ReceiverEvent};
use crate::net::tls::Identity;
use crate::proto::receiver;

use super::*;

struct Bus(Child);

impl Drop for Bus {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct RestoreFailure(fake::Fake);

impl Backend for RestoreFailure {
    async fn up(&mut self) -> Result<Link, Error> {
        self.0.up().await
    }

    async fn down(&mut self) -> Result<(), Error> {
        self.0.down().await?;
        Err(Error::no_radio("Wi-Fi restoration failed."))
    }

    async fn recover(&mut self) -> Result<(), Error> {
        self.0.recover().await
    }
}

#[tokio::test]
async fn send_survives_discovery_release_and_reports_restore_failure_separately() {
    let radio_dir = tempfile::tempdir().unwrap();
    let bus = format!("unix:path={}", radio_dir.path().join("bus").display());
    let _bus = Bus(Command::new("dbus-daemon")
        .args(["--session", "--nofork", "--nopidfile"])
        .arg(format!("--address={bus}"))
        .spawn()
        .unwrap());
    let browse_conn = timeout(Duration::from_secs(5), async {
        loop {
            if let Ok(conn) = api::connect(Some(&bus)).await {
                break conn;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    let dbus = zbus::fdo::DBusProxy::new(&browse_conn).await.unwrap();
    let mut names = dbus
        .receive_name_owner_changed_with_args(&[(0, api::NAME)])
        .await
        .unwrap();
    let (stop, stopped) = tokio::sync::oneshot::channel();
    let daemon = tokio::spawn(service::serve(
        RestoreFailure(fake::Fake::new(radio_dir.path())),
        fake::probe,
        service::Options {
            bus: Some(bus.clone()),
            polkit: false,
        },
        async {
            let _ = stopped.await;
        },
    ));
    timeout(Duration::from_secs(5), names.next())
        .await
        .unwrap()
        .unwrap();
    let browse = Lease::acquire_on(api::radio(&browse_conn).await.unwrap(), 60, true)
        .await
        .unwrap_or_else(|error| panic!("{}", error.reason));
    let send_conn = api::connect(Some(&bus)).await.unwrap();
    let lease = Lease::acquire_on(api::radio(&send_conn).await.unwrap(), 60, true)
        .await
        .unwrap_or_else(|error| panic!("{}", error.reason));
    let source = tempfile::tempdir().unwrap();
    let note = source.path().join("note.txt");
    std::fs::write(&note, "a delivered note").unwrap();
    let destination = tempfile::tempdir().unwrap();
    let (receiver, mut events) = Receiver::bind(
        SocketAddrV6::new(Ipv6Addr::LOCALHOST, 0, 0, 0),
        &Identity::generate().unwrap(),
        Options::new(
            receiver::Config::new("Peer"),
            destination.path().to_path_buf(),
        ),
    )
    .await
    .unwrap();
    let addr = receiver.local_addr().unwrap();
    let task = tokio::spawn(receiver.run());
    let mut output = Vec::new();
    let send = send_to(
        addr,
        0,
        "Peer".into(),
        vec![note],
        Sender::new(sender::Config::new("Sender", "0123456789ab")).unwrap(),
        |event| {
            output.push(event);
            Ok(())
        },
    );
    let send = async {
        tokio::select! {
            result = send => result,
            reason = lease.ended() => Err(Failure::radio(reason)),
        }
    };
    let receive = async {
        let mut browse = Some(browse);
        while let Some(event) = events.recv().await {
            match event {
                ReceiverEvent::Request(request) => {
                    browse
                        .take()
                        .unwrap()
                        .release()
                        .await
                        .unwrap_or_else(|error| panic!("{}", error.reason));
                    assert!(radio_dir.path().join("sys/class/net/awdl0").exists());
                    request.accept();
                }
                ReceiverEvent::Received { .. } => return,
                ReceiverEvent::Failed { reason, .. } => panic!("{reason}"),
                _ => {}
            }
        }
        panic!("receiver exited");
    };
    let (result, ()) = timeout(Duration::from_secs(10), async {
        tokio::join!(send, receive)
    })
    .await
    .unwrap();
    let mut warnings = Vec::new();
    assert!(send_result(result, lease.release().await, &mut warnings).is_ok());
    assert_eq!(
        std::fs::read_to_string(radio_dir.path().join("owly-fake/calls")).unwrap(),
        "up\ndown\n",
    );
    let terminal: Vec<_> = output
        .iter()
        .filter_map(|event| event["event"].as_str())
        .filter(|kind| matches!(*kind, "sent" | "failed"))
        .collect();
    assert_eq!(terminal, ["sent"]);
    assert!(String::from_utf8(warnings)
        .unwrap()
        .contains("Wi-Fi restoration failed."));
    assert_eq!(
        std::fs::read_to_string(destination.path().join("note.txt")).unwrap(),
        "a delivered note"
    );
    task.abort();
    stop.send(()).unwrap();
    timeout(Duration::from_secs(5), daemon)
        .await
        .unwrap()
        .unwrap()
        .unwrap();
}

#[test]
fn the_exact_mac_keeps_its_scoped_address_without_mdns() {
    let peer: MacAddr = "86:08:04:8a:2b:f4".parse().unwrap();
    let local: SocketAddrV6 = "[fe80::1%7]:8770".parse().unwrap();
    let target = direct_target(local, peer).unwrap();
    assert_eq!(target.to_string(), "[fe80::8408:4ff:fe8a:2bf4%7]:8770");
    assert!(direct_target(target, peer).is_none());
}
