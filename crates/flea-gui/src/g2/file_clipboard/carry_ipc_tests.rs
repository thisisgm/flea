//! Separate Shells exchange carry requests on a seeded GPUI test scheduler.
use super::{
    carry::Carrying,
    carry_bus::request,
    carry_clock::Clock,
    carry_sim::Network,
    carry_wire::Offer,
    m9_g2rows_25_rig::{answer, edit, open, reply, Handle},
};
use crate::ipc::server::{Event, Server};
use flea::ipc::client;
use gpui::TestAppContext;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

#[path = "carry_lifetime_tests.rs"]
mod lifetime;

const SOURCE: u32 = 1;
const PEER: u32 = 2;

struct Fixture {
    root: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let output = Command::new("mktemp")
            .args(["-d", "/tmp/flea-carry.XXXXXX"])
            .output()
            .unwrap();
        assert!(output.status.success());
        let root = PathBuf::from(String::from_utf8(output.stdout).unwrap().trim());
        fs::write(root.join(".flea-test-sandbox"), "carry IPC regression\n").unwrap();
        fs::create_dir(root.join("source")).unwrap();
        fs::create_dir_all(root.join("dest/folder")).unwrap();
        fs::write(root.join("source/a.txt"), "captured carry\n").unwrap();
        Self { root }
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        assert!(
            self.root.is_absolute()
                && self.root.parent() == Some(Path::new("/tmp"))
                && self.root.join(".flea-test-sandbox").is_file()
        );
        fs::remove_dir_all(&self.root).unwrap();
    }
}

struct Endpoint {
    cx: TestAppContext,
    handle: Handle,
    clock: Clock,
    lines: Box<dyn FnMut() -> Vec<String>>,
}

impl Endpoint {
    fn new(
        scheduler_app: &TestAppContext,
        network: &Network,
        pid: u32,
        folder: &Path,
        names: &[&str],
    ) -> Self {
        let text = gpui_platform::current_platform(true).text_system();
        let mut cx = scheduler_app
            .new_app_builder()
            .with_text_system(text)
            .build();
        let (sim, inbox) = network.connect(pid);
        let clock = cx.update(|cx| {
            let ipc = &mut cx.default_global::<Carrying>().ipc;
            ipc.bus.sim = sim;
            ipc.clock.clone()
        });
        let (handle, mut lines) = open(&mut cx, folder.to_str().unwrap(), names);
        edit(&mut cx, handle, |_, window, cx| {
            cx.spawn_in(window, async move |shell, cx| {
                while let Ok((request, answer)) = inbox.recv().await {
                    let reply = shell.update_in(cx, |shell, window, cx| {
                        shell.carry_ipc_call(&request, window, cx)
                    });
                    if let Ok(Some(reply)) = reply {
                        let _ = answer.try_send(reply);
                    }
                }
            })
            .detach();
        });
        lines();
        Endpoint {
            cx,
            handle,
            clock,
            lines: Box::new(lines),
        }
    }
    fn source(scheduler_app: &TestAppContext, network: &Network, fixture: &Fixture) -> Self {
        Self::new(
            scheduler_app,
            network,
            SOURCE,
            &fixture.root.join("source"),
            &["a.txt"],
        )
    }

    fn peer(scheduler_app: &TestAppContext, network: &Network, fixture: &Fixture) -> Self {
        Self::new(
            scheduler_app,
            network,
            PEER,
            &fixture.root.join("dest"),
            &["folder"],
        )
    }

    fn lift(&mut self, fixture: &Fixture) {
        edit(&mut self.cx, self.handle, |shell, window, cx| {
            assert!(shell.carry_lift(window, cx));
        });
        answer(
            &mut self.cx,
            self.handle,
            &[fixture.root.join("source/a.txt").to_str().unwrap()],
        );
        self.cx.run_until_parked();
    }

    fn call(&mut self, function: &str, arguments: Vec<String>) -> String {
        let call = request(function, arguments);
        let reply = edit(&mut self.cx, self.handle, |shell, window, cx| {
            shell.carry_ipc_call(&call, window, cx).unwrap()
        });
        assert_eq!(reply.code, 0, "{}", reply.stderr);
        self.cx.run_until_parked();
        reply.stdout.trim().to_owned()
    }

    fn peek(&mut self) -> Offer {
        Offer::decode(&self.call("carryPeek", vec![String::new()]), &self.clock)
            .expect("SOURCE_MUST_EXPOSE_CAPTURED_CARRY_OVER_IPC")
    }

    fn active(&mut self) -> bool {
        edit(&mut self.cx, self.handle, |shell, _, cx| {
            shell.carry_riding_or_pending(cx)
        })
    }

