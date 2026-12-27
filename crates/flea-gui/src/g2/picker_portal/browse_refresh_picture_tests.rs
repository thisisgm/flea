use super::{decoded_tile, draw, grid_with_thumbnail, Line, TestAppContext};

#[gpui::test]
fn r6_grid_thumbnail_stays_drawn_through_refresh_and_releases_on_navigation(
    cx: &mut TestAppContext,
) {
    let (mut f, mut rows) = grid_with_thumbnail(cx);
    let decoded = decoded_tile(&mut f, 0);
    f.listing
        .say(Line::Reply(r#"{"t":"changed","path":"/d"}"#.into()));
    f.cx.run_until_parked();
    draw(&mut f);
    assert_eq!(f.read(|picker| picker.listing.state), "loading");
    assert_eq!(
        decoded_tile(&mut f, 0),
        decoded,
        "the old tile is still drawn"
    );

    rows.insert(0, rows[0].replace("photo-0.png", "added.png"));
    f.listing.say(Line::Reply(
        r#"{"t":"listed","path":"/d","n":129,"listing":2,"w":true}"#.into(),
    ));
    f.listing.say(Line::Reply(format!(
        r#"{{"t":"rows","start":0,"listing":2,"rows":[{}]}}"#,
        rows.join(",")
    )));
    f.listing.say(Line::Reply(
        r#"{"t":"located","directory":"/d","path":"/d/photo-0.png","index":1,"listing":2}"#.into(),
    ));
    f.cx.run_until_parked();
    draw(&mut f);
    assert_eq!(f.read(|picker| picker.listing.state), "ready");
    assert_eq!(
        decoded_tile(&mut f, 1),
        decoded,
        "the picture follows its row"
    );

    f.update(|picker, cx| picker.open_folder("/next", cx));
    draw(&mut f);
    assert_eq!(decoded_tile(&mut f, 1), None);
    f.listing.say(Line::Reply(
        r#"{"t":"listed","path":"/next","n":1,"listing":3,"w":true}"#.into(),
    ));
    f.listing.say(Line::Reply(format!(
        r#"{{"t":"rows","start":0,"listing":3,"rows":[{}]}}"#,
        rows[1]
    )));
    f.cx.run_until_parked();
    draw(&mut f);
    assert_eq!(f.read(|picker| picker.listing.state), "ready");
    assert_eq!(
        decoded_tile(&mut f, 0),
        None,
        "the next folder owns its pictures"
    );
}
