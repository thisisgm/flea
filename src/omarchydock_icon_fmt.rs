use super::super::record::MARK;

pub const ICON_MARK: &str = "# Icon set by `flea --default`; `flea --default off` restores it.";
pub const DEFAULT_ICON: &str = "com.thisisgm.flea";
const ICON_NAME_MAX: usize = 256;

pub fn is_valid_icon(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= ICON_NAME_MAX
        && !value
            .chars()
            .any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}'))
}

fn split_line(line: &str) -> (&str, &str) {
    if let Some(body) = line.strip_suffix("\r\n") {
        (body, "\r\n")
    } else if let Some(body) = line.strip_suffix('\n') {
        (body, "\n")
    } else {
        (line, "")
    }
}

fn section_header(raw: &str) -> Option<&str> {
    let trimmed = raw.trim_matches([' ', '\t']);
    trimmed
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
}

pub fn has_leading_mark(text: &str) -> bool {
    text.split_terminator('\n').next() == Some(MARK)
}

pub fn desktop_entry_icon(text: &str) -> Option<&str> {
    let mut section = "";
    for line in text.lines() {
        let trimmed = line.trim_matches([' ', '\t']);
        if let Some(name) = section_header(trimmed) {
            section = name;
            continue;
        }
        if section != "Desktop Entry" || trimmed.starts_with('#') {
            continue;
        }
        if let Some((key, val)) = trimmed.split_once('=')
            && key.trim_matches([' ', '\t']) == "Icon"
        {
            let icon = val.trim_matches([' ', '\t']);
            return is_valid_icon(icon).then_some(icon);
        }
    }
    None
}

fn replace_default_icon(
    text: &str,
    icon: &str,
    leading_mark: Option<&str>,
    inline_mark: bool,
) -> Option<String> {
    if !is_valid_icon(icon) {
        return None;
    }
    let extra = leading_mark.map_or(0, |mark| mark.len() + 1)
        + if inline_mark { ICON_MARK.len() + 2 } else { 0 }
        + icon.len();
    let mut out = String::with_capacity(text.len() + extra);
    if let Some(mark) = leading_mark {
        out.push_str(mark);
        out.push('\n');
    }
    let mut section = "";
    let mut replaced = false;
    for line in text.split_inclusive('\n') {
        let (raw, end) = split_line(line);
        if let Some(name) = section_header(raw) {
            section = name;
        }
        if !replaced
            && section == "Desktop Entry"
            && raw.strip_prefix("Icon=") == Some(DEFAULT_ICON)
        {
            if inline_mark {
                out.push_str(ICON_MARK);
                out.push_str(if end.is_empty() { "\n" } else { end });
            }
            out.push_str("Icon=");
            out.push_str(icon);
            out.push_str(end);
            replaced = true;
        } else {
            out.push_str(line);
        }
    }
    replaced.then_some(out)
}

pub fn apply_route_a(packaged: &str, icon: &str) -> Option<String> {
    replace_default_icon(packaged, icon, Some(MARK), false)
}

pub fn apply_route_b(base: &str, icon: &str) -> Option<String> {
    replace_default_icon(base, icon, None, true)
}

pub fn strip_route_b(text: &str) -> Option<(String, String)> {
    let mut lines = text.split_inclusive('\n');
    let mut out = String::with_capacity(text.len());
    let mut section = "";
    let mut found: Option<String> = None;
    while let Some(line) = lines.next() {
        let (raw, _) = split_line(line);
        if let Some(name) = section_header(raw) {
            section = name;
        }
        if raw == ICON_MARK {
            if section != "Desktop Entry" || found.is_some() {
                return None;
            }
            let next_line = lines.next()?;
            let (next_raw, next_end) = split_line(next_line);
            let icon = next_raw.strip_prefix("Icon=")?;
            if !is_valid_icon(icon) {
                return None;
            }
            out.push_str("Icon=");
            out.push_str(DEFAULT_ICON);
            out.push_str(next_end);
            found = Some(icon.to_string());
        } else {
            out.push_str(line);
        }
    }
    found.map(|icon| (out, icon))
}
