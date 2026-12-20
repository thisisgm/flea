use super::{ascii, doc, e, non_bg, parse_prims};
use crate::dxf::color::{canvas_rgb, ink_rgb, resolve_entity, ACI_RGB, CadColor, Ink};
use crate::dxf::geometry::Primitive;
use crate::dxf::stream::{PairStream, Val};
use crate::dxf::{
    header_aspect, render_canvas, render_thumbnail, CanvasStyle, ChannelOrder, DxfError,
    MAX_INPUT_BYTES, MAX_RASTER_EDGE, MAX_SPLINE_KNOTS,
};

const BIN_MAGIC: &[u8] = b"AutoCAD Binary DXF\r\n\x1a\0";
const BIN_MAGIC_OLD: &[u8] = b"AutoCAD Binary DXF\n\x1a\0";

fn contrast(a: [u8; 3], b: [u8; 3]) -> f64 {
    let lum = |rgb: [u8; 3]| -> f64 {
        let lin = |c: u8| {
            let v = f64::from(c) / 255.0;
            if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        };
        0.2126 * lin(rgb[0]) + 0.7152 * lin(rgb[1]) + 0.0722 * lin(rgb[2])
    };
    let (la, lb) = (lum(a), lum(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

fn bin_group(out: &mut Vec<u8>, wide: bool, code: i32, val: BinVal<'_>) {
    if wide {
        out.extend_from_slice(&(code as i16).to_le_bytes());
    } else {
        out.push(code as u8);
    }
    match val {
        BinVal::Str(s) => {
            out.extend_from_slice(s.as_bytes());
            out.push(0);
        }
        BinVal::F64(v) => out.extend_from_slice(&v.to_le_bytes()),
        BinVal::I16(v) => out.extend_from_slice(&v.to_le_bytes()),
        BinVal::I32(v) => out.extend_from_slice(&v.to_le_bytes()),
        BinVal::I64(v) => out.extend_from_slice(&v.to_le_bytes()),
        BinVal::Bool(v) => out.push(u8::from(v)),
        BinVal::Bytes(b) => {
            out.push(b.len() as u8);
            out.extend_from_slice(b);
        }
    }
}

enum BinVal<'a> {
    Str(&'a str),
    F64(f64),
    I16(i16),
    I32(i32),
    I64(i64),
    Bool(bool),
    Bytes(&'a [u8]),
}

fn binary_line(wide: bool) -> Vec<u8> {
    let mut out = if wide { BIN_MAGIC.to_vec() } else { BIN_MAGIC_OLD.to_vec() };
    bin_group(&mut out, wide, 0, BinVal::Str("SECTION"));
    bin_group(&mut out, wide, 2, BinVal::Str("ENTITIES"));
    bin_group(&mut out, wide, 0, BinVal::Str("LINE"));
    bin_group(&mut out, wide, 8, BinVal::Str("0"));
    bin_group(&mut out, wide, 10, BinVal::F64(0.0));
    bin_group(&mut out, wide, 20, BinVal::F64(0.0));
    bin_group(&mut out, wide, 11, BinVal::F64(4.0));
    bin_group(&mut out, wide, 21, BinVal::F64(2.0));
    bin_group(&mut out, wide, 0, BinVal::Str("ENDSEC"));
    bin_group(&mut out, wide, 0, BinVal::Str("EOF"));
    out
}

#[test]
fn colors_resolution_polarity_and_contrast() {
    assert_eq!(ACI_RGB[1], [255, 0, 0]);
    assert_eq!(ACI_RGB[2], [255, 255, 0]);
    assert_eq!(ACI_RGB[7], [255, 255, 255]);
    assert_eq!(ACI_RGB[9], [192, 192, 192]);
    assert_eq!(ACI_RGB[10], [255, 0, 0]);
    assert_eq!(ACI_RGB[11], [255, 127, 127]);
    assert_eq!(ACI_RGB[20], [255, 63, 0]);
    assert_eq!(ACI_RGB[23], [165, 103, 82]);
    assert_eq!(ACI_RGB[250], [51, 51, 51]);
    assert_eq!(ACI_RGB[255], [255, 255, 255]);
    assert_eq!(ink_rgb(Ink::Aci7, CanvasStyle::DarkCad), [0xEA, 0xEC, 0xEF]);
    assert_eq!(ink_rgb(Ink::Aci7, CanvasStyle::LightPaper), [0x1B, 0x1E, 0x24]);
    assert_eq!(resolve_entity(CadColor::TrueColor(0x112233), Ink::Aci(1), Some(Ink::Aci(2))), Ink::TrueColor(0x112233));
    assert_eq!(resolve_entity(CadColor::Aci(3), Ink::Aci(1), None), Ink::Aci(3));
    assert_eq!(resolve_entity(CadColor::ByLayer, Ink::Aci(4), Some(Ink::Aci(2))), Ink::Aci(4));
    assert_eq!(resolve_entity(CadColor::ByBlock, Ink::Aci(1), Some(Ink::Aci(2))), Ink::Aci(2));
    assert_eq!(resolve_entity(CadColor::ByBlock, Ink::Aci(1), None), Ink::Aci7);
    for style in [CanvasStyle::DarkCad, CanvasStyle::LightPaper] {
        let bg = canvas_rgb(style);
        for i in 1..=255u8 {
            assert!(contrast(ink_rgb(Ink::Aci(i), style), bg) >= 4.5);
        }
        for rgb in [[0u8, 0, 0], [1, 2, 3], [255, 255, 255], [10, 200, 30], [40, 40, 90]] {
            let v = (u32::from(rgb[0]) << 16) | (u32::from(rgb[1]) << 8) | u32::from(rgb[2]);
            assert!(contrast(ink_rgb(Ink::TrueColor(v), style), bg) >= 4.5);
        }
    }
    let tables = e("LAYER", "2\nL\n62\n3\n420\n11189196\n");
    let body = e("LINE", "8\nL\n62\n1\n420\n1122867\n10\n0\n20\n0\n11\n4\n21\n0\n");
    let prims = parse_prims(&doc(&tables, "", &body));
    assert!(matches!(&prims[0], Primitive::Segment { ink: Ink::TrueColor(0x112233), .. }));
    let body = e("LINE", "8\nL\n10\n0\n20\n0\n11\n4\n21\n0\n");
    let prims = parse_prims(&doc(&tables, "", &body));
    assert!(matches!(&prims[0], Primitive::Segment { ink: Ink::TrueColor(0xAABBCC), .. }));
    let blocks = e("BLOCK", "8\n0\n2\nB\n10\n0\n20\n0\n")
        + &e("LINE", "8\n0\n62\n0\n10\n0\n20\n0\n11\n1\n21\n0\n") + &e("ENDBLK", "");
    let body = e("INSERT", "8\n0\n2\nB\n62\n5\n10\n0\n20\n0\n");
    let prims = parse_prims(&doc("", &blocks, &body));
    assert!(matches!(&prims[0], Primitive::Segment { ink: Ink::Aci(5), .. }));
    let red = doc("", "", &e("LINE", "8\n0\n420\n255\n10\n0\n20\n0\n11\n4\n21\n0\n"));
    let rgba = render_canvas(&red, 32, 32, CanvasStyle::DarkCad, ChannelOrder::Rgba).unwrap();
    let bgra = render_canvas(&red, 32, 32, CanvasStyle::DarkCad, ChannelOrder::Bgra).unwrap();
    assert_eq!(rgba.pixels.len(), 32 * 32 * 4);
    let mut saw = false;
    for (a, b) in rgba.pixels.as_chunks::<4>().0.iter().zip(bgra.pixels.as_chunks::<4>().0.iter()) {
        assert_eq!(a[0], b[2]);
        assert_eq!(a[2], b[0]);
        assert_eq!(a[3], 255);
        if a[0] != canvas_rgb(CanvasStyle::DarkCad)[0] || a[1] != canvas_rgb(CanvasStyle::DarkCad)[1] {
            saw = true;
        }
    }
    assert!(saw);
    let light = render_canvas(&ascii(&e("LINE", "8\n0\n10\n0\n20\n0\n11\n4\n21\n4\n")), 32, 32, CanvasStyle::LightPaper, ChannelOrder::Rgba).unwrap();
    assert!(non_bg(&light, CanvasStyle::LightPaper) > 0);
    assert!(light.pixels.as_chunks::<4>().0.iter().filter(|p| p[0] < 80).count() > 10);
}

#[test]
fn binary_dxf_tokenizer_and_render() {
    for wide in [true, false] {
        let bytes = binary_line(wide);
        assert_eq!(header_aspect(&bytes), Some((1000, 750)));
        let r = render_thumbnail(&bytes, 64).unwrap();
        assert!(non_bg(&r, CanvasStyle::DarkCad) > 0);
    }
    let mut typed = BIN_MAGIC.to_vec();
    bin_group(&mut typed, true, 60, BinVal::I16(-7));
    bin_group(&mut typed, true, 90, BinVal::I32(123456));
    bin_group(&mut typed, true, 160, BinVal::I64(-5));
    bin_group(&mut typed, true, 290, BinVal::Bool(true));
    bin_group(&mut typed, true, 310, BinVal::Bytes(&[1, 2, 3]));
    bin_group(&mut typed, true, 10, BinVal::F64(1.5));
    bin_group(&mut typed, true, 0, BinVal::Str("X"));
    let mut ps = PairStream::new(&typed).unwrap();
    let p = ps.next_pair().unwrap().unwrap();
    assert_eq!((p.code, p.val.as_i64()), (60, Some(-7)));
    let p = ps.next_pair().unwrap().unwrap();
    assert_eq!((p.code, p.val.as_i64()), (90, Some(123456)));
    let p = ps.next_pair().unwrap().unwrap();
    assert_eq!((p.code, p.val.as_i64()), (160, Some(-5)));
    let p = ps.next_pair().unwrap().unwrap();
    assert_eq!((p.code, p.val.as_i64()), (290, Some(1)));
    let p = ps.next_pair().unwrap().unwrap();
    assert_eq!(p.code, 310);
    match p.val {
        Val::Bytes(b) => assert_eq!(b, [1u8, 2, 3].as_slice()),
        _ => panic!("expected bytes"),
    }
    let p = ps.next_pair().unwrap().unwrap();
    assert_eq!((p.code, p.val.as_f64()), (10, Some(1.5)));
    let p = ps.next_pair().unwrap().unwrap();
    assert_eq!((p.code, p.as_str()), (0, Some("X")));
    assert!(ps.next_pair().unwrap().is_none());
    let mut truncated = BIN_MAGIC.to_vec();
    truncated.extend_from_slice(&(10i16).to_le_bytes());
    truncated.push(1);
    let mut ps = PairStream::new(&truncated).unwrap();
    assert_eq!(ps.next_pair().unwrap_err(), DxfError::Malformed);
}

#[test]
fn malformed_oversized_and_bomb_rejection() {
    assert_eq!(render_thumbnail(b"nope\n", 64).unwrap_err(), DxfError::NotDxf);
    assert_eq!(render_thumbnail(b"", 64).unwrap_err(), DxfError::NotDxf);
    let malformed = b"0\nSECTION\n2\nENTITIES\n0\nLINE\n10\n";
    assert_eq!(render_thumbnail(malformed, 64).unwrap_err(), DxfError::Malformed);
    let empty = ascii("");
    assert_eq!(render_thumbnail(&empty, 64).unwrap_err(), DxfError::Empty);
    let huge = vec![b'0'; MAX_INPUT_BYTES + 1];
    assert_eq!(render_thumbnail(&huge, 64).unwrap_err(), DxfError::TooLarge);
    let one = ascii(&e("LINE", "8\n0\n10\n0\n20\n0\n11\n1\n21\n0\n"));
    assert_eq!(render_canvas(&one, MAX_RASTER_EDGE, MAX_RASTER_EDGE, CanvasStyle::DarkCad, ChannelOrder::Rgba).unwrap_err(), DxfError::LimitExceeded);
    let clamped = render_canvas(&one, 0, 0, CanvasStyle::DarkCad, ChannelOrder::Rgba).unwrap();
    assert_eq!((clamped.width, clamped.height), (1, 1));
    let mut body = e("SPLINE", "8\n0\n71\n3\n");
    for _ in 0..=MAX_SPLINE_KNOTS {
        body.push_str("40\n1\n");
    }
    assert_eq!(render_thumbnail(&ascii(&body), 64).unwrap_err(), DxfError::LimitExceeded);
}

#[test]
fn narrow_binary_dxf_extended_xdata_renders_like_ascii() {
    let mut bytes = binary_line(false);
    let end = bytes.len() - b"\0ENDSEC\0\0EOF\0".len();
    assert_eq!(&bytes[end..], b"\0ENDSEC\0\0EOF\0");
    drop(bytes.splice(end..end, *b"\xff\xe9\x03APP\0\xff\x2e\x04\0\0"));

    let expected = render_thumbnail(&ascii(&e("LINE", "10\n0\n20\n0\n11\n4\n21\n2\n")), 64).unwrap();
    let actual = render_thumbnail(&bytes, 64).unwrap();
    assert_eq!((actual.width, actual.height), (expected.width, expected.height));
    assert_eq!(actual.pixels, expected.pixels);

    bytes.truncate(end + 2);
    assert_eq!(render_thumbnail(&bytes, 64).unwrap_err(), DxfError::Malformed);
}
