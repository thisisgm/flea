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

// Number of lines in [Default Applications] defining `mime`.
pub fn mime_entry_count(text: &str, mime: &str) -> usize {
    let mut in_defaults = false;
    let mut count = 0;
    for line in text.lines() {
        let body = line.trim_end_matches('\r');
        if section_is_defaults(body, &mut in_defaults) {
            continue;
        }
        if in_defaults && mime_value(body, mime).is_some() {
            count += 1;
        }
    }
    count
}

// True when [Default Applications] has a `mime` entry not aligned at column 1 (`mime=...`).
pub fn has_indented_mime_entry(text: &str, mime: &str) -> bool {
    let mut in_defaults = false;
    for line in text.lines() {
        let body = line.trim_end_matches('\r');
        if section_is_defaults(body, &mut in_defaults) {
            continue;
        }
        if in_defaults && body.split_once('=').is_some_and(|(k, _)| k.trim() == mime && k != mime) {
            return true;
        }
    }
    false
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

// True when any line starts with whitespace before `[`, which xdg-mime does not treat as a header.
pub(super) fn has_indented_section_header(text: &str) -> bool {
    text.split('\n').any(|line| {
        let trimmed = line.trim_start();
        trimmed.starts_with('[') && trimmed.len() != line.len()
    })
}

// True when any section line starts with `[Default Applications]` beyond exact LF/CRLF forms.
pub(super) fn has_malformed_defaults_header(text: &str) -> bool {
    text.split('\n').any(|line| {
        line.trim().starts_with("[Default Applications]")
            && line != "[Default Applications]"
            && line != "[Default Applications]\r"
    })
}

// Every raw line in [Default Applications] whose trimmed key matches `mime`, preserving `\r`.
pub(super) fn raw_default_entries(text: &str, mime: &str) -> Vec<String> {
    let mut in_defaults = false;
    let mut entries = Vec::new();
    for line in text.split('\n') {
        if section_is_defaults(line, &mut in_defaults) {
            continue;
        }
        if in_defaults && line.split_once('=').is_some_and(|(key, _)| key.trim() == mime) {
            entries.push(line.to_string());
        }
    }
    entries
}

// True when any raw claimed-key line in [Default Applications] mentions `id`.
pub(super) fn raw_claims_flea(text: &str, mimes: &[&str], id: &str) -> bool {
    let mut in_defaults = false;
    text.split('\n').any(|line| {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            in_defaults = trimmed.starts_with("[Default Applications]")
                || (!line.starts_with('[') && in_defaults);
            false
        } else {
            in_defaults
                && !trimmed.starts_with('#')
                && line
                    .split_once('=')
                    .is_some_and(|(k, v)| mimes.contains(&k.trim()) && v.contains(id))
        }
    })
}

// Strict unmodified handler tokens for a single `mime` entry in [Default Applications].
// Rejects missing, duplicate, or padded keys, `\r`, `\`, empty tokens (`;;`), and token whitespace.
pub(super) fn strict_claimed_handlers(text: &str, mime: &str) -> Option<Vec<String>> {
    if has_indented_section_header(text) {
        return None;
    }
    let mut in_defaults = false;
    let mut found: Option<Vec<String>> = None;
    for line in text.split('\n') {
        let trimmed = line.trim();
        if trimmed.starts_with('[') {
            if trimmed.starts_with("[Default Applications]")
                && line != "[Default Applications]"
                && line != "[Default Applications]\r"
            {
                return None;
            }
            in_defaults = trimmed == "[Default Applications]";
            continue;
        }
        if in_defaults && let Some((key, raw_val)) = line.split_once('=') {
            if key.trim() != mime {
                continue;
            }
            if found.is_some() || key != mime || raw_val.contains('\r') || raw_val.contains('\\') {
                return None;
            }
            let body = raw_val.strip_suffix(';').unwrap_or(raw_val);
            if body.is_empty() {
                return None;
            }
            let mut tokens = Vec::new();
            for tok in body.split(';') {
                if tok.is_empty() || tok.chars().any(char::is_whitespace) {
                    return None;
                }
                tokens.push(tok.to_string());
            }
            found = Some(tokens);
        }
    }
    found
}

// True when the file holds any non-blank line beyond an empty [Default Applications] header.
pub fn has_meaningful_content(text: &str) -> bool {
    text.lines().any(|line| {
        let trimmed = line.trim();
        !trimmed.is_empty() && trimmed != "[Default Applications]"
    })
}

fn has_section(text: &str, header: &str) -> bool {
    text.lines().any(|line| line.trim() == header)
}

fn strip_claimed_in_sections(text: &str, claimed: &[&str]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_defaults = false;
    let mut in_added = false;
    for line in text.split_inclusive('\n') {
        let body = line.trim_end_matches(['\n', '\r']);
        let trimmed = body.trim();
        if trimmed.starts_with('[') {
            in_defaults = trimmed == "[Default Applications]";
            in_added = trimmed == "[Added Associations]";
            out.push_str(line);
            continue;
        }
        if (in_defaults || in_added) && claimed.iter().any(|mime| mime_value(body, mime).is_some()) {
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

fn without_trailing_empty_section(curr: &str, header: &str) -> Vec<String> {
    let lines: Vec<&str> = curr.split_inclusive('\n').collect();
    let Some(idx) = lines.iter().rposition(|line| line.trim() == header) else {
        return Vec::new();
    };
    if lines[idx + 1..].iter().any(|line| !line.trim().is_empty()) {
        return Vec::new();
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
    let mut out = vec![without(idx)];
    if idx > 0 && lines[idx - 1].trim().is_empty() {
        out.push(without(idx - 1));
    }
    out
}

// True only when every line outside `claimed` in [Default Applications] (and desktop-specific
// [Added Associations] entries for `claimed`) matches `prior`, allowing newly-appended empty
// [Default Applications] and [Added Associations] sections when `prior` had none.
pub fn outside_claimed_matches_prior(prior: &str, current: &str, claimed: &[&str]) -> bool {
    let prior_rest = strip_claimed_in_sections(prior, claimed);
    let curr_rest = strip_claimed_in_sections(current, claimed);
    let allow_defaults = !has_section(prior, "[Default Applications]");
    let allow_added = !has_section(prior, "[Added Associations]");
    let mut candidates = vec![curr_rest];
    let strip_if = |list: &mut Vec<String>, allow: bool, header: &str| {
        if !allow {
            return;
        }
        let mut next = Vec::new();
        for c in list.iter() {
            next.extend(without_trailing_empty_section(c, header));
        }
        list.extend(next);
    };
    strip_if(&mut candidates, allow_defaults, "[Default Applications]");
    strip_if(&mut candidates, allow_added, "[Added Associations]");
    strip_if(&mut candidates, allow_defaults, "[Default Applications]");
    candidates.iter().any(|c| text_matches_norm(&prior_rest, c))
}

// Rewrites `mime` in [Default Applications] to the exact ordered `handlers` list,
// or removes the key when `handlers` is empty.
pub fn rewrite_mime_handlers(text: &str, mime: &str, handlers: &[String]) -> String {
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
            if !emitted && !handlers.is_empty() {
                out.push_str(mime);
                out.push('=');
                out.push_str(&handlers.join(";"));
                out.push_str(newline);
                emitted = true;
            }
            continue;
        }
        out.push_str(line);
    }
    out
}

#[cfg(test)]
#[path = "drop_tests.rs"]
mod tests;
