use super::{
    frame::Command,
    picture::{decode_size, whole_pixels},
};
#[test]
fn preview_quality_video_decodes_even_sizes_inside_its_slot() {
    // The inner slot of a 738 and a 902 wide card, one of them odd high, at 1x, 1.5x and 2x.
    for slot in [
        (736, 463),
        (1104, 694),
        (1472, 926),
        (900, 547),
        (1800, 1094),
    ] {
        for clip in [
            (1920, 1080),
            (3840, 2160),
            (4096, 1716),
            (1999, 1333),
            (1081, 1921),
        ] {
            let got = decode_size(clip.0, clip.1, slot.0, slot.1);
            assert!(
                got.0.is_multiple_of(2) && got.1.is_multiple_of(2),
                "{clip:?} {slot:?} {got:?}"
            );
            assert!(
                got.0 <= slot.0 && got.1 <= slot.1,
                "{clip:?} {slot:?} {got:?}"
            );
            assert_eq!(
                decode_size(got.0, got.1, slot.0, slot.1),
                got,
                "a decoded frame is its own target"
            );
            let (x, y) = whole_pixels(got, slot).expect("a fitted frame paints unscaled");
            assert!(x + got.0 <= slot.0 && y + got.1 <= slot.1);
        }
    }
    assert_eq!(decode_size(1920, 1080, 736, 463), (736, 414));
    assert_eq!(decode_size(1920, 1080, 1472, 926), (1472, 828));
}
#[test]
fn preview_quality_video_smaller_than_its_slot_keeps_its_own_size_and_scales() {
    for (clip, own) in [((320, 240), (320, 240)), ((427, 239), (428, 240))] {
        for slot in [(736, 463), (1472, 926)] {
            assert_eq!(decode_size(clip.0, clip.1, slot.0, slot.1), own);
            assert_eq!(whole_pixels(own, slot), None);
        }
    }
    assert_eq!(
        decode_size(735, 400, 735, 463),
        (734, 398),
        "rounding up would pass an odd slot"
    );
    assert_eq!(whole_pixels((738, 414), (736, 463)), None);
}
#[test]
fn preview_quality_video_resize_command_is_bounded_and_round_trips() {
    assert_eq!(
        Command::parse("resize 1128 684").map(|command| command.render()),
        Some("resize 1128 684".into())
    );
    for bad in [
        "resize 0 10",
        "resize 10 0",
        "resize 9999999 2",
        "resize 2 9999999",
        "resize -1 4",
        "resize 2 3 trailing",
    ] {
        assert!(Command::parse(bad).is_none(), "{bad}");
    }
}
