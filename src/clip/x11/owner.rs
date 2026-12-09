use super::{format, own, Display, XResult};
use std::collections::HashMap;
use x11rb::connection::{Connection, RequestConnection};
use x11rb::errors::ReplyError;
use x11rb::protocol::xproto::{
    Atom, AtomEnum, ChangeWindowAttributesAux, ConnectionExt as _, EventMask, PropMode, Property,
    SelectionNotifyEvent, SelectionRequestEvent, Window, SELECTION_NOTIFY_EVENT,
};
use x11rb::protocol::Event;
use x11rb::wrapper::ConnectionExt as _;
use x11rb::{CURRENT_TIME, NONE};

pub(in crate::clip) fn run(op: &str, paths: &[String], token: &str) -> Result<(), String> {
    serve(op, paths, token).map_err(super::clipboard_error)
}

fn serve(op: &str, paths: &[String], token: &str) -> XResult<()> {
    let display = Display::open()?;
    let conn = &display.conn;
    let atoms = &display.atoms;
    let window = display.window(EventMask::NO_EVENT)?;
    let mut payloads = HashMap::new();
    for (mime, bytes) in format::payloads(op, paths, token) {
        let atom = match mime {
            format::PLAIN => atoms.PLAIN,
            format::PLAIN_UTF8 => atoms.PLAIN_UTF8,
            format::UTF8_STRING => atoms.UTF8_STRING,
            format::GNOME => atoms.GNOME,
            format::URILIST => atoms.URI_LIST,
            format::KDE_CUT => atoms.KDE_CUT,
            _ => continue,
        };
        payloads.insert(atom, bytes);
    }
    let plain = std::str::from_utf8(&payloads[&atoms.UTF8_STRING])?;
    let latin1 = plain
        .chars()
        .map(|ch| u8::try_from(ch).unwrap_or(b'?'))
        .collect();
    payloads.insert(AtomEnum::STRING.into(), latin1);
    let targets: Vec<_> = [atoms.TARGETS]
        .into_iter()
        .chain(payloads.keys().copied())
        .collect();
    conn.change_property8(
        PropMode::REPLACE,
        window,
        atoms.XFLEA_CLIP_TOKEN,
        atoms.UTF8_STRING,
        token.as_bytes(),
    )?
    .check()?;
    conn.set_selection_owner(window, atoms.CLIPBOARD, CURRENT_TIME)?
        .check()?;
    if display.owner()? != window {
        return Err("X11 did not accept the clipboard owner".into());
    }
    own::announce_ready()?;

    let mut transfers = Transfers {
        display: &display,
        payloads,
        pending: HashMap::new(),
        chunk_size: conn
            .maximum_request_bytes()
            .saturating_sub(32)
            .min(256 * 1024),
    };
    loop {
        match conn.wait_for_event()? {
            Event::SelectionClear(event)
                if event.owner == window
                    && event.selection == atoms.CLIPBOARD
                    && event.response_type & 0x80 == 0 =>
            {
                return Ok(());
            }
            Event::SelectionRequest(event)
                if event.owner == window && event.selection == atoms.CLIPBOARD =>
            {
                transfers.request(event, &targets)?;
            }
            Event::PropertyNotify(event) if event.state == Property::DELETE => {
                transfers.advance(event.window, event.atom)?;
            }
            Event::DestroyNotify(event) => transfers
                .pending
                .retain(|(window, _), _| *window != event.window),
            _ => {}
        }
    }
}

struct Transfers<'a> {
    display: &'a Display,
    payloads: HashMap<Atom, Vec<u8>>,
    pending: HashMap<(Window, Atom), (Atom, usize)>,
    chunk_size: usize,
}

impl Transfers<'_> {
    fn request(&mut self, request: SelectionRequestEvent, targets: &[Atom]) -> XResult<()> {
        let conn = &self.display.conn;
        let window = request.requestor;
        let property = if request.property == NONE {
            request.target
        } else {
            request.property
        };
        let accepted = if self.pending.contains_key(&(window, property)) {
            false
        } else if request.target == self.display.atoms.TARGETS {
            checked(
                conn.change_property32(
                    PropMode::REPLACE,
                    window,
                    property,
                    AtomEnum::ATOM,
                    targets,
                )?
                .check(),
            )?
        } else if let Some(bytes) = self.payloads.get(&request.target) {
            if bytes.len() <= self.chunk_size {
                checked(
                    conn.change_property8(
                        PropMode::REPLACE,
                        window,
                        property,
                        request.target,
                        bytes,
                    )?
                    .check(),
                )?
            } else {
                self.begin(window, property, request.target, bytes.len())?
            }
        } else {
            false
        };
        let notice = SelectionNotifyEvent {
            response_type: SELECTION_NOTIFY_EVENT,
            sequence: 0,
            time: request.time,
            requestor: window,
            selection: request.selection,
            target: request.target,
            property: if accepted { property } else { NONE },
        };
        if !checked(
            conn.send_event(false, window, EventMask::NO_EVENT, notice)?
                .check(),
        )? {
            self.finish(window, property)?;
        }
        Ok(())
    }

    fn begin(
        &mut self,
        window: Window,
        property: Atom,
        target: Atom,
        length: usize,
    ) -> XResult<bool> {
        if self.pending.len() >= 32 {
            return Ok(false);
        }
        let conn = &self.display.conn;
        let mask = EventMask::PROPERTY_CHANGE | EventMask::STRUCTURE_NOTIFY;
        if !checked(
            conn.change_window_attributes(
                window,
                &ChangeWindowAttributesAux::new().event_mask(mask),
            )?
            .check(),
        )? {
            return Ok(false);
        }
        if !checked(
            conn.change_property32(
                PropMode::REPLACE,
                window,
                property,
                self.display.atoms.INCR,
                &[length as u32],
            )?
            .check(),
        )? {
            self.finish(window, property)?;
            return Ok(false);
        }
        self.pending.insert((window, property), (target, 0));
        Ok(true)
    }

    fn advance(&mut self, window: Window, property: Atom) -> XResult<()> {
        let Some((target, offset)) = self.pending.get_mut(&(window, property)) else {
            return Ok(());
        };
        let bytes = &self.payloads[target];
        let end = (*offset + self.chunk_size).min(bytes.len());
        let sent = checked(
            self.display
                .conn
                .change_property8(
                    PropMode::REPLACE,
                    window,
                    property,
                    *target,
                    &bytes[*offset..end],
                )?
                .check(),
        )?;
        if !sent || end == *offset {
            self.finish(window, property)?;
        } else {
            *offset = end;
        }
        Ok(())
    }

    fn finish(&mut self, window: Window, property: Atom) -> XResult<()> {
        self.pending.remove(&(window, property));
        if !self
            .pending
            .keys()
            .any(|(requestor, _)| *requestor == window)
        {
            checked(
                self.display
                    .conn
                    .change_window_attributes(
                        window,
                        &ChangeWindowAttributesAux::new().event_mask(EventMask::NO_EVENT),
                    )?
                    .check(),
            )?;
        }
        Ok(())
    }
}

fn checked(result: Result<(), ReplyError>) -> XResult<bool> {
    match result {
        Ok(()) => Ok(true),
        Err(ReplyError::X11Error(_)) => Ok(false),
        Err(error) => Err(error.into()),
    }
}
