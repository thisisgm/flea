use super::{fx, kind_of, labels, named, value, Extra, Meta};

#[test]
fn dxf_layout_aspect_is_omitted_from_full_facts() {
    let i18n = super::super::english();
    let extents = b"0\nSECTION\n2\nHEADER\n9\n$EXTMIN\n10\n0\n20\n0\n9\n$EXTMAX\n10\n20\n20\n5\n0\nENDSEC\n";
    let headerless = b"0\nSECTION\n2\nENTITIES\n0\nLINE\n11\n10\n0\nENDSEC\n0\nEOF\n";
    for (head, aspect) in [(extents.as_slice(), (1000, 250)), (headerless.as_slice(), (1000, 750))] {
        let (w, h) = crate::dxf::header_aspect(head).unwrap();
        assert_eq!((w, h), aspect);
        let meta = Meta { w, h, ..Meta::default() };
        let row = named("drawing.DXF", "image-x-generic");
        let facts = fx(&i18n, kind_of(&row.name, &row.icon), &row, Some(&meta), "DXF drawing", Extra::default());
        assert_eq!(labels(&facts), "Kind|Size|Modified");
    }

    let photo = named("photo.png", "image-x-generic");
    let meta = Meta { w: 640, h: 480, ..Meta::default() };
    let facts = fx(&i18n, kind_of(&photo.name, &photo.icon), &photo, Some(&meta), "PNG image", Extra::default());
    assert_eq!(labels(&facts), "Kind|Size|Modified|Pixels");
    assert_eq!(value(&facts, "Pixels"), "640 \u{d7} 480");
}