    fn land(&mut self, dest: &Path) -> String {
        (self.lines)();
        edit(&mut self.cx, self.handle, |shell, window, cx| {
            shell.carry_land(0, dest.to_str().unwrap(), false, false, window, cx)
        });
        self.cx.run_until_parked();
        let mut sent = (self.lines)();
        if sent.iter().any(|line| line.contains(r#""c":"collisions""#)) {
            reply(
                &mut self.cx,
                self.handle,
                r#"{"t":"collisions","id":1,"total":0,"names":[],"mergeable":false}"#,
            );
            self.cx.run_until_parked();
            sent.extend((self.lines)());
        }
        sent.join("\n")
    }
}

#[test]
fn carry_ipc_two_endpoints_land_once_and_clear_the_source() {
    let fixture = Fixture::new();
    let scheduler_app = TestAppContext::builder().with_seed(0).build();
    let network = Network::default();
    let mut source = Endpoint::source(&scheduler_app, &network, &fixture);
    let mut dest = Endpoint::peer(&scheduler_app, &network, &fixture);
    source.lift(&fixture);
    let token = source.peek().token;
    assert!(dest.active(), "PEER_MUST_SEE_CARRY");
    let target = fixture.root.join("dest/folder");
    let sent = dest.land(&target);
    assert!(
        sent.contains(r#""c":"collisions""#)
            && sent.contains(r#""op":"move""#)
            && sent.contains(fixture.root.join("source/a.txt").to_str().unwrap())
            && sent.contains(target.to_str().unwrap()),
        "IPC_CARRY_MUST_USE_OP1: {sent}"
    );
    assert!(!source.active(), "SOURCE_CARRY_MUST_CLEAR");
    assert_eq!(source.call("carryClaim", vec![token]), "false");
    assert!(!dest.land(&target).contains(r#""c":"collisions""#));
}

#[test]
fn carry_ipc_peer_escape_cancels_the_source_and_its_offer() {
    let fixture = Fixture::new();
    let scheduler_app = TestAppContext::builder().with_seed(1).build();
    let network = Network::default();
    let mut source = Endpoint::source(&scheduler_app, &network, &fixture);
    let mut dest = Endpoint::peer(&scheduler_app, &network, &fixture);
    source.lift(&fixture);
    let token = source.peek().token;
    assert!(edit(&mut dest.cx, dest.handle, |shell, window, cx| shell
        .carry_escape(window, cx)));
    scheduler_app.run_until_parked();
    assert!(!source.active());
    assert_eq!(source.call("carryPeek", vec![token.clone()]), "");
    dest.call("carryOffer", vec![SOURCE.to_string(), token.clone()]);
    assert!(!dest.active());
    assert_eq!(source.call("carryClaim", vec![token]), "false");
    assert!(!dest
        .land(&fixture.root.join("dest/folder"))
        .contains(r#""c":"collisions""#));
}

#[test]
fn carry_ipc_refused_source_grant_moves_nothing() {
    let fixture = Fixture::new();
    let scheduler_app = TestAppContext::builder().with_seed(2).build();
    let network = Network::default();
    let mut source = Endpoint::source(&scheduler_app, &network, &fixture);
    let mut dest = Endpoint::peer(&scheduler_app, &network, &fixture);
    source.lift(&fixture);
    network.disconnect(SOURCE);
    assert!(dest.active(), "PEER_COPY_MUST_RIDE_UNTIL_THE_CLAIM");
    let sent = dest.land(&fixture.root.join("dest/folder"));
    assert!(
        !sent.contains(r#""c":"collisions""#) && !sent.contains(r#""op":"move""#),
        "UNGRANTED_LANDING_MUST_NOT_REACH_OP1: {sent}"
    );
    assert!(!dest.active());
}

#[test]
fn carry_ipc_unix_socket_round_trip() {
    let fixture = Fixture::new();
    let cx = TestAppContext::builder().with_seed(0).build();
    let mut source = Endpoint::source(&cx, &Network::default(), &fixture);
    source.lift(&fixture);
    let expected = source.peek();
    let server = Server::bind(&fixture.root).unwrap();
    let path = server.path();
    let reply = std::thread::scope(|scope| {
        // Server::bind returns after listen, so the connector never polls a pathname for readiness.
        let client = scope.spawn(|| {
            let reply = client::exchange(path, &request("carryPeek", vec![String::new()]));
            // A client failure before dispatch must also wake the receiving test.
            server.events.close();
            reply
        });
        let Ok(Event::Call { request, answer }) = server.events.recv_blocking() else {
            panic!(
                "carryPeek did not reach the Shell: {:?}",
                client.join().unwrap()
            );
        };
        edit(&mut source.cx, source.handle, |shell, window, cx| {
            shell.ipc(Event::Call { request, answer }, window, cx)
        });
        client.join().unwrap().unwrap()
    });
    assert_eq!(reply.code, 0);
    assert_eq!(Offer::decode(&reply.stdout, &source.clock), Some(expected));
}
