// Read a workbook's sheet order from its own XML (OOXML xl/workbook.xml or ODF content.xml)
// under strict ZIP and XML bounds; any mismatch falls back to LibreOffice's per-sheet runs.
use super::Sheets;
use crate::backend::imgthumb::container::Input;
use crate::backend::imgthumb::zip_directory::Directory;
use crate::backend::{iomount, regfile};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

const MAX_ZIP_ENTRIES: usize = 8_192;
const MAX_XLSX_XML: usize = 2 * 1024 * 1024;
const MAX_ODS_XML: usize = 8 * 1024 * 1024;
const MAX_XML_DEPTH: usize = 128;
const MAX_XML_SHEETS: usize = 4_096;
const MAX_ENTITY_LEN: usize = 16;

const XLSX_WORKBOOK: &[u8] = b"xl/workbook.xml";
const ODS_CONTENT: &[u8] = b"content.xml";
const ENCRYPTED_ODF: &[u8] = b"encrypted-package";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Format {
    Xlsx,
    Ods,
}

// Order produced CSVs from the workbook's XML when every sheet name matches one to one.
pub(super) fn from_workbook(input: &Path, left: &mut Sheets, max: usize) -> Option<Sheets> {
    let names = read_sheet_names(input)?;
    let indices = match_order(&names, left, max)?;
    let mut slots: Vec<Option<(String, PathBuf)>> = left.drain(..).map(Some).collect();
    Some(
        indices
            .into_iter()
            .filter_map(|i| slots[i].take())
            .collect(),
    )
}

// Bound remote reads by the mount worker deadline; local reads run inline.
fn read_sheet_names(input: &Path) -> Option<Vec<String>> {
    let path = input.to_path_buf();
    iomount::call(input, &iomount::mount_body(), "office", move || {
        read_sheet_names_local(&path)
    })
    .ok()?
}

pub(in crate::backend::officepdf) fn read_sheet_names_local(input: &Path) -> Option<Vec<String>> {
    let file = regfile::open_regular(input)?;
    let mut stream = Input::new(file.as_file()).ok()?;
    let dir = Directory::read(&mut stream)?;
    if dir.entries.len() > MAX_ZIP_ENTRIES || dir.get(ENCRYPTED_ODF).is_some() {
        return None;
    }
    let xlsx = dir
        .entries
        .iter()
        .filter(|e| e.name == XLSX_WORKBOOK)
        .count();
    let ods = dir.entries.iter().filter(|e| e.name == ODS_CONTENT).count();
    let (format, entry, cap) = match (xlsx, ods) {
        (1, 0) => (Format::Xlsx, dir.get(XLSX_WORKBOOK)?, MAX_XLSX_XML),
        (0, 1) => (Format::Ods, dir.get(ODS_CONTENT)?, MAX_ODS_XML),
        _ => return None,
    };
    let bytes = dir.open(&mut stream, entry, cap)?;
    parse_sheet_names(std::str::from_utf8(&bytes).ok()?, format)
}

fn match_order(names: &[String], left: &Sheets, max: usize) -> Option<Vec<usize>> {
    if names.len() != left.len() || names.is_empty() {
        return None;
    }
    let mut by_name = HashMap::with_capacity(left.len());
    for (i, (name, _)) in left.iter().enumerate() {
        if by_name.insert(name.as_str(), i).is_some() {
            return None;
        }
    }
    let mut order = Vec::with_capacity(names.len());
    for name in names {
        if !is_safe_sheet_name(name) {
            return None;
        }
        order.push(by_name.remove(name.as_str())?);
    }
    if !by_name.is_empty() {
        return None;
    }
    order.truncate(max);
    Some(order)
}

