use super::*;

#[gpui::test]
fn media_plays_and_p_m_and_the_arrows_reach_the_player(cx: &mut TestAppContext) {
    let (shell, mut cx, _requests, script) = mounted(cx);
    open_kind(&shell, &mut cx, "song.ogg");
    assert_eq!(script.starts.borrow().len(), 1, "Quick Look starts playing");
    assert!(script.starts.borrow()[0].autoplay);
    assert_eq!(context(&shell, &mut cx), Context::Media);
    for event in [
        Event::Loaded {
            video: false,
            duration_ms: 20_000,
        },
        Event::Playing,
        Event::Position(10_000),
    ] {
        assert!(script.feeds.borrow()[0].event(event));
    }
    draw(&mut cx);
    // EY-447: previewState is the player's word, as PreviewMedia.status, never the kind.
    assert_eq!(read(&shell, &mut cx, "previewState", &[]), "playing");
    let muted = shell.read_with(&cx, |_, cx| {
        crate::g2::media_preview::sound::MediaSound::get(cx).muted
    });
    for (key, command) in [
        ("p", Command::Pause),
        ("m", Command::Mute(!muted)),
        ("right", Command::Seek(15_000)),
        ("left", Command::Seek(10_000)),
    ] {
        script.commands.borrow_mut().clear();
        cx.simulate_keystrokes(key);
        draw(&mut cx);
        assert_eq!(
            read(&shell, &mut cx, "previewOpen", &[]),
            "true",
            "{key} keeps the card open"
        );
        assert!(
            script.commands.borrow().contains(&command),
            "{key} sends {command:?}, got {:?}",
            script.commands.borrow()
        );
    }
    cx.simulate_keystrokes("space");
    draw(&mut cx);
    assert_eq!(
        read(&shell, &mut cx, "previewOpen", &[]),
        "false",
        "Space closes the player"
    );
    close(&shell, &mut cx);
}
