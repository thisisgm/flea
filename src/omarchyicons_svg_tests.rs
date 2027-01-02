use super::*;

// The icon roles Omarchy 4.6 gives a template, for dark, light, and monochrome themes.
const DARK: [(&str, &str); 11] = [
    ("icon_main", "#7aa2f7"),
    ("icon_main_end", "#9ab8f9"),
    ("icon_mark", "#bb9af7"),
    ("icon_paper", "#c0caf5"),
    ("icon_body", "#1a1b26"),
    ("icon_edge", "#414868"),
    ("icon_ink", "#565f89"),
    ("icon_shadow", "#101119"),
    ("icon_contrast", "#101119"),
    ("icon_red", "#f7768e"),
    ("icon_orange", "#ff9e64"),
];
const LIGHT: [(&str, &str); 11] = [
    ("icon_main", "#1e66f5"),
    ("icon_main_end", "#1a56cf"),
    ("icon_mark", "#8839ef"),
    ("icon_paper", "#eff1f5"),
    ("icon_body", "#dce0e8"),
    ("icon_edge", "#acb0be"),
    ("icon_ink", "#8c8fa1"),
    ("icon_shadow", "#aeb2be"),
    ("icon_contrast", "#ffffff"),
    ("icon_red", "#d20f39"),
    ("icon_orange", "#fe640b"),
];
const MONO: [(&str, &str); 11] = [
    ("icon_main", "#d4d4d4"),
    ("icon_main_end", "#a3a3a3"),
    ("icon_mark", "#e5e5e5"),
    ("icon_paper", "#f5f5f5"),
    ("icon_body", "#121212"),
    ("icon_edge", "#333333"),
    ("icon_ink", "#737373"),
    ("icon_shadow", "#080808"),
    ("icon_contrast", "#080808"),
    ("icon_red", "#d4d4d4"),
    ("icon_orange", "#a3a3a3"),
];

fn fill(template: &str, palette: &[(&str, &str)]) -> String {
    palette
        .iter()
        .fold(template.to_string(), |text, (token, color)| {
            text.replace(&format!("{{{{ {token} }}}}"), color)
        })
}

// Sample input: `M21 21H3V3h2`, whose points are the corners of one closed outline.
fn outline_area(path: &str) -> f64 {
    let (mut x, mut y, mut points) = (0f64, 0f64, Vec::new());
    let mut rest = path.trim_end_matches('Z');
    while let Some(command) = rest.chars().next() {
        let end = rest[1..]
            .find(|c: char| c.is_ascii_alphabetic())
            .map_or(rest.len(), |at| at + 1);
        let numbers: Vec<f64> = rest[1..end]
            .split_whitespace()
            .map(|n| n.parse().unwrap())
            .collect();
        match command {
            'M' => (x, y) = (numbers[0], numbers[1]),
            'H' => x = numbers[0],
            'V' => y = numbers[0],
            other => panic!("unexpected path command {other}"),
        }
        points.push((x, y));
        rest = &rest[end..];
    }
    let next = points.iter().cycle().skip(1);
    let twice: f64 = points
        .iter()
        .zip(next)
        .map(|(a, b)| a.0 * b.1 - b.0 * a.1)
        .sum();
    twice.abs() / 2.
}

// The mark is the last path in every file; Sample input: `<path fill="#fff" d="M21 21H3Z"/>`.
fn mark(svg: &str) -> &str {
    let path = &svg[svg.rfind(" d=\"").expect("a mark path") + 4..];
    &path[..path.find('"').expect("a closed path")]
}

