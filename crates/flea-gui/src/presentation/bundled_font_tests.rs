use super::*;
use gpui::{font, point, px, FontRun, FontWeight, RenderGlyphParams, TestAppContext};
use std::collections::HashSet;

#[test]
fn bundled_faces_shape_and_rasterize_distinct_weights_without_ligatures() {
    let platform = gpui_platform::current_platform(true).text_system();
    let app = TestAppContext::builder()
        .with_seed(0)
        .with_text_system(platform.clone())
        .build();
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

// One of the bundled faces as a system file of another weight.
fn system_face(bytes: &[u8], weight: u16) -> Vec<u8> {
    let mut face = bytes.to_vec();
    let tables = usize::from(u16::from_be_bytes([face[4], face[5]]));
    let record = (0..tables)
        .map(|at| 12 + at * 16)
        .find(|at| &face[*at..at + 4] == b"OS/2")
        .unwrap();
    let table = u32::from_be_bytes(face[record + 8..record + 12].try_into().unwrap()) as usize;
    // usWeightClass is the third field of OS/2.
    face[table + 4..table + 6].copy_from_slice(&weight.to_be_bytes());
    face
}

#[test]
fn a_partial_system_family_keeps_its_faces_and_takes_the_missing_weights() {
    const CHILD: &str = "FLEA_TEST_PARTIAL_FAMILY";
    let (light, bold) = (system_face(FACES[1], 300), system_face(FACES[2], 700));
    if std::env::var_os(CHILD).is_some() {
        let platform = gpui_platform::current_platform(true).text_system();
        let app = TestAppContext::builder()
            .with_seed(0)
            .with_text_system(platform)
            .build();
        app.update(|cx| {
            let text = cx.text_system().clone();
            let bytes = |weight| {
                let mut font = font(BUNDLED_FAMILY);
                font.weight = weight;
                text.font_data(text.resolve_font(&font)).unwrap()
            };
            assert!(
                bytes(FontWeight::NORMAL).as_ref().as_ref() == light,
                "the fixture has no regular face"
            );
            register(cx);
            for (weight, expected) in [
                (FontWeight::LIGHT, light.as_slice()),
                (FontWeight::NORMAL, FACES[0]),
                (FontWeight::MEDIUM, FACES[1]),
                (FontWeight::SEMIBOLD, FACES[2]),
                (FontWeight::BOLD, bold.as_slice()),
            ] {
                assert!(
                    bytes(weight).as_ref().as_ref() == expected,
                    "{weight:?} loaded a different file"
                );
            }
        });
        return;
    }
    let fixture = crate::presentation::fixture::Fixture::new("partial-font-family");
    let root = fixture.path();
    fixture.write(&root.join("fonts/Light.ttf"), &light);
    fixture.write(&root.join("fonts/Bold.ttf"), &bold);
    let config = root.join("fonts.conf");
    fixture.write(
        &config,
        format!(
            "<fontconfig><dir>{}</dir><cachedir>{}</cachedir></fontconfig>",
            root.join("fonts").display(),
            root.join("cache").display()
        ),
    );
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            &format!(
                "{}::a_partial_system_family_keeps_its_faces_and_takes_the_missing_weights",
                module_path!().split_once("::").unwrap().1
            ),
        ])
        .env(CHILD, "1")
        .env("FONTCONFIG_FILE", &config)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success() && stdout.contains("1 passed"),
        "{stdout}{}",
        String::from_utf8_lossy(&output.stderr)
    );
    fixture.cleanup();
}
