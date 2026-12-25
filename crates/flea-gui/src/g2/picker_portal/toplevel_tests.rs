//! The caller's window over a compositor stand-in that speaks the Wayland wire format, and every way to have no parent.
use super::*;
use flea::ui_logic_picker_portal::request;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::thread::{spawn, JoinHandle};
use wayland_client::protocol::wl_compositor::WlCompositor;

const CALLER: &str = r#"{"parent_window":"wayland:caller-handle","modal":true}"#;

delegate_noop!(Events: WlCompositor);
delegate_noop!(Events: ignore WlSurface);

// One request as the compositor heard it: the object's interface, the opcode, and the arguments' bytes.
type Heard = (&'static str, u16, Vec<u8>);

fn word(bytes: &[u8], at: usize) -> u32 {
    u32::from_ne_bytes(bytes[at..at + 4].try_into().expect("one word"))
}

// Sample: "ab" is the length 3 with its NUL, then the bytes padded to a whole word.
fn text(value: &str) -> Vec<u8> {
    let mut out = (value.len() as u32 + 1).to_ne_bytes().to_vec();
    out.extend(value.bytes());
    out.resize(out.len() + 4 - value.len() % 4, 0);
    out
}

fn send(socket: &mut UnixStream, object: u32, opcode: u32, args: &[u8]) {
    let mut message = object.to_ne_bytes().to_vec();
    message.extend((((8 + args.len()) as u32) << 16 | opcode).to_ne_bytes());
    message.extend(args);
    socket.write_all(&message).expect("the client reads events");
}

// Answers the registry and sync requests and records the rest until the client hangs up.
fn compositor(mut socket: UnixStream, globals: &'static [&'static str]) -> JoinHandle<Vec<Heard>> {
    spawn(move || {
        let mut objects = std::collections::HashMap::from([(1, "wl_display")]);
        let mut heard = Vec::new();
        let mut head = [0; 8];
        while socket.read_exact(&mut head).is_ok() {
            let (object, packed) = (word(&head, 0), word(&head, 4));
            let opcode = packed as u16;
            let mut args = vec![0; (packed >> 16) as usize - 8];
            socket.read_exact(&mut args).expect("a whole request");
            let interface = objects[&object];
            match (interface, opcode) {
                ("wl_display", 0) => send(&mut socket, word(&args, 0), 0, &[0; 4]),
                ("wl_display", 1) => {
                    objects.insert(word(&args, 0), "wl_registry");
                    for (name, interface) in globals.iter().enumerate() {
                        let name = (name as u32).to_ne_bytes();
                        let global = [&name[..], &text(interface), &1u32.to_ne_bytes()].concat();
                        send(&mut socket, word(&args, 0), 0, &global);
                    }
                }
                ("wl_registry", 0) => {
                    let bound = globals[word(&args, 0) as usize];
                    objects.insert(word(&args, args.len() - 4), bound);
                }
                ("wl_compositor", 0) => {
                    objects.insert(word(&args, 0), "wl_surface");
                }
                _ => {
                    if (interface, opcode) == ("zxdg_importer_v2", 1) {
                        objects.insert(word(&args, 0), "zxdg_imported_v2");
                    }
                    heard.push((interface, opcode, args));
                }
            }
        }
        heard
    })
}

// The owner stands in for gpui: its connection and its surface outlive the import made on them.
fn imported(globals: &'static [&'static str]) -> (bool, u32, Vec<Heard>) {
    let (client, server) = UnixStream::pair().expect("a socket pair");
    let served = compositor(server, globals);
    let owner = Connection::from_socket(client).expect("the owner's connection");
    let (found, queue) = registry_queue_init::<Events>(&owner).expect("the owner's registry");
    let binder: WlCompositor = found
        .bind(&queue.handle(), 1..=1, ())
        .expect("wl_compositor");
    let surface = binder.create_surface(&queue.handle(), ());
    let id = surface.id().protocol_id();
    // SAFETY: owner and surface live until the end of this function, past the import.
    let parent = unsafe {
        ForeignParent::import(
            owner.backend().display_ptr().cast(),
            surface.id().as_ptr().cast(),
            "caller-handle",
        )
    };
    let attached = parent.is_some();
    drop(parent);
    drop((surface, binder, found, queue, owner));
    (attached, id, served.join().expect("the compositor"))
}

#[test]
fn the_import_parents_the_picker_and_is_destroyed_with_it() {
    let (attached, surface, heard) = imported(&["wl_compositor", "zxdg_importer_v2"]);
    assert!(attached);
    let calls: Vec<_> = heard.iter().map(|(on, opcode, _)| (*on, *opcode)).collect();
    // zxdg_importer_v2: destroy 0, import_toplevel 1. zxdg_imported_v2: destroy 0, set_parent_of 1.
    assert_eq!(
        calls,
        [
            ("zxdg_importer_v2", 1),
            ("zxdg_importer_v2", 0),
            ("zxdg_imported_v2", 1),
            ("zxdg_imported_v2", 0),
        ]
    );
    assert_eq!(heard[0].2[4..], text("caller-handle"));
    assert_eq!(heard[2].2, surface.to_ne_bytes());
}

#[test]
fn a_compositor_without_xdg_foreign_is_asked_for_nothing() {
    let (attached, _, heard) = imported(&["wl_compositor"]);
    assert!(!attached);
    assert_eq!(heard, []);
}

#[test]
fn only_a_modal_request_with_a_parent_is_a_dialog() {
    assert_eq!(kind(&request(CALLER)), WindowKind::Dialog);
    for plain in [
        "{}",
        r#"{"modal":true}"#,
        r#"{"parent_window":"wayland:caller-handle","modal":false}"#,
        r#"{"parent_window":"x11:2a00007","modal":true}"#,
    ] {
        assert_eq!(kind(&request(plain)), WindowKind::Normal, "{plain}");
    }
}

#[gpui::test]
fn a_window_with_no_wayland_surface_opens_unparented(cx: &mut gpui::TestAppContext) {
    let window = cx.add_window(|_, _| gpui::Empty);
    let attached = window
        .update(cx, |_, window, _| {
            ForeignParent::attach(&request(CALLER), window).is_some()
        })
        .expect("the test window");
    assert!(!attached);
}
