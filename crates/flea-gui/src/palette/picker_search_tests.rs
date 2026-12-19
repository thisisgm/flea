use super::{color, ratio, stock_fixture, Colors, Theme};

#[test]
fn picker_search_bezel_clears_stock_theme_grounds() {
    let fixture = stock_fixture();
    let palettes = fixture.get("palettes").unwrap().as_object().unwrap();
    assert_eq!(palettes.len(), 23);
    let mut minimum = (f64::INFINITY, "");
    for (name, spec) in palettes {
        let theme = Theme::from_text(spec.as_str().unwrap());
        let colors = Colors::for_picker_search(theme, theme.background, theme.foreground);
        let bezel = color(colors.field_border(false)).quantized();
        for ground in [theme.background, colors.field] {
            let contrast = ratio(bezel, color(ground).quantized());
            assert!(contrast >= 3.05, "{name} picker search bezel: {contrast}");
            if contrast < minimum.0 {
                minimum = (contrast, name);
            }
        }
    }
    eprintln!(
        "Picker search bezel minimum: {:.4}:1 ({})",
        minimum.0, minimum.1
    );
}
