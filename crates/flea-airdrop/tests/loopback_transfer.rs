use std::fs;
use std::net::{Ipv6Addr, SocketAddrV6};
use std::path::Path;
use std::time::Duration;

use flea_airdrop::net::receiver::{Options, Receiver, ReceiverEvent};
use flea_airdrop::net::sender::{Payload, Sender};
use flea_airdrop::net::tls::{self, Identity};
use flea_airdrop::proto::mdns::SUPPORTS_DVZIP;
use flea_airdrop::proto::receiver;
use flea_airdrop::proto::sender::{self, Outcome};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::task::JoinHandle;
use tokio::time::timeout;
use tokio_rustls::TlsConnector;

struct Running {
    addr: SocketAddrV6,
    events: tokio::sync::mpsc::Receiver<ReceiverEvent>,
    task: JoinHandle<()>,
}

impl Running {
    async fn start(path: &Path) -> Self {
        Self::with_idle_timeout(path, Duration::from_secs(60)).await
    }

    async fn with_idle_timeout(path: &Path, idle_timeout: Duration) -> Self {
        let mut options = Options::new(
            receiver::Config::new("Loopback receiver"),
            path.to_path_buf(),
        );
        options.idle_timeout = idle_timeout;
        let (receiver, events) = Receiver::bind(
            SocketAddrV6::new(Ipv6Addr::LOCALHOST, 0, 0, 0),
            &Identity::generate().unwrap(),
            options,
        )
        .await
        .unwrap();
        let addr = receiver.local_addr().unwrap();
        Self {
            addr,
            events,
            task: tokio::spawn(receiver.run()),
        }
    }

    async fn next(&mut self) -> ReceiverEvent {
        timeout(Duration::from_secs(10), self.events.recv())
            .await
            .unwrap()
            .unwrap()
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.task.abort();
    }
}

#[tokio::test]
async fn tls12_and_tls13_discover_on_ipv6() {
    let dir = tempfile::tempdir().unwrap();
    let server = Running::start(dir.path()).await;
    for version in [&rustls::version::TLS12, &rustls::version::TLS13] {
        let config = tls::client_config_with_versions(None, &[version]).unwrap();
        let stream = TcpStream::connect(server.addr).await.unwrap();
        let mut tls = TlsConnector::from(config)
            .connect(tls::server_name(), stream)
            .await
            .unwrap();
        tls.write_all(&sender::discover_request()).await.unwrap();
        tls.flush().await.unwrap();
        let mut buf = [0; 4096];
        let read = timeout(Duration::from_secs(5), tls.read(&mut buf))
            .await
            .unwrap()
            .unwrap();
        assert!(buf[..read].starts_with(b"HTTP/1.1 200 OK\r\n"));
        assert_eq!(
            tls.get_ref().1.protocol_version(),
            Some(if std::ptr::eq(version, &rustls::version::TLS12) {
                rustls::ProtocolVersion::TLSv1_2
            } else {
                rustls::ProtocolVersion::TLSv1_3
            })
        );
    }
}

#[tokio::test]
async fn ask_and_upload_stream_to_a_new_name() {
    let source = tempfile::tempdir().unwrap();
    let file = source.path().join("field.txt");
    let contents = vec![b'F'; 32768];
    fs::write(&file, &contents).unwrap();
    let destination = tempfile::tempdir().unwrap();
    fs::write(destination.path().join("field.txt"), b"original").unwrap();
    let mut server = Running::start(destination.path()).await;
    let sender = Sender::new(sender::Config::new("Loopback sender", "0123456789ab")).unwrap();
    assert_eq!(
        sender
            .discover(server.addr)
            .await
            .unwrap()
            .unwrap()
            .computer_name,
        "Loopback receiver"
    );
    let payload = Payload::Files(vec![file]);
    for flags in [0, SUPPORTS_DVZIP] {
        let send = sender.send(server.addr, &payload, flags, None);
        let receive = async {
            loop {
                match server.next().await {
                    ReceiverEvent::Request(request) => request.accept(),
                    ReceiverEvent::Received { paths, .. } => return paths,
                    ReceiverEvent::Failed { reason, .. } => panic!("{reason}"),
                    _ => {}
                }
            }
        };
        let (outcome, paths) = tokio::join!(send, receive);
        assert_eq!(outcome.unwrap(), Outcome::Delivered);
        assert_eq!(paths.len(), 1);
        assert_eq!(fs::read(&paths[0]).unwrap(), contents);
    }
    assert_eq!(
        fs::read(destination.path().join("field.txt")).unwrap(),
        b"original"
    );
    assert_eq!(fs::read_dir(destination.path()).unwrap().count(), 3);
}

