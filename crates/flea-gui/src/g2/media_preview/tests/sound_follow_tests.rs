//! Another window's preview.volume moves the shared level while this session's mute and a live press stay.
use crate::g2::media_preview::sound::MediaSound;
use gpui::TestAppContext;

#[gpui::test]
fn follow_takes_the_other_windows_level_and_keeps_mute_and_a_live_press(cx: &mut TestAppContext) {
    cx.update(|cx| {
        MediaSound::install(30, None, cx);
        let data = flea::jsondoc::parse(r#"{"preview":{"volume":70}}"#).unwrap();
        MediaSound::follow(&data, cx);
        assert_eq!(MediaSound::get(cx).volume(), 70, "the shared level follows");
        MediaSound::update(cx, |sound| sound.toggle());
        MediaSound::update(cx, |sound| sound.set_volume(45));
        MediaSound::follow(
            &flea::jsondoc::parse(r#"{"preview":{"volume":80}}"#).unwrap(),
            cx,
        );
        let sound = MediaSound::get(cx);
        assert_eq!(sound.stored, 80, "the stored level follows the file");
        assert_eq!(sound.volume(), 45, "a press under way stays drawn");
        assert!(sound.muted, "this session's mute stays");
        MediaSound::update(cx, |sound| sound.drop_press());
        assert_eq!(MediaSound::get(cx).volume(), 80);
    });
}