// Reject characters Calc replaces on import or percent-escapes LibreOffice decodes in output names.
fn is_safe_sheet_name(name: &str) -> bool {
    let b = name.as_bytes();
    !b.is_empty()
        && b[0] != b'\''
        && b[b.len() - 1] != b'\''
        && !b.iter().any(|&c| {
            c < 0x20 || c == 0x7f || matches!(c, b'*' | b'/' | b':' | b'?' | b'[' | b'\\' | b']')
        })
        && !b
            .windows(3)
            .any(|w| w[0] == b'%' && w[1].is_ascii_hexdigit() && w[2].is_ascii_hexdigit())
}

fn local_name(name: &str) -> &str {
    name.rsplit_once(':').map_or(name, |(_, local)| local)
}

fn xml_decl_ok(pi: &str) -> bool {
    let Some(mut s) = pi.strip_prefix("xml") else {
        return true;
    };
    if !s.is_empty() && !s.starts_with(|c: char| c.is_ascii_whitespace()) {
        return true;
    }
    loop {
        s = s.trim_start_matches(|c: char| c.is_ascii_whitespace());
        if s.is_empty() {
            return true;
        }
        let Some(eq) = s.find('=') else { return false };
        let key = s[..eq].trim_end_matches(|c: char| c.is_ascii_whitespace());
        s = s[eq + 1..].trim_start_matches(|c: char| c.is_ascii_whitespace());
        let Some(&q) = s.as_bytes().first().filter(|&&b| matches!(b, b'"' | b'\'')) else {
            return false;
        };
        s = &s[1..];
        let Some(end) = s.find(q as char) else {
            return false;
        };
        if key == "encoding"
            && !s[..end].eq_ignore_ascii_case("utf-8")
            && !s[..end].eq_ignore_ascii_case("us-ascii")
        {
            return false;
        }
        s = &s[end + 1..];
    }
}

fn decode_attr(raw: &str) -> Option<String> {
    if raw.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return None;
    }
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at + 1..];
        let end = rest.find(';').filter(|&i| i > 0 && i <= MAX_ENTITY_LEN)?;
        let ch = match &rest[..end] {
            "amp" => '&',
            "lt" => '<',
            "gt" => '>',
            "quot" => '"',
            "apos" => '\'',
            ent => {
                let code =
                    if let Some(h) = ent.strip_prefix("#x").or_else(|| ent.strip_prefix("#X")) {
                        u32::from_str_radix(h, 16).ok()?
                    } else {
                        ent.strip_prefix('#')?.parse::<u32>().ok()?
                    };
                char::from_u32(code).filter(|&c| c != '\0')?
            }
        };
        out.push(ch);
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    Some(out)
}

fn scan_start_tag<'a>(
    s: &'a str,
    extract: Option<(Format, &str)>,
) -> Option<(&'a str, bool, Option<String>, &'a str)> {
    let name_end = s.find(|c: char| c.is_ascii_whitespace() || matches!(c, '/' | '>'))?;
    if name_end == 0 {
        return None;
    }
    let tag = &s[..name_end];
    let want = extract.and_then(|(fmt, target)| (local_name(tag) == target).then_some(fmt));
    let mut rest = &s[name_end..];
    let mut extracted: Option<String> = None;
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_ascii_whitespace());
        if let Some(after) = rest.strip_prefix("/>") {
            return Some((tag, true, extracted, after));
        }
        if let Some(after) = rest.strip_prefix('>') {
            return Some((tag, false, extracted, after));
        }
        let attr_end =
            rest.find(|c: char| c.is_ascii_whitespace() || matches!(c, '=' | '/' | '>'))?;
        if attr_end == 0 {
            return None;
        }
        let attr = &rest[..attr_end];
        rest = rest[attr_end..]
            .trim_start_matches(|c: char| c.is_ascii_whitespace())
            .strip_prefix('=')?
            .trim_start_matches(|c: char| c.is_ascii_whitespace());
        let q = match *rest.as_bytes().first()? {
            b'"' => '"',
            b'\'' => '\'',
            _ => return None,
        };
        rest = &rest[1..];
        let val_end = rest.find(q)?;
        let raw_val = &rest[..val_end];
        if raw_val.contains('<') {
            return None;
        }
        if let Some(fmt) = want {
            let is_name = match fmt {
                Format::Xlsx => attr == "name",
                Format::Ods => local_name(attr) == "name",
            };
            if is_name {
                if extracted.is_some() {
                    return None;
                }
                extracted = Some(decode_attr(raw_val)?);
            }
        }
        rest = &rest[val_end + 1..];
        if !rest.starts_with(|c: char| c.is_ascii_whitespace() || matches!(c, '/' | '>')) {
            return None;
        }
    }
}

