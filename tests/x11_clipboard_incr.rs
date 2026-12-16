use std::io::Write;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{
    Atom, AtomEnum, ConnectionExt as _, CreateWindowAux, EventMask, GetPropertyReply, Property,
    Window, WindowClass,
};
use x11rb::protocol::Event;
use x11rb::rust_connection::RustConnection;
use x11rb::{COPY_DEPTH_FROM_PARENT, CURRENT_TIME, NONE};

const SHORT_WAIT: Duration = Duration::from_secs(3);
// Must exceed the owner's 10 s INCR_IDLE_TIMEOUT.
const IDLE_WAIT: Duration = Duration::from_secs(15);
const LARGE_BYTES: usize = 300 * 1024;
// The 16-byte clipboard token is sent as hex to --clip-own on stdin.
const TOKEN_HEX_LEN: usize = 32;

fn wait<T>(timeout: Duration, description: &str, mut check: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + timeout;
    loop {
        if let Some(value) = check() {
            return value;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {description}"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

struct Owner(Child);

impl Owner {
    fn start(path: &str) -> Self {
        let mut owner = Self(
            Command::new(env!("CARGO_BIN_EXE_flea"))
                .arg("--clip-own")
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .spawn()
                .unwrap(),
        );
        let mut stdin = owner.0.stdin.take().unwrap();
        write!(stdin, "cut\0{}\0{path}\0", "a".repeat(TOKEN_HEX_LEN)).unwrap();
        owner
    }
}

impl Drop for Owner {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct Selection {
    conn: RustConnection,
    window: Window,
    clipboard: Atom,
    target: Atom,
    property: Atom,
    incr: Atom,
}

impl Selection {
    fn open() -> Self {
        let (conn, screen) = x11rb::connect(None).unwrap();
        let window = conn.generate_id().unwrap();
        conn.create_window(
            COPY_DEPTH_FROM_PARENT,
            window,
            conn.setup().roots[screen].root,
            0,
            0,
            1,
            1,
            0,
            WindowClass::INPUT_OUTPUT,
            0,
            &CreateWindowAux::new().event_mask(EventMask::PROPERTY_CHANGE),
        )
        .unwrap()
        .check()
        .unwrap();
        let atom = |name| conn.intern_atom(false, name).unwrap().reply().unwrap().atom;
        Self {
            clipboard: atom(b"CLIPBOARD"),
            target: atom(b"x-special/gnome-copied-files"),
            property: atom(b"XFLEA_TEST_INCR"),
            incr: atom(b"INCR"),
            conn,
            window,
        }
    }

    fn owner(&self) -> Window {
        self.conn
            .get_selection_owner(self.clipboard)
            .unwrap()
            .reply()
            .unwrap()
            .owner
    }

    fn take_ownership(&self) {
        self.conn
            .set_selection_owner(self.window, self.clipboard, CURRENT_TIME)
            .unwrap()
            .check()
            .unwrap();
        assert_eq!(self.owner(), self.window);
    }

    fn request(&self, property: Atom) -> Atom {
        self.conn
            .convert_selection(
                self.window,
                self.clipboard,
                self.target,
                property,
                CURRENT_TIME,
            )
            .unwrap()
            .check()
            .unwrap();
        wait(SHORT_WAIT, "SelectionNotify", || {
            match self.conn.poll_for_event().unwrap() {
                Some(Event::SelectionNotify(event)) => Some(event.property),
                _ => None,
            }
        })
    }

    fn read(&self, delete: bool) -> GetPropertyReply {
        self.conn
            .get_property(
                delete,
                self.window,
                self.property,
                AtomEnum::ANY,
                0,
                LARGE_BYTES as u32,
            )
            .unwrap()
            .reply()
            .unwrap()
    }

    fn start(&self) {
        assert_eq!(self.request(self.property), self.property);
        assert_eq!(self.read(false).type_, self.incr);
    }

    fn drain(&self) -> Vec<u8> {
        assert_eq!(self.read(true).type_, self.incr);
        let mut data = Vec::new();
        loop {
            wait(SHORT_WAIT, "INCR chunk", || {
                matches!(self.conn.poll_for_event().unwrap(), Some(Event::PropertyNotify(event))
                    if event.atom == self.property && event.state == Property::NEW_VALUE)
                .then_some(())
            });
            let chunk = self.read(true);
            assert_eq!(chunk.type_, self.target);
            assert_eq!(chunk.bytes_after, 0);
            if chunk.value.is_empty() {
                return data;
            }
            data.extend(chunk.value);
        }
    }

    fn subscribed(&self) -> bool {
        let masks = self
            .conn
            .get_window_attributes(self.window)
            .unwrap()
            .reply()
            .unwrap()
            .all_event_masks;
        masks & EventMask::STRUCTURE_NOTIFY != EventMask::NO_EVENT
    }
}

#[test]
#[ignore = "requires an isolated X11 display with WAYLAND_DISPLAY unset"]
fn abandoned_incr_reuses_property_and_selection_clear_drains() {
    assert!(std::env::var_os("WAYLAND_DISPLAY").is_none());
    let client = Selection::open();
    assert_eq!(
        client.owner(),
        NONE,
        "the isolated clipboard must start empty"
    );
    let path = format!("/{}", "a".repeat(LARGE_BYTES));
    let mut owner = Owner::start(&path);
    let original = wait(SHORT_WAIT, "clipboard owner", || {
        let window = client.owner();
        (window != NONE).then_some(window)
    });
    client.start();
    assert_eq!(
        client.request(client.property),
        NONE,
        "in-flight property must be reserved"
    );
    let other_property = client
        .conn
        .intern_atom(false, b"XFLEA_TEST_INCR_OTHER")
        .unwrap()
        .reply()
        .unwrap()
        .atom;
    assert_eq!(
        client.request(other_property),
        other_property,
        "a different property on the same requestor must accept a transfer"
    );
    assert!(client.subscribed());
    wait(IDLE_WAIT, "abandoned INCR to expire", || {
        (!client.subscribed()).then_some(())
    });
    assert_eq!(client.owner(), original);
    client.read(true);
    client.start();
    println!("PASS stalled INCR expires and the same property accepts a retry");

    client.take_ownership();
    assert_eq!(client.drain(), format!("cut\nfile://{path}").into_bytes());
    let status = wait(SHORT_WAIT, "former clipboard owner to exit", || {
        owner.0.try_wait().unwrap()
    });
    assert!(
        status.success(),
        "former clipboard owner exited with {status}"
    );
    println!("PASS SelectionClear drains the active INCR and the former owner exits cleanly");
}
