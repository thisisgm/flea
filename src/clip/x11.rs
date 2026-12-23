// The X11 clipboard uses checked protocol requests so a stale window cannot exit the process.
mod owner;
mod read;

use super::{control::OfferFiles, format, own, reply};
use crate::backend::opsreq::OpMsg;
use std::os::fd::AsRawFd;
use std::sync::mpsc::Sender;
use std::time::Duration;
use x11rb::connection::Connection;
use x11rb::protocol::xfixes::{self, ConnectionExt as _, SelectionEventMask};
use x11rb::protocol::xproto::{self, ConnectionExt as _, Window};
use x11rb::protocol::Event;
use x11rb::rust_connection::RustConnection;
use x11rb::{CURRENT_TIME, NONE};

pub(super) use owner::run as run_owner;
pub use read::{read_png, PngReadError};

const TOKEN_PREFIX: &str = "x11:";
const KIB: usize = 1024;
const MIB: usize = KIB * KIB;
const MAX_PAYLOAD: usize = 64 * MIB;
const BYTE_PROPERTY_FORMAT: u8 = u8::BITS as u8;
const WORD_PROPERTY_FORMAT: u8 = u32::BITS as u8;
const PROPERTY_LENGTH_UNIT: usize = std::mem::size_of::<u32>();
const XFIXES_VERSION: (u32, u32) = (5, 0);
const WATCH_POLL_INTERVAL: Duration = Duration::from_secs(1);
const WATCH_RETRIES: usize = 5;
const WATCH_RETRY_EVERY: Duration = Duration::from_secs(1);
type XResult<T> = Result<T, Box<dyn std::error::Error>>;

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        CLIPBOARD,
        XFLEA_CLIP_TOKEN,
        XFLEA_CLIP_DATA,
        UTF8_STRING,
        TARGETS,
        INCR,
        GNOME: b"x-special/gnome-copied-files",
        URI_LIST: b"text/uri-list",
        KDE_CUT: b"application/x-kde-cutselection",
        PLAIN: b"text/plain",
        PLAIN_UTF8: b"text/plain;charset=utf-8",
        PNG: b"image/png",
    }
}

struct Display {
    conn: RustConnection,
    atoms: Atoms,
    root: Window,
}

impl Display {
    fn open() -> XResult<Self> {
        let (conn, screen) = x11rb::connect(None)?;
        let root = conn.setup().roots[screen].root;
        let atoms = Atoms::new(&conn)?.reply()?;
        Ok(Self { conn, atoms, root })
    }

    fn window(&self, events: xproto::EventMask) -> XResult<Window> {
        let window = self.conn.generate_id()?;
        self.conn
            .create_window(
                x11rb::COPY_DEPTH_FROM_PARENT,
                window,
                self.root,
                0,
                0,
                1,
                1,
                0,
                xproto::WindowClass::INPUT_OUTPUT,
                0,
                &xproto::CreateWindowAux::new().event_mask(events),
            )?
            .check()?;
        Ok(window)
    }

    fn owner(&self) -> XResult<Window> {
        Ok(self
            .conn
            .get_selection_owner(self.atoms.CLIPBOARD)?
            .reply()?
            .owner)
    }

    fn token(&self, window: Window) -> XResult<Option<String>> {
        if window == NONE {
            return Ok(None);
        }
        let property = self
            .conn
            .get_property(
                false,
                window,
                self.atoms.XFLEA_CLIP_TOKEN,
                self.atoms.UTF8_STRING,
                0,
                format::TOKEN_HEX_LEN.div_ceil(PROPERTY_LENGTH_UNIT) as u32,
            )?
            .reply();
        match property {
            Ok(value) if value.format == BYTE_PROPERTY_FORMAT && value.bytes_after == 0 => {
                let token = std::str::from_utf8(&value.value)
                    .ok()
                    .filter(|token| format::is_token(token));
                Ok(token.map(|token| format!("{TOKEN_PREFIX}{token}")))
            }
            Ok(_) => Ok(None),
            Err(x11rb::errors::ReplyError::X11Error(error))
                if error.error_kind == x11rb::protocol::ErrorKind::Window =>
            {
                Ok(None)
            }
            Err(error) => Err(error.into()),
        }
    }

    // The short grab covers verification and clear. Selection conversions need a different client.
    fn clear_if_current(&self, window: Window, token: Option<&str>) -> XResult<bool> {
        self.conn.grab_server()?.check()?;
        let cleared = (|| {
            if self.owner()? != window || self.token(window)?.as_deref() != token {
                return Ok(false);
            }
            self.conn
                .set_selection_owner(NONE, self.atoms.CLIPBOARD, CURRENT_TIME)?
                .check()?;
            Ok(self.owner()? == NONE)
        })();
        self.conn.ungrab_server()?.check()?;
        cleared
    }