fn parse_sheet_names(xml: &str, format: Format) -> Option<Vec<String>> {
    let mut rest = xml.strip_prefix('\u{feff}').unwrap_or(xml);
    let mut depth: usize = 0;
    let (mut saw_root, mut in_body, mut saw_body) = (false, false, false);
    let (mut in_target, mut saw_target, mut closed_target) = (false, false, false);
    let mut names = Vec::new();
    let (root_tag, container_tag, item_tag, item_depth) = match format {
        Format::Xlsx => ("workbook", "sheets", "sheet", 2),
        Format::Ods => ("document-content", "spreadsheet", "table", 3),
    };
    while let Some(lt) = rest.find('<') {
        if depth == 0 && !rest[..lt].bytes().all(|b| b.is_ascii_whitespace()) {
            return None;
        }
        rest = &rest[lt + 1..];
        if let Some(after) = rest.strip_prefix("!--") {
            rest = &after[after.find("-->")? + 3..];
        } else if let Some(after) = rest.strip_prefix("![CDATA[") {
            if depth == 0 {
                return None;
            }
            rest = &after[after.find("]]>")? + 3..];
        } else if let Some(after) = rest.strip_prefix('?') {
            let end = after.find("?>")?;
            if !xml_decl_ok(&after[..end]) {
                return None;
            }
            rest = &after[end + 2..];
        } else if rest.starts_with('!') {
            return None;
        } else if let Some(after) = rest.strip_prefix('/') {
            let gt = after.find('>')?;
            let tag = after[..gt].trim_end_matches(|c: char| c.is_ascii_whitespace());
            if tag.is_empty() || tag.bytes().any(|b| b.is_ascii_whitespace()) {
                return None;
            }
            let local = local_name(tag);
            depth = depth.checked_sub(1)?;
            if depth == 0 && local != root_tag {
                return None;
            }
            if format == Format::Ods && in_body && depth == 1 {
                if local != "body" {
                    return None;
                }
                in_body = false;
            }
            if in_target && depth == item_depth - 1 {
                if local != container_tag {
                    return None;
                }
                in_target = false;
                closed_target = true;
            }
            rest = &after[gt + 1..];
        } else {
            let extract = (in_target && depth == item_depth).then_some((format, item_tag));
            let (tag, self_closing, name_attr, after) = scan_start_tag(rest, extract)?;
            let local = local_name(tag);
            if depth == 0 {
                if saw_root || local != root_tag {
                    return None;
                }
                saw_root = true;
            } else if format == Format::Ods && depth == 1 && local == "body" {
                if saw_body {
                    return None;
                }
                saw_body = true;
                in_body = !self_closing;
            } else if depth == item_depth - 1
                && (format == Format::Xlsx || in_body)
                && local == container_tag
            {
                if saw_target {
                    return None;
                }
                saw_target = true;
                closed_target = self_closing;
                in_target = !self_closing;
            } else if in_target && depth == item_depth && local == item_tag {
                if names.len() >= MAX_XML_SHEETS {
                    return None;
                }
                names.push(name_attr?);
            }
            if !self_closing {
                depth = depth.checked_add(1)?;
                if depth > MAX_XML_DEPTH {
                    return None;
                }
            }
            rest = after;
        }
    }
    (depth == 0
        && saw_root
        && closed_target
        && !names.is_empty()
        && rest.bytes().all(|b| b.is_ascii_whitespace()))
    .then_some(names)
}