#[test]
fn every_template_renders_cleanly_across_dark_light_and_monochrome_themes() {
    for (set, file, template) in TEMPLATES {
        for palette in [DARK, LIGHT, MONO] {
            let label = format!("{set}/{file} on {}", palette[4].1);
            let rendered = fill(template, &palette);
            assert!(
                !rendered.contains("{{") && !rendered.contains("}}"),
                "{label}: {rendered}"
            );
            assert_well_formed_svg(&label, &rendered);
            if set == "papercraft" {
                assert!(
                    rendered.contains("<linearGradient id=\"main\"")
                        && rendered.contains(&format!("stop-color=\"{}\"", palette[0].1))
                        && rendered.contains(&format!("stop-color=\"{}\"", palette[1].1))
                        && rendered.contains("fill=\"url(#main)\""),
                    "{label} missing papercraft main gradient"
                );
                if file == ICON_FILE {
                    assert!(
                        rendered.contains(&format!("fill=\"{}\"", palette[7].1)),
                        "{label} missing papercraft hard shadow"
                    );
                }
            } else {
                assert!(
                    rendered.contains("shape-rendering=\"crispEdges\"")
                        && rendered.contains(&format!("fill=\"{}\"", palette[0].1)),
                    "{label} missing crisp arcade main fill"
                );
            }
        }
    }
}

#[test]
fn templates_are_bare_oem_marks_without_tile_boxes_or_qtsvg_hazards() {
    for (set, file, template) in TEMPLATES {
        let is_papercraft = set == "papercraft";
        let is_papercraft_icon = is_papercraft && file == ICON_FILE;
        for (token, wanted) in [
            ("{{ icon_main }}", true),
            ("{{ icon_main_end }}", is_papercraft),
            ("{{ icon_shadow }}", is_papercraft_icon),
            ("{{ icon_body }}", false),
            ("{{ icon_edge }}", false),
            ("{{ foreground }}", false),
        ] {
            assert_eq!(template.contains(token), wanted, "{set}/{file} {token}");
        }
        for forbidden in [
            "fill=\"#",
            "stroke=\"#",
            "stop-color=\"#",
            "<clipPath",
            "<filter",
        ] {
            assert!(
                !template.contains(forbidden),
                "{set}/{file} contains forbidden {forbidden}"
            );
        }
    }
}

#[test]
fn every_icon_draws_the_same_nine_band_mark() {
    let icon = include_str!("../packaging/com.thisisgm.flea.svg");
    let logo = include_str!("../packaging/com.thisisgm.flea-logo.svg");
    assert_well_formed_svg("static/flea.svg", icon);
    assert_well_formed_svg("static/flea-logo.svg", logo);
    // 49 of the 81 cells are ink; one cell is 32 units in the static icon and 2 in every other file.
    assert_eq!(outline_area(mark(icon)), 49. * 32. * 32.);
    for svg in TEMPLATES.map(|(_, _, body)| body).into_iter().chain([logo]) {
        assert_eq!(outline_area(mark(svg)), 49. * 4., "{svg}");
    }
    assert_eq!(
        icon,
        include_str!("../docs/images/icon.svg"),
        "the README icon is the packaged one"
    );
}

fn assert_well_formed_svg(label: &str, text: &str) {
    let trimmed = text.trim();
    assert!(
        trimmed.starts_with("<svg ") && trimmed.ends_with("</svg>"),
        "{label} missing svg root"
    );
    assert!(
        trimmed.contains("xmlns=\"http://www.w3.org/2000/svg\""),
        "{label} missing xmlns"
    );
    assert!(trimmed.contains("viewBox=\""), "{label} missing viewBox");
    let mut stack: Vec<String> = Vec::new();
    let bytes = trimmed.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != b'<' {
            i += 1;
            continue;
        }
        if trimmed[i..].starts_with("<!--") {
            let end = trimmed[i + 4..].find("-->").expect("closed xml comment");
            i += 4 + end + 3;
            continue;
        }
        let end = trimmed[i..].find('>').expect("closed xml tag");
        let inner = trimmed[i + 1..i + end].trim();
        if let Some(closing) = inner.strip_prefix('/') {
            let open = stack.pop().expect("matching open tag");
            assert_eq!(open, closing.trim(), "{label} mismatched closing tag");
        } else if !inner.ends_with('/') {
            let tag = inner.split_whitespace().next().expect("tag name");
            stack.push(tag.to_string());
        }
        i += end + 1;
    }
    assert!(stack.is_empty(), "{label} unclosed tags: {stack:?}");
}
