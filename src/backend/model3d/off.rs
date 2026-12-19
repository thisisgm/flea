use super::{number, text, Builder, Color, Result, MAX_POLYGON_VERTICES, MAX_VERTICES};

fn field<'a>(fields: &mut impl Iterator<Item = &'a str>) -> Result<&'a str> {
    fields.next().ok_or_else(|| "missing OFF field".into())
}

fn count<'a>(fields: &mut impl Iterator<Item = &'a str>, max: usize) -> Result<usize> {
    field(fields)?
        .parse()
        .ok()
        .filter(|&value| value <= max)
        .ok_or_else(|| "invalid OFF count or index".into())
}

fn color<'a>(fields: impl Iterator<Item = &'a str>) -> Result<Option<Color>> {
    let mut out = [255; 4];
    let mut values = [0.; 4];
    let mut len = 0;
    let mut normalized = false;
    for token in fields {
        if len == values.len() {
            return Err("too many OFF color components".into());
        }
        normalized |= token.bytes().any(|b| matches!(b, b'.' | b'e' | b'E'));
        values[len] = number(token)?;
        len += 1;
    }
    match len {
        // A single face value is a colormap index.
        0 | 1 => return Ok(None),
        3 | 4 => {}
        _ => return Err("invalid OFF color".into()),
    }
    let max = if normalized { 1. } else { 255. };
    for (channel, value) in out.iter_mut().zip(&values[..len]) {
        if !(0. ..=max).contains(value) {
            return Err("OFF color out of range".into());
        }
        *channel = (value * 255. / max).round() as u8;
    }
    Ok(Some(out))
}

pub(super) fn parse(bytes: &[u8], model: &mut Builder) -> Result<()> {
    let mut lines = text(bytes)?
        .lines()
        .map(|line| line.split('#').next().unwrap_or("").trim())
        .filter(|line| !line.is_empty());
    let header = field(&mut lines)?;
    let (kind, rest) = header.split_once(char::is_whitespace).unwrap_or((header, ""));
    let (colored, normals) = match kind {
        "OFF" => (false, false),
        "COFF" => (true, false),
        "NOFF" => (false, true),
        "CNOFF" => (true, true),
        _ => return Err("unsupported OFF header".into()),
    };
    let mut counts = if rest.is_empty() { field(&mut lines)? } else { rest }.split_whitespace();
    let vertices = count(&mut counts, MAX_VERTICES)?;
    let faces = count(&mut counts, model.max_triangles)?;
    field(&mut counts)?
        .parse::<u64>()
        .map_err(|_| "invalid OFF edge count")?;

    for _ in 0..vertices {
        let mut fields = field(&mut lines)?.split_whitespace();
        let mut point = [0.; 3];
        for component in &mut point {
            *component = number(field(&mut fields)?)? as f32;
        }
        if normals {
            for _ in 0..3 {
                number(field(&mut fields)?)?;
            }
        }
        let rgba = if colored { color(fields)? } else { None };
        model.vertex(point, rgba)?;
    }
    for _ in 0..faces {
        let mut fields = field(&mut lines)?.split_whitespace();
        let len = count(&mut fields, MAX_POLYGON_VERTICES)?;
        if len < 3 || vertices == 0 {
            return Err("invalid OFF face".into());
        }
        model.admit_triangles(len - 2)?;
        let mut indices = Vec::with_capacity(len);
        for _ in 0..len {
            indices.push(count(&mut fields, vertices - 1)? as u32);
        }
        let rgba = color(fields)?;
        for edge in indices[1..].windows(2) {
            model.triangle([indices[0], edge[0], edge[1]], [rgba; 3], None)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::{parse_thumbnail, supported};

    #[test]
    fn off_headers_and_quad() {
        for (header, tail) in [("OFF", ""), ("NOFF", " 0 0 1"),
            ("COFF", " 255 0 0"), ("CNOFF", " 0 0 1 255 0 0")] {
            let mesh = format!(
                "#mesh\n{header} 4 1 4\n0 0 0{tail}\n1 0 0{tail}\n1 1 0{tail}\n0 1 0{tail}\n4 0 1 2 3 # quad\n"
            );
            let model = parse_thumbnail("off", mesh.as_bytes(), false).unwrap();
            assert_eq!(model.triangles[1].vertices, [0, 2, 3]);
            assert_eq!(model.vertices[0].color.is_some(), header.contains('C'));
        }
        assert_eq!(supported("cube.OFF"), Some("off"));
        assert!(parse_thumbnail("off", b"OFF\n12000001 1 0\n", false).is_err());
        assert!(parse_thumbnail("off", b"OFF\n1 1 0\n0 0 0\n3 0 0 1\n", false).is_err());
    }

    #[test]
    fn off_ignores_unused_edge_count_after_parsing_it() {
        let mesh = "OFF\n3 1 1000000\n0 0 0\n1 0 0\n0 1 0\n3 0 1 2\n";
        let model = parse_thumbnail("off", mesh.as_bytes(), false).unwrap();
        assert_eq!(model.triangles.len(), 1);
        assert!(parse_thumbnail("off", mesh.replace("1000000", "-1").as_bytes(), false).is_err());
    }
}
