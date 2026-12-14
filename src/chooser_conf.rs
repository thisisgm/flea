pub(super) const GROUP: &str = "[preferred]";
// Saved route example: # flea replaced: org.freedesktop.impl.portal.FileChooser=folio;gtk
pub(super) const REPLACED: &str = "# flea replaced: ";

// portals.conf(5) is a key file, of which only one key in one group is Flea's:
//   [preferred]
//   default=hyprland;gtk
//   # flea replaced: org.freedesktop.impl.portal.FileChooser=folio;gtk
//   org.freedesktop.impl.portal.FileChooser=flea;gtk
// Returns the file with `key=value` in [preferred], or None when it already says exactly that. A
// default= line is never touched: it is what every other interface still resolves through.
pub(super) fn set_preferred(text: &str, key: &str, value: &str) -> Option<String> {
    let line = format!("{}={}\n", key, value);
    if !text.lines().any(|line| line.trim() == GROUP) {
        let mut out = text.to_string();
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        out.push_str(GROUP);
        out.push('\n');
        out.push_str(&line);
        return Some(out);
    }
    // A backend that is not Flea's earns a note; an older note survives only over a Flea-spelled line it still explains.
    let had = preferred_value(text, key);
    let note = had
        .clone()
        .filter(|had| had.as_str() != value && !is_fleas(had));
    let keep_old_note = had.as_deref().is_some_and(is_fleas);
    let mut out = String::with_capacity(text.len() + line.len() * 2);
    let mut in_group = false;
    let mut written = false;
    for raw in text.split_inclusive('\n') {
        let body = raw.trim_end_matches(['\n', '\r']);
        if body.trim_start().starts_with('[') {
            // Leaving the group without having found the key: it goes in at the end of the group.
            if in_group && !written {
                out.push_str(&line);
                written = true;
            }
            in_group = body.trim() == GROUP;
        } else if in_group && !keep_old_note && is_marker(body, key) {
            continue;
        } else if in_group && !written {
            if let Some(had) = key_value(body, key) {
                if had == value {
                    return None;
                }
                if let Some(had) = &note {
                    out.push_str(&format!("{}{}={}\n", REPLACED, key, had));
                }
                out.push_str(&line);
                written = true;
                continue;
            }
        }
        out.push_str(raw);
    }
    if !written {
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        out.push_str(&line);
    }
    Some(out)
}

// Flea's `key` line in [preferred] goes, or becomes the backend a REPLACED note names; None when no line is Flea's.
pub(super) fn drop_preferred(text: &str, key: &str) -> Option<String> {
    let replaced = group_lines(text).find_map(|body| {
        body.strip_prefix(REPLACED)
            .and_then(|l| key_value(l, key))
            .map(str::to_string)
    });
    let mut out = String::with_capacity(text.len());
    let mut in_group = false;
    let mut changed = false;
    for raw in text.split_inclusive('\n') {
        let body = raw.trim_end_matches(['\n', '\r']);
        if body.trim_start().starts_with('[') {
            in_group = body.trim() == GROUP;
        } else if in_group && is_marker(body, key) {
            continue;
        } else if in_group && key_value(body, key).is_some_and(is_fleas) {
            changed = true;
            if let Some(had) = &replaced {
                out.push_str(&format!("{}={}\n", key, had));
            }
            continue;
        }
        out.push_str(raw);
    }
    changed.then_some(out)
}

// Sample input: "[preferred]\ndefault=gtk\n<key>=gnome;gtk\n" gives Some("gnome;gtk").
pub(super) fn preferred_value(text: &str, key: &str) -> Option<String> {
    group_lines(text)
        .find_map(|body| key_value(body, key))
        .map(str::to_string)
}

// Sample input: "[other]\na=b\n[preferred]\nc=d\n" gives only "c=d".
fn group_lines(text: &str) -> impl Iterator<Item = &str> {
    let mut in_group = false;
    text.lines().filter(move |body| {
        if body.trim_start().starts_with('[') {
            in_group = body.trim() == GROUP;
            return false;
        }
        in_group
    })
}

// Sample input: org.freedesktop.impl.portal.FileChooser=gnome;gtk gives Some("gnome;gtk").
pub(super) fn key_value<'a>(body: &'a str, key: &str) -> Option<&'a str> {
    let (name, value) = body.split_once('=')?;
    (name.trim() == key).then(|| value.trim())
}

// Sample input: "# flea replaced: <key>=gnome;gtk" is a marker for <key>.
fn is_marker(body: &str, key: &str) -> bool {
    body.strip_prefix(REPLACED)
        .is_some_and(|rest| key_value(rest, key).is_some())
}

// Flea's own value, and the bare "flea" an earlier hand edit may have used.
pub(super) fn is_fleas(value: &str) -> bool {
    value.split(';').next() == Some("flea")
}