    fn watch_selection(&self) -> XResult<bool> {
        use x11rb::connection::RequestConnection;
        if self
            .conn
            .extension_information(xfixes::X11_EXTENSION_NAME)?
            .is_none()
        {
            return Ok(false);
        }
        let version = self
            .conn
            .xfixes_query_version(XFIXES_VERSION.0, XFIXES_VERSION.1)?
            .reply()?;
        if version.major_version == 0 {
            return Ok(false);
        }
        let window = self.window(xproto::EventMask::NO_EVENT)?;
        self.conn
            .xfixes_select_selection_input(
                window,
                self.atoms.CLIPBOARD,
                SelectionEventMask::SET_SELECTION_OWNER
                    | SelectionEventMask::SELECTION_WINDOW_DESTROY
                    | SelectionEventMask::SELECTION_CLIENT_CLOSE,
            )?
            .check()?;
        Ok(true)
    }

    fn poll_socket(&self, remaining: Duration) -> XResult<()> {
        super::wire::poll_in(
            self.conn.stream().as_raw_fd(),
            remaining.as_millis().max(1) as u32,
        )?;
        Ok(())
    }
}

fn clipboard_error(error: Box<dyn std::error::Error>) -> String {
    format!("the X11 clipboard could not be accessed ({error})")
}

pub fn set(op: &str, paths: &[String]) -> Result<String, String> {
    own::spawn_owner(op, paths).map(|token| format!("{TOKEN_PREFIX}{token}"))
}

pub fn get() -> Result<OfferFiles, String> {
    read::selection()
        .map(|(_, _, got)| got)
        .map_err(clipboard_error)
}

pub fn clear(token: &str) -> Result<bool, String> {
    if !token
        .strip_prefix(TOKEN_PREFIX)
        .is_some_and(format::is_token)
    {
        return Ok(false);
    }
    (|| {
        let display = Display::open()?;
        display.clear_if_current(display.owner()?, Some(token))
    })()
    .map_err(clipboard_error)
}

pub fn clear_cut(paths: &[String]) -> Result<bool, String> {
    (|| {
        let (display, window, got) = read::selection()?;
        if got.op != "cut" || got.paths != paths {
            return Ok(false);
        }
        let token = (!got.token.is_empty()).then_some(got.token.as_str());
        display.clear_if_current(window, token)
    })()
    .map_err(clipboard_error)
}

fn watch_loop(
    display: Display,
    events: bool,
    replies: &Sender<OpMsg>,
    last: &mut String,
    retries_left: &mut usize,
) -> XResult<()> {
    let mut selected = false;
    loop {
        let mut image = false;
        let line = match get() {
            Ok(got) => {
                image = got.op == "image";
                reply::changed(&got.op, &got.paths, &got.token, got.skipped)
            }
            Err(error) => {
                // Separate an unreadable selection from a dropped watcher connection.
                display.owner()?;
                reply::none_error(&error)
            }
        };
        // An image is named by its type alone, so one selected again may be another image.
        if line != *last || (selected && image) {
            *last = line.clone();
            if replies.send(OpMsg::Meta { line }).is_err() {
                return Ok(());
            }
        }
        if events {
            while !matches!(
                display.conn.wait_for_event()?,
                Event::XfixesSelectionNotify(_)
            ) {}
            selected = true;
        } else {
            std::thread::sleep(WATCH_POLL_INTERVAL);
            display.owner()?;
        }
        *retries_left = WATCH_RETRIES;
    }
}

fn watch_with_retry(replies: Sender<OpMsg>, retry_every: Duration) {
    let connect = || -> XResult<(Display, bool)> {
        let display = Display::open()?;
        let events = display.watch_selection()?;
        Ok((display, events))
    };
    let mut session = match connect() {
        Ok(session) => Ok(session),
        Err(error) => {
            let line = reply::none_error(&clipboard_error(error));
            let _ = replies.send(OpMsg::Meta { line });
            return;
        }
    };
    let mut last = String::new();
    let mut retries_left = WATCH_RETRIES;
    loop {
        let Err(error) = session.and_then(|(display, events)| {
            watch_loop(display, events, &replies, &mut last, &mut retries_left)
        }) else {
            return;
        };
        if retries_left == 0 {
            let line = reply::none_error(&format!(
                "the clipboard connection was lost: {}",
                clipboard_error(error)
            ));
            let _ = replies.send(OpMsg::Meta { line });
            return;
        }
        retries_left -= 1;
        std::thread::sleep(retry_every);
        session = connect();
    }
}

pub fn watch(replies: Sender<OpMsg>) {
    std::thread::spawn(move || watch_with_retry(replies, WATCH_RETRY_EVERY));
}
