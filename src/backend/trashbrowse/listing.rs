// List the Trash through GIO and decode the exact original names.
use super::{topdir, unreadable, Item, Outcome, Refusal};
use std::collections::{HashMap, HashSet};

pub(super) fn gio(args: &[&str]) -> Result<String, Refusal> {
    let prefix = crate::backend::trash::gio_prefix();
    answer(crate::backend::locale::command(&prefix[0])
        .args(&prefix[1..])
        .args(flea::bytename::args(args))
        .output())
}
pub(super) fn answer(output: std::io::Result<std::process::Output>) -> Result<String, Refusal> {
    let output = output.map_err(|e| unreadable(format!("Could not start the Trash helper: {}", e)))?;
    if !output.status.success() {
        if matches!(output.status.code(), Some(124 | 137)) {
            return Err(Refusal::new(Outcome::TookTooLong, "The Trash helper exceeded its deadline.").logged());
        }
        return Err(unreadable(String::from_utf8_lossy(&output.stderr).lines().last().unwrap_or("The gio Trash helper failed.")));
    }
    String::from_utf8(output.stdout).map_err(|_| unreadable("The Trash helper returned invalid text."))
}

// Sample input, gio list -u -h -a trash::orig-path trash:///: "trash:///a%0Ab.txt\t4\t(regular)\ttrash::orig-path=/tmp/a\\x0ab.txt\n".
// gio escapes every control, non-ASCII and backslash byte, so one line is one item, and an item it cannot describe is left out, never the rest.
pub(super) fn parse_list(text: &str) -> Vec<Item> {
    let mut items = Vec::new();
    let mut left_out = Vec::new();
    let mut uris = Vec::new();
    for line in text.lines() {
        let mut fields = line.split('\t');
        let uri = fields.next().unwrap_or_default();
        uris.push(uri);
        let original = fields
            .find_map(|field| field.strip_prefix("trash::orig-path="))
            .and_then(unescape);
        match original {
            Some(original)
                if uri.starts_with("trash:///")
                    && uri.len() > "trash:///".len()
                    && original.starts_with('/') =>
            {
                items.push(Item {
                    uri: uri.into(),
                    original,
                })
            }
            _ => left_out.push(uri.to_string()),
        }
    }
    items.sort_by(|a, b| a.uri.cmp(&b.uri));
    uris.sort_unstable();
    // Two lines under one uri, either one left out or not, leave no way to tell which entry an action would reach, so neither is offered.
    let doubled: HashSet<String> = uris
        .windows(2)
        .filter(|pair| pair[0] == pair[1])
        .map(|pair| pair[0].to_string())
        .collect();
    items.retain(|item| !doubled.contains(&item.uri));
    left_out.retain(|uri| !doubled.contains(uri));
    left_out.extend(doubled);
    if !left_out.is_empty() {
        crate::backend::trashmanifest::log(&format!(
            "Trash left out what gio could not describe: {}",
            left_out.join(", ")
        ));
    }
    items
}
// Sample input: "/tmp/a\\x0ab.txt" is the original "/tmp/a\nb.txt"; "/tmp/caf\\xe9" is its exact text (docs/architecture/exact-names.md); None for a broken escape.
pub(super) fn unescape(value: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(value.len());
    let mut rest = value.as_bytes();
    while let Some((&byte, tail)) = rest.split_first() {
        rest = tail;
        if byte == b'\\' {
            let hex = rest.strip_prefix(b"x").and_then(|after| after.get(..2))?;
            if !hex.iter().all(u8::is_ascii_hexdigit) {
                return None;
            }
            bytes.push(u8::from_str_radix(std::str::from_utf8(hex).ok()?, 16).ok()?);
            rest = &rest[3..];
        } else {
            bytes.push(byte);
        }
    }
    // No path holds a NUL, and a decoded one could spell another name's exact tail.
    if bytes.contains(&0) { return None; }
    Some(flea::bytename::path_text(std::path::Path::new(<std::ffi::OsStr as std::os::unix::ffi::OsStrExt>::from_bytes(&bytes))).into_owned())
}
// The gio list line for each "uri<TAB>original" pair, so a test names its items the way they read.
#[cfg(test)]
pub(super) fn listed(pairs: &str) -> Vec<Item> {
    parse_list(
        &pairs
            .lines()
            .map(|line| line.replacen('\t', "\t1\t(regular)\ttrash::orig-path=", 1) + "\n")
            .collect::<String>(),
    )
}
pub(super) fn list() -> Result<Vec<Item>, Refusal> {
    list_with(gio)
}

// The listing over any reader of gio's text, so a test can feed the two outputs through the real join.
pub(super) fn list_with(read: impl Fn(&[&str]) -> Result<String, Refusal>) -> Result<Vec<Item>, Refusal> {
    let text = read(&["list", "-u", "-h", "-a", "trash::orig-path", "trash:///"])?;
    let mut items = parse_list(&text);
    // Dates and encoded target URIs can share GIO's space-joined column; original paths cannot.
    let metadata = topdir::metadata(&read)?;
    let mut dates = parse_dates(&metadata);
    topdir::merge(&mut items, &mut dates, &metadata);
    newest_first(&mut items, |item| {
        dates.get(&item.uri).cloned().unwrap_or_default()
    });
    Ok(items)
}
// Two reads of one Trash hold the same items whatever order each came in: a dates call that failed in one read orders it by uri.
pub(super) fn same_items(a: &[Item], b: &[Item]) -> bool {
    let mut a = a.to_vec();
    let mut b = b.to_vec();
    a.sort_by(|x, y| x.uri.cmp(&y.uri));
    b.sort_by(|x, y| x.uri.cmp(&y.uri));
    a == b
}
// Membership by uri, not by position: the listing is in date order, so a uri search over it would miss items.
pub(super) fn listed_uris(items: &[Item]) -> HashSet<&str> {
    items.iter().map(|item| item.uri.as_str()).collect()
}

// Sample input, gio list -u -h -a standard::target-uri,trash::deletion-date trash:///: "trash:///a.txt\t0\t(regular)\tstandard::target-uri=file:///home/u/.local/share/Trash/files/a.txt trash::deletion-date=2026-09-08T10:00:00\n"; local clock time with no offset, so the repeated fall-back hour can order two items wrongly, accepted because gio gives no offset.
pub(super) fn parse_dates(text: &str) -> HashMap<String, String> {
    text.lines()
        .filter_map(|line| {
            let mut fields = line.split_ascii_whitespace();
            let uri = fields.next()?;
            let date = fields.find_map(|field| field.strip_prefix("trash::deletion-date="))?;
            Some((uri.to_string(), date.to_string()))
        })
        .collect()
}
// Newest deletion first, ties by uri, so the order is total and two listings of one Trash agree.
pub(super) fn newest_first(items: &mut Vec<Item>, date_of: impl Fn(&Item) -> String) {
    let mut dated: Vec<(String, Item)> = items.drain(..).map(|item| (date_of(&item), item)).collect();
    dated.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.uri.cmp(&b.1.uri)));
    items.extend(dated.into_iter().map(|(_, item)| item));
}

// Sample input, gio info: "  standard::size: 123\n  trash::deletion-date: 2026-09-08T10:00:00".
pub(super) fn attribute<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    text.lines().find_map(|line| {
        line.trim_start()
            .strip_prefix(name)
            .and_then(|rest| rest.strip_prefix(": "))
    })
}

#[cfg(kani)]
mod proofs;
