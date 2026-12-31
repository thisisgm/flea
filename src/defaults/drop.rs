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

// All non-empty handler ids listed for `mime` in [Default Applications], in order.
pub fn all_handlers(text: &str, mime: &str) -> Vec<String> {
    let mut in_defaults = false;
    let mut items = Vec::new();
    for line in text.lines() {
        let body = line.trim_end_matches('\r');
        if section_is_defaults(body, &mut in_defaults) {
            continue;
        }
        if in_defaults && let Some(value) = mime_value(body, mime) {
            for item in value.split(';').map(str::trim).filter(|v| !v.is_empty()) {
                items.push(item.to_string());
            }
        }
    }
    items
}

// True when the file holds any non-blank line beyond an empty [Default Applications] header.
pub fn has_meaningful_content(text: &str) -> bool {
    text.lines().any(|line| {
        let trimmed = line.trim();
        !trimmed.is_empty() && trimmed != "[Default Applications]"
    })
}

fn has_defaults_section(text: &str) -> bool {
    text.lines().any(|line| line.trim() == "[Default Applications]")
}

fn strip_claimed(text: &str, claimed: &[&str]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_defaults = false;
    for line in text.split_inclusive('\n') {
        let body = line.trim_end_matches(['\n', '\r']);
        if section_is_defaults(body, &mut in_defaults) {
            out.push_str(line);
            continue;
        }
        if in_defaults && claimed.iter().any(|mime| mime_value(body, mime).is_some()) {
            continue;
        }
        out.push_str(line);
    }
    out
}

fn text_matches_norm(prior: &str, candidate: &str) -> bool {
    candidate == prior
        || (!prior.is_empty()
            && !prior.ends_with('\n')
            && candidate.len() == prior.len() + 1
            && candidate.starts_with(prior)
            && candidate.ends_with('\n'))
}

fn matches_without_appended_defaults(prior: &str, curr: &str) -> bool {
    let lines: Vec<&str> = curr.split_inclusive('\n').collect();
    let Some(idx) = lines
        .iter()
        .position(|line| line.trim() == "[Default Applications]")
    else {
        return false;
    };
    if lines[idx + 1..].iter().any(|line| !line.trim().is_empty()) {
        return false;
    }
    let without = |skip_from: usize| -> String {
        let mut out = String::with_capacity(curr.len());
        for (i, line) in lines.iter().enumerate() {
            if i < skip_from || i > idx {
                out.push_str(line);
            }
        }
        out
    };
    if idx > 0
        && lines[idx - 1].trim().is_empty()
        && text_matches_norm(prior, &without(idx - 1))
    {
        return true;
    }
    text_matches_norm(prior, &without(idx))
}

// True only when everything outside `claimed` is unchanged (allowing an empty [Default Applications]
// section appended by xdg-mime) and every key in `claimed` still holds either its prior list or this
// attempt's `id` ahead of prior handlers.
pub fn matches_prior_outside_claimed(
    prior: &str,
    current: &str,
    claimed: &[&str],
    id: &str,
) -> bool {
    let prior_rest = strip_claimed(prior, claimed);
    let curr_rest = strip_claimed(current, claimed);
    let outside_ok = if has_defaults_section(prior) {
        text_matches_norm(&prior_rest, &curr_rest)
    } else {
        text_matches_norm(&prior_rest, &curr_rest)
            || matches_without_appended_defaults(&prior_rest, &curr_rest)
    };
    if !outside_ok {
        return false;
    }
    claimed.iter().all(|mime| {
        let curr_ids = all_handlers(current, mime);
        let prior_ids = all_handlers(prior, mime);
        if curr_ids == prior_ids {
            return true;
        }
        if curr_ids.first().map(String::as_str) != Some(id) {
            return false;
        }
        let prior_user = user_handlers(prior, mime, id);
        let allowed: std::collections::HashSet<&str> =
            prior_user.iter().map(String::as_str).collect();
        curr_ids[1..].iter().all(|item| allowed.contains(item.as_str()))
    })
}

// Surgically removes `id` from `mime` in [Default Applications] and restores `prior_handlers`.
// Returns None when `mime` in [Default Applications] does not name `id`, leaving concurrent edits intact.
pub fn undo_claimed_key(
    text: &str,
    mime: &str,
    id: &str,
    prior_handlers: &[String],
) -> Option<String> {
    let curr = all_handlers(text, mime);
    if !curr.iter().any(|item| item == id) {
        return None;
    }
    let mut seen = std::collections::HashSet::new();
    let mut merged = Vec::new();
    for item in curr.iter().map(String::as_str) {
        if item != id && seen.insert(item) {
            merged.push(item);
        }
    }
    for item in prior_handlers.iter().map(String::as_str) {
        if item != id && seen.insert(item) {
            merged.push(item);
        }
    }
    let mut out = String::with_capacity(text.len() + 64);
    let mut in_defaults = false;
    let mut emitted = false;
    for line in text.split_inclusive('\n') {
        let body = line.trim_end_matches(['\n', '\r']);
        let newline = &line[body.len()..];
        if section_is_defaults(body, &mut in_defaults) {
            out.push_str(line);
            continue;
        }
        if in_defaults && mime_value(body, mime).is_some() {
            if !emitted && !merged.is_empty() {
                out.push_str(mime);
                out.push('=');
                out.push_str(&merged.join(";"));
                out.push_str(newline);
                emitted = true;
            }
            continue;
        }
        out.push_str(line);
    }
    Some(out)
}
