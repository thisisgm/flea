use super::{format, own, Display, XResult, KIB};
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};
use x11rb::connection::{Connection, RequestConnection};
use x11rb::errors::ReplyError;
use x11rb::protocol::xproto::{
    Atom, AtomEnum, ChangeWindowAttributesAux, ConnectionExt as _, EventMask, PropMode, Property,
    SelectionNotifyEvent, SelectionRequestEvent, Window, SELECTION_NOTIFY_EVENT,
};
use x11rb::protocol::Event;
use x11rb::wrapper::ConnectionExt as _;
use x11rb::{CURRENT_TIME, NONE};

const CHANGE_PROPERTY_REQUEST_SLACK: usize = 32;
const INCR_CHUNK_CAP: usize = 256 * KIB;
const INCR_TRANSFER_CAP: usize = 32;
const INCR_IDLE_TIMEOUT: Duration = Duration::from_secs(10);
const SEND_EVENT_BIT: u8 = 0x80;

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
            .saturating_sub(CHANGE_PROPERTY_REQUEST_SLACK)
            .min(INCR_CHUNK_CAP),
    };
    let mut owns_selection = true;
    loop {
        transfers.expire(Instant::now())?;
        let event = if let Some(oldest) = transfers.pending.values().map(|t| t.last_activity).min()
        {
            let Some(event) = conn.poll_for_event()? else {
                let remaining = INCR_IDLE_TIMEOUT.saturating_sub(oldest.elapsed());
                display.poll_socket(remaining)?;
                continue;
            };
            event
        } else if owns_selection {
            conn.wait_for_event()?
        } else {
            return Ok(());
        };
        match event {
            // Only a server-generated clear ends ownership.
            Event::SelectionClear(event)
                if event.owner == window
                    && event.selection == atoms.CLIPBOARD
                    && event.response_type & SEND_EVENT_BIT == 0 =>
            {
                owns_selection = false;
            }
            Event::SelectionRequest(event)
                if owns_selection
                    && event.owner == window
                    && event.selection == atoms.CLIPBOARD =>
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

struct Transfer {
    target: Atom,
    offset: usize,
    last_activity: Instant,
}

type Pending = HashMap<(Window, Atom), Transfer>;

fn expire_pending(pending: &mut Pending, now: Instant) -> HashSet<Window> {
    let mut expired = HashSet::new();
    pending.retain(|&(window, _), transfer| {
        let active = now.duration_since(transfer.last_activity) < INCR_IDLE_TIMEOUT;
        if !active {
            expired.insert(window);
        }
        active
    });
    expired
}

struct Transfers<'a> {
    display: &'a Display,
    payloads: HashMap<Atom, Vec<u8>>,
    pending: Pending,
    chunk_size: usize,
}

impl Transfers<'_> {
    fn expire(&mut self, now: Instant) -> XResult<()> {
        for window in expire_pending(&mut self.pending, now) {
            self.unwatch_if_idle(window)?;
        }
        Ok(())
    }

    fn request(&mut self, request: SelectionRequestEvent, targets: &[Atom]) -> XResult<()> {
        let conn = &self.display.conn;
        let window = request.requestor;
        // Older requestors without a property use the target atom as the property.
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
        if self.pending.len() >= INCR_TRANSFER_CAP {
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
        self.pending.insert(
            (window, property),
            Transfer {
                target,
                offset: 0,
                last_activity: Instant::now(),
            },
        );
        Ok(true)
    }

    fn advance(&mut self, window: Window, property: Atom) -> XResult<()> {
        let Some(transfer) = self.pending.get_mut(&(window, property)) else {
            return Ok(());
        };
        let bytes = &self.payloads[&transfer.target];
        let end = (transfer.offset + self.chunk_size).min(bytes.len());
        let sent = checked(
            self.display
                .conn
                .change_property8(
                    PropMode::REPLACE,
                    window,
                    property,
                    transfer.target,
                    &bytes[transfer.offset..end],
                )?
                .check(),
        )?;
        if !sent || end == transfer.offset {
            self.finish(window, property)?;
        } else {
            transfer.offset = end;
            transfer.last_activity = Instant::now();
        }
        Ok(())
    }

    fn finish(&mut self, window: Window, property: Atom) -> XResult<()> {
        self.pending.remove(&(window, property));
        self.unwatch_if_idle(window)
    }

    fn unwatch_if_idle(&self, window: Window) -> XResult<()> {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn abandoned_transfer_releases_its_key_and_capacity() {
        let start = Instant::now();
        let deadline = start + INCR_IDLE_TIMEOUT;
        let window = 1;
        let abandoned = (window, 1);
        let before_deadline = deadline - Duration::from_millis(1);
        let mut pending: Pending = (1..=INCR_TRANSFER_CAP as Atom)
            .map(|property| {
                let key = (window, property);
                let last_activity = if key == abandoned {
                    start
                } else {
                    before_deadline
                };
                (
                    key,
                    Transfer {
                        target: property,
                        offset: 0,
                        last_activity,
                    },
                )
            })
            .collect();

        assert!(expire_pending(&mut pending, before_deadline).is_empty());
        assert_eq!(pending.len(), INCR_TRANSFER_CAP);
        assert_eq!(
            expire_pending(&mut pending, deadline),
            HashSet::from([window])
        );
        assert!(!pending.contains_key(&abandoned));
        assert_eq!(pending.len(), INCR_TRANSFER_CAP - 1);
    }
}
