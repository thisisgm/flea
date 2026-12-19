//! Read a cached Apple identity from the desktop user's kernel keyring.

use std::io;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Deserialize;
use zeroize::Zeroizing;

const USER_KEYRING: libc::c_long = -4;
const KEYCTL_SEARCH: libc::c_long = 10;
const KEYCTL_READ: libc::c_long = 11;
const LIMIT: usize = 32767;

pub struct Parts {
    pub cert: Vec<u8>,
    pub key: Zeroizing<Vec<u8>>,
    pub record: Vec<u8>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Header {
    certificate: usize,
    key: usize,
    record: usize,
    fetched_at: u64,
    hard_expiry: u64,
    period_ends: u64,
    fetch_id: String,
}

pub fn read() -> io::Result<Option<Parts>> {
    let key = [c"flea:airdrop:identity", c"omdrop:identity"]
        .into_iter()
        .find_map(|name| {
            // SAFETY: the key type and name are NUL terminated and remain live.
            let result = unsafe {
                libc::syscall(
                    libc::SYS_keyctl,
                    KEYCTL_SEARCH,
                    USER_KEYRING,
                    c"user".as_ptr(),
                    name.as_ptr(),
                    0,
                )
            };
            (result >= 0).then_some(result)
        });
    let Some(key) = key else {
        return Ok(None);
    };
    let mut bytes = Zeroizing::new(vec![0; LIMIT]);
    // SAFETY: the destination buffer is writable for its supplied length.
    let size = unsafe {
        libc::syscall(
            libc::SYS_keyctl,
            KEYCTL_READ,
            key,
            bytes.as_mut_ptr(),
            bytes.len(),
        )
    };
    if size < 0 {
        return Ok(None);
    }
    let size = usize::try_from(size).map_err(io::Error::other)?;
    if size > LIMIT {
        return Err(io::Error::other(
            "Cached AirDrop identity exceeds size limit.",
        ));
    }
    bytes.truncate(size);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_secs();
    Ok(parse(&bytes, now))
}

fn parse(bytes: &[u8], now: u64) -> Option<Parts> {
    let mut fields = bytes.splitn(3, |byte| *byte == b'\n');
    if fields.next()? != b"OMDROP-IDENTITY 1" {
        return None;
    }
    let header: Header = serde_json::from_slice(fields.next()?).ok()?;
    let body = fields.next()?;
    if !(header.fetched_at <= now && now < header.period_ends && now < header.hard_expiry)
        || header.hard_expiry.saturating_sub(header.fetched_at) > 86400
        || header.fetch_id.len() != 32
        || !header.fetch_id.bytes().all(|byte| byte.is_ascii_hexdigit())
        || ![header.certificate, header.key, header.record]
            .into_iter()
            .all(|size| (1..=16384).contains(&size))
    {
        return None;
    }
    let split = header.certificate + header.key;
    if split + header.record != body.len() {
        return None;
    }
    Some(Parts {
        cert: body[..header.certificate].to_vec(),
        key: Zeroizing::new(body[header.certificate..split].to_vec()),
        record: body[split..].to_vec(),
    })
}
