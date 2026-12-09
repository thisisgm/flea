use std::net::IpAddr;

pub(super) const APP_OPEN_REASON: &str = "LocalSend is already running. Close it, then try again.";

pub(super) fn ip(address: &str) -> Option<IpAddr> {
    let bare = address.split_once('%').map_or(address, |(bare, _)| bare);
    bare.parse::<IpAddr>().ok().map(|ip| ip.to_canonical())
}

pub(super) fn peer(line: &str) -> Option<(&str, IpAddr)> {
    let (name, address) = line
        .strip_prefix("D ")?
        .strip_suffix(')')?
        .rsplit_once(" (")?;
    let name = name.trim();
    if name.contains("): Announced itself, but could not be reached") {
        return None;
    }
    Some((name, ip(address)?)).filter(|(name, _)| !name.is_empty())
}

pub(super) fn strip_ansi(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(c) = chars.next() {
        if c != '\x1b' {
            out.push(c);
        } else if chars.next() == Some('[') {
            for c in chars.by_ref() {
                if ('@'..='~').contains(&c) {
                    break;
                }
            }
        }
    }
    out
}

pub(super) fn error(line: &str) -> Option<&str> {
    let line = line.trim();
    line.strip_prefix("Error:")
        .or_else(|| line.strip_prefix("error:"))
        .map(str::trim)
}

pub(super) fn port_held(error: &str) -> bool {
    error.starts_with("Address already in use") || error.starts_with("Address in use")
}

pub(super) fn not_discovered(error: &str) -> bool {
    error.starts_with("Destination ") && error.ends_with(" was not discovered")
}

pub(super) fn could_not_start(error: &str) -> String {
    format!("LocalSend could not start: {}.", without_url(error))
}

pub(super) fn send_error(name: &str, error: Option<&str>, event: Option<&str>) -> String {
    match (error, event) {
        (_, Some(event)) if event == "Declined" || event == "all files were declined" => {
            format!("{name} declined the transfer.")
        }
        (_, Some("Blocked by another session")) => {
            format!("{name} is busy with another transfer. Try again when it ends.")
        }
        (_, Some(event)) if event.starts_with("PIN required") => {
            format!("{name} requires a PIN, which LocalSend CLI does not support.")
        }
        (_, Some("Too many requests")) => {
            format!("{name} rejected the transfer: too many requests.")
        }
        (_, Some(event)) if !event.starts_with("Sent ") => {
            format!(
                "LocalSend could not send to {name}: {}.",
                without_url(event)
            )
        }
        (Some(error), _) if port_held(error) => APP_OPEN_REASON.into(),
        (Some(error), _) if not_discovered(error) => {
            format!("{name} is not answering on this network any more.")
        }
        (Some(error), _)
            if error.starts_with("Destination ") && error.contains(" is ambiguous") =>
        {
            format!("More than one device is named {name}.")
        }
        (Some(error), _) => could_not_start(error),
        (None, _) => format!("LocalSend stopped before sending to {name}."),
    }
}

fn without_url(text: &str) -> &str {
    text.split(" for url (")
        .next()
        .unwrap_or(text)
        .split(" (http")
        .next()
        .unwrap_or(text)
        .trim_end_matches('.')
}

// A headless send has one target, whose CLI alias may differ from the cached display name.
pub(super) fn transfer(line: &str) -> Option<(&str, bool)> {
    let line = line.strip_prefix("S ")?;
    if let Some((_, moved)) = line
        .split(" [")
        .find_map(|bar| {
            bar.split_once("] ")
                .filter(|(bar, _)| bar.starts_with('#') || bar.starts_with('-'))
        })
        .filter(|(_, moved)| moved.contains(" / "))
    {
        return Some((moved.split(" [").next().unwrap_or(moved), true));
    }
    // The terminal event follows the alias, and a failure can contain colons of its own.
    Some((line.split_once(": ")?.1.trim(), false))
}
