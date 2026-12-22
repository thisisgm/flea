// SVG root size as usvg reads the root element, bounded to the first 64 KiB.
use std::io::Read;
use std::path::Path;

const PROBE: usize = 65_536;

// Read up to 64 KiB of an SVG, or up to max_gzip bytes of an SVGZ, from one regular FD.
pub fn read_probe(path: &Path, max_gzip: u64) -> Option<Vec<u8>> {
    let mut file = crate::backend::regfile::open_regular(path)?;
    let mut head = Vec::new();
    (&mut file).take(PROBE as u64).read_to_end(&mut head).ok()?;
    if head.starts_with(&[0x1f, 0x8b]) {
        let rest = max_gzip.saturating_sub(head.len() as u64);
        if rest > 0 {
            file.take(rest).read_to_end(&mut head).ok()?;
        }
    }
    Some(head)
}

// usvg's root size: width and height in user units, a percentage of the viewBox, and 100 for any side left open.
pub fn svg(text: &[u8]) -> Option<(u32, u32, u8)> {
    // A probe cut inside a character keeps the whole characters before it.
    let probe = &text[..text.len().min(PROBE)];
    let text = match std::str::from_utf8(probe) {
        Ok(text) => text,
        Err(e) => std::str::from_utf8(&probe[..e.valid_up_to()]).ok()?,
    };
    let attrs = root(text)?;
    let view = attr(attrs, "viewBox").and_then(|v| {
        let n: Vec<f64> = v
            .split(|c: char| c.is_whitespace() || c == ',')
            .filter(|s| !s.is_empty())
            .map(str::parse)
            .collect::<Result<_, _>>()
            .ok()?;
        (n.len() == 4 && n[2] > 0.0 && n[3] > 0.0).then(|| (n[2], n[3]))
    });
    let side = |name: &str, view_side: Option<f64>| -> Option<f64> {
        let (number, unit) = length(attr(attrs, name).unwrap_or("100%"))?;
        Some(match unit {
            "%" => view_side.unwrap_or(100.0) * number / 100.0,
            "" | "px" => number,
            "in" => number * 96.0,
            "cm" => number * 96.0 / 2.54,
            "mm" => number * 96.0 / 25.4,
            "pt" => number * 4.0 / 3.0,
            "pc" => number * 16.0,
            "em" => number * 12.0,
            "ex" => number * 6.0,
            _ => return None,
        })
    };
    let w = side("width", view.map(|v| v.0))?;
    let h = side("height", view.map(|v| v.1))?;
    let px =
        |v: f64| (v.is_finite() && v >= 0.5 && v < f64::from(u32::MAX)).then(|| v.round() as u32);
    Some((px(w)?, px(h)?, 1))
}

// Sample input: `<?xml ...?><!-- c --><!DOCTYPE svg><svg width="9">`; answers the root's attributes, ` width="9"`.
fn root(text: &str) -> Option<&str> {
    let mut rest = text;
    loop {
        rest = &rest[rest.find('<')?..];
        if let Some(after) = rest.strip_prefix("<!--") {
            rest = &after[after.find("-->")? + 3..];
        } else if rest.starts_with("<?") || rest.starts_with("<!") {
            rest = &rest[rest.find('>')? + 1..];
        } else {
            let tag = rest[1..].strip_prefix("svg")?;
            if !tag.starts_with(|c: char| c.is_whitespace() || c == '>' || c == '/') {
                return None;
            }
            return Some(&tag[..tag.find('>')?]);
        }
    }
}

// Sample input: ` xmlns="..." width='24' height="12px"`; answers the named value without its quotes.
fn attr<'a>(attrs: &'a str, name: &str) -> Option<&'a str> {
    let mut rest = attrs;
    loop {
        rest = rest.trim_start();
        let eq = rest.find('=')?;
        let key = rest[..eq].trim();
        let value = rest[eq + 1..].trim_start();
        let quote = value.chars().next().filter(|c| *c == '"' || *c == '\'')?;
        let end = value[1..].find(quote)?;
        if key == name {
            return Some(value[1..1 + end].trim());
        }
        rest = &value[end + 2..];
    }
}

// Sample input: "12.5px", "1e2", "2em"; an exponent counts only when a digit follows it, so "em" stays the unit.
fn length(value: &str) -> Option<(f64, &str)> {
    let b = value.as_bytes();
    let digits = |mut i: usize| {
        while b.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
        }
        i
    };
    let mut end = digits(usize::from(matches!(b.first(), Some(b'+' | b'-'))));
    if b.get(end) == Some(&b'.') {
        end = digits(end + 1);
    }
    if matches!(b.get(end), Some(b'e' | b'E')) {
        let sign = usize::from(matches!(b.get(end + 1), Some(b'+' | b'-')));
        if b.get(end + 1 + sign).is_some_and(u8::is_ascii_digit) {
            end = digits(end + 1 + sign);
        }
    }
    let (number, unit) = value.split_at(end);
    Some((number.parse().ok()?, unit.trim()))
}
