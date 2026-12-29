use crate::backend::fontinfo::{MAX_PX, MIN_PX, TEXT_LIMIT};
use crate::jsondoc::{self, Json};
use flea::ui_logic_doc_preview::font;
use std::path::PathBuf;

pub const SAMPLES: usize = font::SAMPLE_SIZES.len();
pub(in crate::backend::fontinfo) const NATIVE_SAMPLES: usize = font::SPECIMEN_LINES;
type Inks = [String; 6];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Slot {
    #[default]
    Look,
    Column,
}

impl Slot {
    pub(in crate::backend::fontinfo) fn name(self) -> &'static str {
        match self {
            Self::Look => "look",
            Self::Column => "column",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) enum Specimen {
    #[default]
    Legacy,
    Sheet(Option<Inks>),
    Code(Inks),
}

impl Specimen {
    pub(in crate::backend::fontinfo) fn name(&self) -> &'static str {
        match self {
            Self::Legacy => "legacy",
            Self::Sheet(_) => "sheet",
            Self::Code(_) => "code",
        }
    }

    pub(in crate::backend::fontinfo) fn inks_csv(&self) -> String {
        match self {
            Self::Sheet(Some(inks)) | Self::Code(inks) => inks.join(","),
            _ => String::new(),
        }
    }

    pub(in crate::backend::fontinfo) fn native_batch(&self) -> Option<Batch> {
        match self {
            Self::Legacy => None,
            Self::Sheet(None) => Some(Batch::Sheet),
            Self::Sheet(Some(_)) => Some(Batch::InkedSheet),
            Self::Code(_) => Some(Batch::Code),
        }
    }
}

#[derive(Clone, Copy)]
pub(in crate::backend::fontinfo) enum Batch {
    Sample,
    Sheet,
    InkedSheet,
    Code,
}

impl Batch {
    pub(in crate::backend::fontinfo) fn count(self) -> usize {
        match self {
            Self::Sample => SAMPLES,
            Self::Sheet => NATIVE_SAMPLES,
            Self::InkedSheet => font::FIRST_SHEET_FILES,
            Self::Code => font::MORE_EXAMPLES,
        }
    }

