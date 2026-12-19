use super::ModelExt;
use super::{Builder, Layer, Result, MAX_LINE_BYTES};

#[path = "gcode_motion.rs"]
mod motion;
use motion::Machine;

// Sample input: ; printer_model = MK4\nG90\nM83\nG1 X10 E1 F1200\n.
pub(super) fn parse(bytes: &[u8], model: &mut Builder) -> Result<()> {
    let source = super::text(bytes)?;
    if model.prefer_embedded {
        scan(source, model, None)?;
        if !model.thumbnails.is_empty() {
            return Ok(());
        }
    }
    let mut machine = Machine::default();
    scan(source, model, Some(&mut machine))?;
    let segments = model.segments.len() as u32;
    if let Some(layer) = model.layers.last_mut() {
        layer.segment_count = segments - layer.first_segment;
    } else if segments != 0 {
        model.layers.push(Layer {
            z_mm: machine.position[2] as f32,
            first_segment: 0,
            segment_count: segments,
        });
    }
    Ok(())
}

fn scan(source: &str, model: &mut Builder, mut machine: Option<&mut Machine>) -> Result<()> {
    let mut thumbnail: Option<(String, usize, String)> = None;
    for line in source.lines() {
        if line.len() > MAX_LINE_BYTES {
            return Err("G-code line exceeds its bound".into());
        }
        let (code, comment) = line.split_once(';').unwrap_or((line, ""));
        let comment = comment.trim();
        if let Some((format, expected, encoded)) = thumbnail.as_mut() {
            if comment.starts_with("thumbnail") && comment.contains(" end") {
                if encoded.len() != *expected {
                    return Err("G-code thumbnail length mismatch".into());
                }
                let bytes = super::codecs::base64(encoded)?;
                model.thumbnail(None, format, bytes)?;
                thumbnail = None;
            } else {
                if !code.trim().is_empty()
                    || encoded.len() + comment.len() > super::MAX_THUMBNAIL * 2
                {
                    return Err("invalid G-code thumbnail".into());
                }
                encoded.push_str(comment);
            }
            continue;
        }
        if comment.starts_with("thumbnail") && comment.contains(" begin ") {
            let w: Vec<&str> = comment.split_whitespace().collect();
            if w.len() != 4 {
                return Err("invalid G-code thumbnail header".into());
            }
            let expected = w[3]
                .parse::<usize>()
                .map_err(|_| "invalid thumbnail length")?;
            if expected > super::MAX_THUMBNAIL * 2 {
                return Err("G-code thumbnail exceeds its bound".into());
            }
            let format = match w[0] {
                "thumbnail" => "png",
                "thumbnail_JPG" => "jpg",
                "thumbnail_QOI" => "qoi",
                _ => return Err("unsupported thumbnail format".into()),
            };
            thumbnail = Some((format.into(), expected, String::new()));
            continue;
        }
        if let Some(machine) = machine.as_deref_mut() {
            super::projectmeta::pairs(model, comment);
            machine.line(model, code)?;
        }
    }
    if thumbnail.is_some() {
        return Err("truncated G-code thumbnail".into());
    }
    Ok(())
}
