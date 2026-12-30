#[test]
fn column_document_and_picture_insets_use_the_named_frame_border() {
    // The document inset is in selection_preview_render.rs, the still fit in selection_preview_fitted.rs and the moving fit in selection_preview_picture.rs; each is pinned in its own file.
    let sources = [
        ("document", include_str!("../selection_preview_render.rs")),
        ("still", include_str!("../selection_preview_fitted.rs")),
        ("moving", include_str!("../selection_preview_picture.rs")),
    ];
    for (inset, source) in sources {
        for dimension in ["width", "height"] {
            assert!(
                !source.contains(&format!("({dimension} - 2.)")),
                "the {inset} {dimension} must inset by the named frame border on both sides"
            );
            assert_eq!(
                source
                    .matches(&format!("({dimension} - 2. * FRAME_BORDER)"))
                    .count(),
                1,
                "the {inset} must inset its {dimension} by the frame border"
            );
        }
    }
}
