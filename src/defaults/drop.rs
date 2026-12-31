// The per-user file xdg-mime writes, of which only the [Default Applications] section is ours to touch:
//   [Default Applications]
//   inode/directory=com.thisisgm.flea.desktop
//   image/png=imv.desktop

fn section_is_defaults(body: &str, in_defaults: &mut bool) -> bool {
    let trimmed = body.trim();
    if trimmed.starts_with('[') {
        *in_defaults = trimmed == "[Default Applications]";
        true
    } else {
        false
    }
}

fn mime_value<'a>(body: &'a str, mime: &str) -> Option<&'a str> {
    body.trim()
        .strip_prefix(mime)
        .and_then(|rest| rest.strip_prefix('='))
}

// Explicit non-Flea handler ids in [Default Applications] for `mime`, in order and deduplicated.
pub fn user_handlers(text: &str, mime: &str, exclude: &str) -> Vec<String> {
    let mut in_defaults = false;
    let mut seen = std::collections::HashSet::new();
    let mut kept = Vec::new();
    for line in text.lines() {
        let body = line.trim_end_matches('\r');
        if section_is_defaults(body, &mut in_defaults) {
            continue;
        }
        if in_defaults && let Some(value) = mime_value(body, mime) {
            for item in value.split(';').map(str::trim).filter(|v| !v.is_empty()) {
                if item != exclude && seen.insert(item) {
                    kept.push(item.to_string());
                }
            }
        }
    }
    kept
}

// Rewrites `mime` in [Default Applications] to lead with `id` followed by preserved user handlers.
pub fn prepend_default(text: &str, mime: &str, id: &str, tail: &[String]) -> String {
    let mut entry = format!("{mime}={id}");
    if !tail.is_empty() {
        entry.push(';');
        entry.push_str(&tail.join(";"));
        entry.push(';');
    }
    let mut out = String::with_capacity(text.len() + entry.len() + 2);
    let mut in_defaults = false;
    let mut saw_defaults = false;
    let mut written = false;
    for line in text.split_inclusive('\n') {
        let body = line.trim_end_matches(['\n', '\r']);
        let newline = &line[body.len()..];
        let trimmed = body.trim();
        if trimmed.starts_with('[') {
            if in_defaults && !written {
                out.push_str(&entry);
                out.push('\n');
                written = true;
            }
            in_defaults = trimmed == "[Default Applications]";
            saw_defaults |= in_defaults;
            out.push_str(line);
            continue;
        }
        if in_defaults && mime_value(body, mime).is_some() {
            if !written {
                out.push_str(&entry);
                out.push_str(if newline.is_empty() { "\n" } else { newline });
                written = true;
            }
            continue;
        }
        out.push_str(line);
    }
    if !written {
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        if !saw_defaults {
            out.push_str("[Default Applications]\n");
        }
        out.push_str(&entry);
        out.push('\n');
    }
    out
}

// Returns the file without Flea's claim on `mime`, or None when the file makes no such claim.
pub fn drop_default(text: &str, mime: &str, id: &str) -> Option<String> {
    let mut out = String::with_capacity(text.len());
    let mut in_defaults = false;
    let mut changed = false;
    for line in text.split_inclusive('\n') {
        let body = line.trim_end_matches(['\n', '\r']);
        let newline = &line[body.len()..];
        if section_is_defaults(body, &mut in_defaults) {
            out.push_str(line);
            continue;
        }
        if in_defaults && let Some(value) = mime_value(body, mime) {
            // A value is a semicolon list: gio writes a trailing semicolon and xdg-mime writes none.
            let all: Vec<&str> = value
                .split(';')
                .map(str::trim)
                .filter(|v| !v.is_empty())
                .collect();
            let kept: Vec<&str> = all.iter().copied().filter(|v| *v != id).collect();
            if kept.len() != all.len() {
                changed = true;
                if !kept.is_empty() {
                    out.push_str(mime);
                    out.push('=');
                    out.push_str(&kept.join(";"));
                    out.push_str(newline);
                }
                continue;
            }
        }
        out.push_str(line);
    }
    if changed {
        Some(out)
    } else {
        None
    }
}
