use super::*;

#[test]
fn jetbrains_sheet_keeps_its_logical_boxes_at_each_raster_density() {
    let sandbox = TestDir::new("font-specimen-density");
    let font = sandbox.path().join("JetBrainsMono-Regular.ttf");
    fs::write(&font, FONT).unwrap();
    for slot in ["look", "column"] {
        let mut reference = None;
        for scale in [1., 1.25, 1.5, 2.] {
            let out = sandbox.dir(&format!("{slot}-{scale}"));
            let mut request = args(&font, &out, "sheet", slot);
            request[5] = [22., 15., 12.]
                .map(|px: f32| (px * scale).round().to_string())
                .join(",");
            request[6] = PALETTE.to_owned();
            request.push(format!("scale={scale}"));
            assert_eq!(run(&request), 0);
            let logical = |pixels: u32| (pixels as f32 / scale).round() as u32;
            let boxes: Vec<_> = read_rows(&out, INKED_SHEET_FILES)
                .into_iter()
                .enumerate()
                .map(|(i, (w, h, _))| {
                    if (w, h) == (1, 1) {
                        return (w, h);
                    }
                    let y_border = if i == ROWS { 0 } else { 2 };
                    (logical(w - 2), logical(h - y_border))
                })
                .collect();
            assert_eq!(
                &boxes,
                reference.get_or_insert_with(|| boxes.clone()),
                "{slot} at {scale}x"
            );
        }
    }
}