#[tokio::test]
async fn folder_send_rejects_a_regular_appledouble_name_before_ask() {
    let source = tempfile::tempdir().unwrap();
    let folder = source.path().join("Folder");
    fs::create_dir(&folder).unwrap();
    let file = folder.join("._notes.txt");
    fs::write(&file, b"hello").unwrap();
    let destination = tempfile::tempdir().unwrap();
    let mut server = Running::start(destination.path()).await;
    let sender = Sender::new(sender::Config::new("Loopback sender", "0123456789ab")).unwrap();
    let payload = Payload::Files(vec![folder]);
    for flags in [0, SUPPORTS_DVZIP] {
        let error = tokio::select! {
            result = timeout(Duration::from_secs(5), sender.send(server.addr, &payload, flags, None)) => {
                result.unwrap().unwrap_err()
            }
            event = server.events.recv() => panic!("unexpected receiver event: {event:?}"),
        };
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
        assert!(
            error.to_string().contains(file.to_str().unwrap()),
            "{error}"
        );
        assert!(error.to_string().contains("AppleDouble"), "{error}");
    }
    assert_eq!(fs::read_dir(destination.path()).unwrap().count(), 0);
}

#[tokio::test]
async fn declines_and_accepts_urls() {
    let dir = tempfile::tempdir().unwrap();
    let mut server = Running::start(dir.path()).await;
    let sender = Sender::new(sender::Config::new("Loopback sender", "0123456789ab")).unwrap();
    let urls = vec!["https://example.com/data".to_string()];
    let payload = Payload::Urls(urls.clone());
    for accept in [false, true] {
        let send = sender.send(server.addr, &payload, 0, None);
        let receive = async {
            loop {
                match server.next().await {
                    ReceiverEvent::Request(request) if accept => request.accept(),
                    ReceiverEvent::Request(request) => {
                        request.decline();
                        break;
                    }
                    ReceiverEvent::Urls { urls: actual, .. } => {
                        assert_eq!(actual, urls);
                        break;
                    }
                    ReceiverEvent::Failed { reason, .. } => panic!("{reason}"),
                    _ => {}
                }
            }
        };
        let (outcome, ()) = tokio::join!(send, receive);
        assert_eq!(
            outcome.unwrap(),
            if accept {
                Outcome::Delivered
            } else {
                Outcome::Declined
            }
        );
    }
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[tokio::test]
async fn cancelled_upload_leaves_no_staged_files() {
    interrupted_upload(false).await;
}

#[tokio::test]
async fn stalled_upload_reports_failure_and_discards_staging() {
    interrupted_upload(true).await;
}

async fn interrupted_upload(stall: bool) {
    use flea_airdrop::net::sender::prepare;
    use flea_airdrop::proto::archive::compress::Compressor;
    use std::io::Read;

    let source = tempfile::tempdir().unwrap();
    let path = source.path().join("cancel.txt");
    fs::write(&path, vec![b'a'; 8192]).unwrap();
    let (offer, mut file, len) = prepare(&[path], Compressor::Gzip).unwrap();
    let mut compressed = Vec::new();
    file.read_to_end(&mut compressed).unwrap();

    let destination = tempfile::tempdir().unwrap();
    let mut server = Running::with_idle_timeout(destination.path(), Duration::from_secs(1)).await;
    let stream = TcpStream::connect(server.addr).await.unwrap();
    let mut tls = TlsConnector::from(tls::client_config(None).unwrap())
        .connect(tls::server_name(), stream)
        .await
        .unwrap();
    let config = sender::Config::new("Cancellation sender", "0123456789ab");
    let id = "30634b58-f99a-44ed-90d0-4637a1d9d3ce";
    tls.write_all(&sender::ask_request(&config, id, &offer))
        .await
        .unwrap();
    tls.flush().await.unwrap();
    let ReceiverEvent::Request(request) = server.next().await else {
        panic!("expected /Ask");
    };
    let transfer = request.id;
    request.accept();
    let mut response = [0; 4096];
    let received = timeout(Duration::from_secs(5), tls.read(&mut response))
        .await
        .unwrap()
        .unwrap();
    assert!(response[..received].starts_with(b"HTTP/1.1 200 OK\r\n"));
    tls.write_all(&sender::upload_head(id, Compressor::Gzip, len))
        .await
        .unwrap();
    tls.write_all(&compressed[..compressed.len() - 8])
        .await
        .unwrap();
    tls.flush().await.unwrap();
    if !stall {
        tls.shutdown().await.unwrap();
    }
    loop {
        match server.next().await {
            ReceiverEvent::Failed { id, reason } => {
                assert_eq!(id, transfer);
                if stall {
                    assert!(reason.contains("timed out"), "{reason}");
                }
                break;
            }
            ReceiverEvent::Received { .. } => panic!("incomplete archive was published"),
            _ => {}
        }
    }
    assert_eq!(fs::read_dir(destination.path()).unwrap().count(), 0);
}
