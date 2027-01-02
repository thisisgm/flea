//! Validate each sandbox reply before publishing its text or picture.
use super::{png, retention, FILE_BYTES, MAX_SIDE, MAX_TEXT_LINES, PNG_NAME, PNG_SIGNATURE};
use flea::jsondoc::Json;
use flea::ui_logic_plugin_settings::manifest::Manifest;
use std::io::Read;
use std::path::{Path, PathBuf};

pub(super) fn answer(
    manifest: &Manifest,
    answer: &Json,
    pages: Option<u32>,
    work: &Path,
    root: &Path,
) -> Result<Json, String> {
    let declared = manifest
        .block("previewer")
        .and_then(|b| b.get("output"))
        .and_then(Json::as_str);
    let op = ("op".to_string(), Json::Str("preview".into()));
    let mut fields = match (declared, answer.get("text").and_then(Json::as_str)) {
        (Some("text"), Some(text)) => vec![op, ("text".into(), Json::Str(plain(text)))],
        (Some("png"), None) => {
            let (path, w, h) = picture(work, root)?;
            vec![
                op,
                ("png".into(), Json::Str(path.to_string_lossy().into_owned())),
                ("width".into(), Json::Num(w.to_string())),
                ("height".into(), Json::Num(h.to_string())),
            ]
        }
        _ => return Err("plugin preview does not match its declared output".into()),
    };
    if let Some(pages) = pages {
        fields.push(("pages".into(), Json::Num(pages.to_string())));
    }
    Ok(Json::Obj(fields))
}

// Plain text only: no control characters but newline and tab, and a bounded line count.
fn plain(text: &str) -> String {
    text.replace("\r\n", "\n")
        .lines()
        .take(MAX_TEXT_LINES)
        .map(|line| {
            line.chars()
                .filter(|c| *c == '\t' || !c.is_control())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub(super) fn picture(work: &Path, root: &Path) -> Result<(PathBuf, u32, u32), String> {
    let path = work.join(PNG_NAME);
    let refuse = || "invalid plugin preview picture".to_string();
    let mut input = crate::backend::regfile::open_if_regular(&path, crate::oflags::O_NOFOLLOW)
        .map_err(|_| refuse())?;
    if input.metadata().map_err(|_| refuse())?.len() > FILE_BYTES {
        return Err(refuse());
    }
    let mut head = [0u8; 24];
    input.read_exact(&mut head).map_err(|_| refuse())?;
    if !head.starts_with(PNG_SIGNATURE) {
        return Err(refuse());
    }
    let (w, h) = crate::backend::imagesize::from_header(&head).ok_or_else(refuse)?;
    if !(1..=MAX_SIDE).contains(&w) || !(1..=MAX_SIDE).contains(&h) {
        return Err(refuse());
    }
    png::check(&input, root)?;
    let shown = retention::publish(&path, root)?;
    Ok((shown, w, h))
}
