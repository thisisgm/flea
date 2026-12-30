use super::*;
use std::time::Instant;

#[test]
fn loop4_r7_tui_hidden_paste_question_rejects_replace_until_painted() {
    let theme = Theme::from_text("");
    let map = Map::load();
    let now = Instant::now();
    for cancel_while_hidden in [true, false] {
        let (mut w, reader) = echo_wire();
        let mut m = frame_tests::model();
        m.track_paint();
        m.path = "/fx/v/work/Docs".into();
        m.clipboard = vec!["/fx/v/work/notes.txt".into()];
        m.resize_body(render::body_height(24));
        m.columns = 80;

        let mut screen = render::Screen::new();
        let mut out = Vec::new();
        screen
            .draw_to(
                &m,
                &theme,
                &map,
                render::TerminalSize {
                    columns: 80,
                    lines: 24,
                },
                Duration::ZERO,
                now,
                &mut out,
            )
            .unwrap();
        m.note_painted_surface(screen.drawn_surface());

        // Start paste while visible.
        press(&mut m, &mut w, Key::character('p', ""));
        let sent = drain(&mut w);
        let asked = requests(&sent, "collisions");
        assert_eq!(asked.len(), 1);
        let id = count(asked[0], "id");

        // Shrink to 80x4 before the one-name collisions reply lands.
        m.resize_body(render::body_height(4));
        m.columns = 80;
        event(
            &mut m,
            &mut w,
            &format!(
                r#"{{"t":"collisions","id":{id},"total":1,"names":[{{"n":"notes.txt","d":false,"i":"text-plain"}}],"mergeable":false}}"#
            ),
        );
        drain(&mut w);

        // Draw only the 80x4 resize notice (Hidden).
        out.clear();
        screen
            .draw_to(
                &m,
                &theme,
                &map,
                render::TerminalSize {
                    columns: 80,
                    lines: 4,
                },
                Duration::ZERO,
                now,
                &mut out,
            )
            .unwrap();
        m.note_painted_surface(screen.drawn_surface());

        // Press r while unseen: zero transfer with collide=replace.
        press(&mut m, &mut w, Key::character('r', ""));
        assert!(
            requests(&drain(&mut w), "transfer").is_empty(),
            "unseen paste collision prompt on 80x4 notice must not send replace transfer"
        );
        assert!(m.prompts.question.is_some());

        if cancel_while_hidden {
            press(&mut m, &mut w, Key::named("Escape", ""));
            assert!(requests(&drain(&mut w), "transfer").is_empty());
            assert!(m.prompts.question.is_none());
        } else {
            // Resize back to 80x24, paint the question, and confirm Replace normally.
            m.resize_body(render::body_height(24));
            m.columns = 80;
            out.clear();
            screen
                .draw_to(
                    &m,
                    &theme,
                    &map,
                    render::TerminalSize {
                        columns: 80,
                        lines: 24,
                    },
                    Duration::ZERO,
                    now,
                    &mut out,
                )
                .unwrap();
            let painted = String::from_utf8(out).unwrap();
            assert!(painted.contains("notes.txt"));
            m.note_painted_surface(screen.drawn_surface());

            press(&mut m, &mut w, Key::character('r', ""));
            let sent = drain(&mut w);
            let transfers = requests(&sent, "transfer");
            assert_eq!(transfers.len(), 1);
            assert_eq!(
                (
                    text(transfers[0], "collide"),
                    count(transfers[0], "collideId"),
                    text(transfers[0], "op"),
                ),
                ("replace", id, "copy")
            );
            assert!(m.prompts.question.is_none());
        }
        finish(w, reader);
    }
}