    pub(in crate::backend::fontinfo) fn packed(self, index: usize) -> bool {
        match self {
            Self::Sample | Self::Sheet => false,
            Self::InkedSheet => index == NATIVE_SAMPLES,
            Self::Code => true,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Options {
    pub(in crate::backend::fontinfo) slot: Slot,
    pub(in crate::backend::fontinfo) specimen: Specimen,
    pub(in crate::backend::fontinfo) code_size: Option<u16>,
}

#[derive(Clone, Debug)]
pub struct Ask {
    pub id: usize,
    pub path: PathBuf,
    pub fg: String,
    pub bg: String,
    pub sizes: Vec<usize>,
    pub text: String,
    pub(in crate::backend::fontinfo) options: Result<Options, &'static str>,
}

impl Ask {
    pub fn parse(line: &str) -> Self {
        let doc = jsondoc::parse(line);
        let number = |value: &Json| match value {
            Json::Num(digits) => digits.parse::<usize>().ok(),
            _ => None,
        };
        let get = |key| doc.as_ref().ok()?.get(key);
        let text = |key| {
            get(key)
                .and_then(Json::as_str)
                .unwrap_or_default()
                .to_owned()
        };
        Self {
            // Echo a readable id even if a malformed request has to be refused.
            id: if doc.is_ok() {
                get("id").and_then(number)
            } else {
                crate::json::field_usize(line, "id")
            }
            .unwrap_or(0),
            path: flea::bytename::exact(text("path")),
            fg: text("fg"),
            bg: text("bg"),
            sizes: get("sizes")
                .and_then(Json::as_array)
                .and_then(|values| values.iter().map(number).collect::<Option<_>>())
                .unwrap_or_default(),
            text: text("text"),
            options: doc
                .as_ref()
                .map_err(|_| "that font sample request is not valid JSON")
                .and_then(|doc| {
                    if doc.get("id").is_some_and(|value| number(value).is_none()) {
                        return Err("a font sample id must be a non-negative integer");
                    }
                    parse_options(doc)
                }),
        }
    }

    pub(super) fn check(&self) -> Result<&Options, String> {
        let options = self.options.as_ref().map_err(|err| *err)?;
        if !self.path.is_absolute() {
            return Err("a font sample takes an absolute path".to_string());
        }
        if !hex_colour(&self.fg) || !hex_colour(&self.bg) {
            return Err("a font sample takes #rrggbb colours".to_string());
        }
        let allowed = usize::from(MIN_PX)..=usize::from(MAX_PX);
        if self.sizes.len() != SAMPLES || self.sizes.iter().any(|px| !allowed.contains(px)) {
            return Err(format!(
                "a font sample takes {SAMPLES} sizes from {MIN_PX} to {MAX_PX} pixels"
            ));
        }
        label_text(&self.text)?;
        Ok(options)
    }

    pub(in crate::backend::fontinfo) fn sizes_csv(&self) -> String {
        self.sizes
            .iter()
            .map(usize::to_string)
            .collect::<Vec<_>>()
            .join(",")
    }
}

fn parse_options(doc: &Json) -> Result<Options, &'static str> {
    let slot = match doc.get("slot").map(Json::as_str) {
        None | Some(Some("look")) => Slot::Look,
        Some(Some("column")) => Slot::Column,
        _ => return Err("a font sample slot is look or column"),
    };
    let specimen = match doc.get("specimen").map(Json::as_str) {
        None if doc.get("inks").is_none() => Specimen::Legacy,
        None => return Err("inks are only used by sheet and code specimens"),
        Some(Some("sheet")) => Specimen::Sheet(
            doc.get("inks")
                .map(|value| parse_inks(value).ok_or("a sheet specimen takes six #rrggbb inks"))
                .transpose()?,
        ),
        Some(Some("code")) => Specimen::Code(
            doc.get("inks")
                .and_then(parse_inks)
                .ok_or("a code specimen takes six #rrggbb inks")?,
        ),
        _ => return Err("a font specimen is sheet or code"),
    };
    let code_size = match doc.get("codeSize") {
        None => None,
        Some(value) if matches!(specimen, Specimen::Sheet(Some(_)) | Specimen::Code(_)) => {
            Some(parse_code_size(value).ok_or("codeSize must be an integer from 6 to 400 pixels")?)
        }
        Some(_) => return Err("codeSize is only used by inked sheet and code specimens"),
    };
    Ok(Options {
        slot,
        specimen,
        code_size,
    })
}

fn parse_code_size(value: &Json) -> Option<u16> {
    let Json::Num(digits) = value else {
        return None;
    };
    let px = digits.parse().ok()?;
    (MIN_PX..=MAX_PX).contains(&px).then_some(px)
}

fn parse_inks(value: &Json) -> Option<Inks> {
    let inks = value
        .as_array()
        .and_then(|inks| <&[Json; 6]>::try_from(inks).ok())
        .filter(|inks| inks.iter().all(|ink| ink.as_str().is_some_and(hex_colour)))?;
    Some(
        inks.each_ref()
            .map(|ink| ink.as_str().unwrap_or_default().to_owned()),
    )
}

fn hex_colour(s: &str) -> bool {
    s.len() == 7 && s.starts_with('#') && s[1..].bytes().all(|b| b.is_ascii_hexdigit())
}

// label: reads a file for a leading @ and expands backslash and percent escapes.
pub(super) fn label_text(text: &str) -> Result<String, String> {
    if text.is_empty()
        || text.len() > TEXT_LIMIT
        || text.starts_with('@')
        || text.chars().any(|c| c.is_control() || c == '\\')
    {
        return Err("that sample text cannot be drawn".to_string());
    }
    Ok(text.replace('%', "%%"))
}
