use super::{
    clipboard_error, format, Display, OfferFiles, XResult, BYTE_PROPERTY_FORMAT, MAX_PAYLOAD, MIB,
    PROPERTY_LENGTH_UNIT, WORD_PROPERTY_FORMAT,
};
use std::time::{Duration, Instant};
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{
    Atom, AtomEnum, ConnectionExt as _, EventMask, GetPropertyReply, Property, Window,
};
use x11rb::protocol::Event;
use x11rb::{CURRENT_TIME, NONE};

const READ_TIMEOUT: Duration = Duration::from_secs(3);
const READ_ATTEMPTS: usize = 2;

#[derive(Debug)]
pub enum PngReadError {
    TooLarge,
    Timeout,
    Unavailable(String),
}

impl PngReadError {
    pub fn into_message(self) -> String {
        match self {
            Self::TooLarge => "the clipboard image is too large to paste".into(),
            Self::Timeout => "the clipboard did not answer".into(),
            Self::Unavailable(message) => message,
        }
    }
}

pub fn read_png(max_bytes: usize, timeout: Duration) -> Result<Vec<u8>, PngReadError> {
    let read = || -> XResult<Vec<u8>> {
        let display = Display::open()?;
        if display.owner()? == NONE {
            return Ok(Vec::new());
        }
        let reader = Reader {
            window: display.window(EventMask::PROPERTY_CHANGE)?,
            display: &display,
            deadline: Instant::now() + timeout,
            max_bytes,
        };
        Ok(reader.bytes(display.atoms.PNG)?.unwrap_or_default())
    };
    read().map_err(|error| match error.downcast_ref::<ReadLimit>() {
        Some(ReadLimit::Size(_)) => PngReadError::TooLarge,
        Some(ReadLimit::Timeout) => PngReadError::Timeout,
        None => PngReadError::Unavailable(clipboard_error(error)),
    })
}

pub(super) fn selection() -> XResult<(Display, Window, OfferFiles)> {
    let display = Display::open()?;
    let deadline = Instant::now() + READ_TIMEOUT;
    for _ in 0..READ_ATTEMPTS {
        let owner = display.owner()?;
        if owner == NONE {
            return Ok((display, owner, OfferFiles::none()));
        }
        let token = display.token(owner)?;
        let reader = Reader {
            window: display.window(EventMask::PROPERTY_CHANGE)?,
            display: &display,
            deadline,
            max_bytes: MAX_PAYLOAD,
        };
        let offer = reader.read();
        if display.owner()? == owner && display.token(owner)? == token {
            let mut got = offer?;
            if !matches!(got.op.as_str(), "none" | "text") {
                got.token = token.unwrap_or_default();
            }
            return Ok((display, owner, got));
        }
    }
    Err("the X11 clipboard changed while it was being read".into())
}

struct Reader<'a> {
    window: Window,
    display: &'a Display,
    deadline: Instant,
    max_bytes: usize,
}

#[derive(Debug)]
enum ReadLimit {
    Size(usize),
    Timeout,
}

impl std::fmt::Display for ReadLimit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Size(cap) => write!(
                f,
                "the X11 clipboard payload passed its {} MiB cap",
                cap / MIB
            ),
            Self::Timeout => f.write_str("the X11 clipboard read timed out"),
        }
    }
}

impl std::error::Error for ReadLimit {}

