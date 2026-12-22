use super::*;
use gpui::{
    font, point, px, FontRun, FontWeight, RenderGlyphParams, TestAppContext, TestDispatcher,
};
use std::collections::HashSet;

#[test]
fn bundled_faces_shape_and_rasterize_distinct_weights_without_ligatures() {
    let platform = gpui_platform::current_platform(true).text_system();
    let app =
        TestAppContext::build_with_text_system(TestDispatcher::new(0), None, platform.clone());
    app.update(|cx| {
        let text = cx.text_system();
        if text
            .all_font_names()
            .iter()
            .any(|name| name == BUNDLED_FAMILY)
        {
            // Register the embedded files explicitly when a system installation exists.
            text.add_fonts(FACES.map(Cow::Borrowed).into()).unwrap();
        } else {
            register(cx);
        }
    });
    app.update(|cx| {
        let text = cx.text_system();
        let font_size = px(48.);
        let mut faces = HashSet::new();
        let mut previous_ink = 0;
        let sample = "H->!=:://";
        let weights = [
            FontWeight::NORMAL,
            FontWeight::MEDIUM,
            FontWeight::SEMIBOLD,
            FontWeight::BOLD,
        ];
        for (weight, bytes) in weights.into_iter().zip(FACES) {
            let mut descriptor = font(BUNDLED_FAMILY);
            descriptor.weight = weight;
            let face = text.resolve_font(&descriptor);
            assert_eq!(
                text.font_family_name(face).unwrap().as_ref(),
                BUNDLED_FAMILY
            );
            assert!(faces.insert(face), "{weight:?} reused a lighter face");
            let loaded = text.font_data(face).unwrap();
            assert!(
                loaded.as_ref().as_ref() == bytes,
                "{weight:?} loaded a different file"
            );
            let layout = platform.layout_line(
                sample,
                font_size,
                &[FontRun {
                    len: sample.len(),
                    font_id: face,
                }],
            );
            assert_eq!(layout.runs.len(), 1);
            let run = &layout.runs[0];
            assert_eq!(run.font_id, face);
            assert_eq!(run.glyphs.len(), sample.len());
            for ((index, ch), glyph) in sample.char_indices().zip(run.glyphs.iter()) {
                assert_eq!(glyph.index, index);
                assert_eq!(Some(glyph.id), platform.glyph_for_char(face, ch), "{ch}");
            }
            let params = RenderGlyphParams {
                font_id: face,
                glyph_id: run.glyphs[0].id,
                font_size,
                subpixel_variant: point(0, 0),
                scale_factor: 1.,
                is_emoji: false,
                subpixel_rendering: false,
                dilation: 0,
            };
            let bounds = platform.glyph_raster_bounds(&params).unwrap();
            let (_, alpha) = platform.rasterize_glyph(&params, bounds).unwrap();
            let ink: u32 = alpha.into_iter().map(u32::from).sum();
            println!("JetBrains Mono NL {weight:?}: {face:?}, H alpha sum {ink}");
            assert!(ink > previous_ink);
            previous_ink = ink;
        }
    });
}