impl Reader<'_> {
    fn read(&self) -> XResult<OfferFiles> {
        let atoms = &self.display.atoms;
        let targets = self.target(atoms.TARGETS)?.filter(|reply| {
            reply.type_ == u32::from(AtomEnum::ATOM) && reply.format == WORD_PROPERTY_FORMAT
        });
        let offers = |atom| {
            targets.as_ref().is_none_or(|reply| {
                reply
                    .value32()
                    .is_some_and(|mut values| values.any(|value| value == atom))
            })
        };
        if offers(atoms.GNOME)
            && let Some((op, paths, skipped)) = self
                .bytes(atoms.GNOME)?
                .as_deref()
                .and_then(format::parse_gnome)
                && !paths.is_empty() {
                    return files(op, paths, skipped);
                }
        if offers(atoms.URI_LIST)
            && let Some(bytes) = self.bytes(atoms.URI_LIST)? {
                let (paths, skipped) = format::parse_urilist(&bytes);
                if !paths.is_empty() {
                    let cut = offers(atoms.KDE_CUT)
                        && self
                            .bytes(atoms.KDE_CUT)?
                            .is_some_and(|bytes| format::parse_kde_cut(&bytes));
                    return files(if cut { "cut" } else { "copy" }.into(), paths, skipped);
                }
            }
        let mut got = OfferFiles::none();
        let text = [
            atoms.UTF8_STRING,
            atoms.PLAIN_UTF8,
            atoms.PLAIN,
            AtomEnum::STRING.into(),
        ];
        if targets.is_some() && offers(atoms.PNG) {
            got.op = "image".into();
        } else if targets.is_some() && text.into_iter().any(offers) {
            got.op = "text".into();
        }
        Ok(got)
    }

    fn next_event(&self) -> XResult<Event> {
        loop {
            let remaining = self.deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(ReadLimit::Timeout.into());
            }
            if let Some(event) = self.display.conn.poll_for_event()? {
                return Ok(event);
            }
            self.display.poll_socket(remaining)?;
        }
    }

    fn target(&self, atom: Atom) -> XResult<Option<GetPropertyReply>> {
        let display = self.display;
        let property = display.atoms.XFLEA_CLIP_DATA;
        display
            .conn
            .convert_selection(
                self.window,
                display.atoms.CLIPBOARD,
                atom,
                property,
                CURRENT_TIME,
            )?
            .check()?;
        loop {
            if let Event::SelectionNotify(event) = self.next_event()?
                && event.requestor == self.window
                    && event.selection == display.atoms.CLIPBOARD
                    && event.target == atom
                {
                    return if event.property == property {
                        self.property(self.max_bytes).map(Some)
                    } else {
                        Ok(None)
                    };
                }
        }
    }

    fn property(&self, cap: usize) -> XResult<GetPropertyReply> {
        let display = self.display;
        let reply = display
            .conn
            .get_property(
                true,
                self.window,
                display.atoms.XFLEA_CLIP_DATA,
                AtomEnum::ANY,
                0,
                cap.div_ceil(PROPERTY_LENGTH_UNIT) as u32,
            )?
            .reply()?;
        if reply.bytes_after != 0 || reply.value.len() > cap {
            return Err(ReadLimit::Size(self.max_bytes).into());
        }
        Ok(reply)
    }

    fn bytes(&self, atom: Atom) -> XResult<Option<Vec<u8>>> {
        let Some(reply) = self.target(atom)? else {
            return Ok(None);
        };
        if reply.type_ != self.display.atoms.INCR {
            return Ok((reply.format == BYTE_PROPERTY_FORMAT).then_some(reply.value));
        }
        let mut out = Vec::new();
        loop {
            if let Event::PropertyNotify(event) = self.next_event()?
                && event.window == self.window
                    && event.atom == self.display.atoms.XFLEA_CLIP_DATA
                    && event.state == Property::NEW_VALUE
                {
                    let chunk = self.property(self.max_bytes - out.len())?;
                    if chunk.format != BYTE_PROPERTY_FORMAT {
                        return Err("the X11 clipboard sent an invalid payload".into());
                    }
                    if chunk.value.is_empty() {
                        return Ok(Some(out));
                    }
                    out.extend(chunk.value);
                }
        }
    }
}

fn files(op: String, paths: Vec<String>, skipped: usize) -> XResult<OfferFiles> {
    format::check_path_cap(&paths)?;
    Ok(OfferFiles {
        op,
        paths,
        skipped,
        token: String::new(),
        owner_pid: None,
    })
}
