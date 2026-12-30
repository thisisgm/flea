use super::*;
use gpui::MouseButton;

const ENABLED: &str = r#"{"places":{"showNetwork":true,"nearbyHosts":false}}"#;
const DISABLED: &str = r#"{"places":{"showNetwork":false}}"#;

fn answer_empty(recorder: &Recorder, cx: &mut VisualTestContext) {
    let listings = recorder.listings();
    assert_eq!(listings.len(), 1, "the rail lists shares once");
    recorder.answer(listings[0], "");
    frame(cx);
}

#[gpui::test]
fn issue_529_empty_network_plus_opens_the_add_card(cx: &mut TestAppContext) {
    let recorder = Rc::new(Recorder::default());
    let (shell, mut cx) = open(ENABLED, recorder.clone(), cx);
    answer_empty(&recorder, &mut cx);
    assert!(!listing_running(&shell, &mut cx));
    assert!(network_section(&shell, &mut cx)
        .expect("a settled empty NETWORK section")
        .rows
        .is_empty());
    let (add, card) = cx.update(|_, cx| {
        let join = shell.read(cx).rail.as_ref().unwrap();
        let laid = join.places.read(cx).laid.borrow();
        let add = laid
            .headers
            .iter()
            .find(|header| header.text == "NETWORK")
            .expect("NETWORK is painted")
            .add
            .expect("the painted heading has an add button");
        (add, join.network.as_ref().unwrap().card.clone())
    });
    assert!(!card.read_with(&cx, |card, _| card.model.opened));
    let hit = crate::g2::rail_places::rows::add_hit(add);
    let click = |x, cx: &mut VisualTestContext| {
        let at = point(px(x), px(hit.y + hit.height / 2.));
        cx.simulate_mouse_move(at, None, Modifiers::none());
        cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
        frame(cx);
    };
    click(hit.x + hit.width, &mut cx);
    assert!(!card.read_with(&cx, |card, _| card.model.opened));
    click(hit.x, &mut cx);
    assert!(card.read_with(&cx, |card, _| card.model.opened));
}

#[gpui::test]
fn issue_529_network_off_hides_the_header_and_add_button(cx: &mut TestAppContext) {
    let recorder = Rc::new(Recorder::default());
    let (shell, mut cx) = open(DISABLED, recorder, cx);
    let assert_hidden = |cx: &mut VisualTestContext| {
        assert!(network_section(&shell, cx).is_none());
        shell.read_with(cx, |shell, cx| {
            let laid = shell.rail.as_ref().unwrap().places.read(cx).laid.borrow();
            assert!(laid.painted);
            assert!(laid
                .headers
                .iter()
                .all(|header| header.text != "NETWORK" && header.add.is_none()));
        });
    };
    let apply_state = |state, cx: &mut VisualTestContext| {
        shell.update(cx, |shell, cx| {
            shell.rail_state(&jsondoc::parse(state).unwrap(), cx);
        });
        frame(cx);
    };
    assert_hidden(&mut cx);
    apply_state(ENABLED, &mut cx);
    shell.read_with(&cx, |shell, cx| {
        let laid = shell.rail.as_ref().unwrap().places.read(cx).laid.borrow();
        assert!(laid.painted);
        assert!(laid
            .headers
            .iter()
            .any(|header| header.text == "NETWORK" && header.add.is_some()));
    });
    apply_state(DISABLED, &mut cx);
    assert_hidden(&mut cx);
}

#[gpui::test]
fn issue_529_cursor_crosses_empty_network_in_both_directions(cx: &mut TestAppContext) {
    let recorder = Rc::new(Recorder {
        blocks: r#"{"blockdevices":[{"name":"sda1","path":"/dev/sda1","type":"part","label":"Archive","mountpoints":["/media/archive"],"fstype":"ext4","rm":true}]}"#,
        ..Recorder::default()
    });
    let (shell, mut cx) = open(ENABLED, recorder.clone(), cx);
    answer_empty(&recorder, &mut cx);
    let producer = shell.read_with(&cx, |shell, _| shell.rail.as_ref().unwrap().places.clone());
    let (trash, device, header_height, content_height) = producer.read_with(&cx, |producer, _| {
        let entries = producer.entries();
        let trash = entries
            .iter()
            .position(|row| row.kind == Kind::Trash)
            .unwrap();
        let device = entries
            .iter()
            .position(|row| row.group == Group::Device)
            .unwrap();
        assert_eq!(device, trash + 1);
        let laid = producer.laid.borrow();
        let network = laid
            .headers
            .iter()
            .find(|header| header.text == "NETWORK")
            .unwrap();
        let devices = laid
            .headers
            .iter()
            .find(|header| header.text == "DEVICES")
            .unwrap();
        assert_eq!(network.rect.y + network.rect.height, devices.rect.y);
        assert!(laid.row(device).unwrap().rect.y > devices.rect.y);
        assert_eq!(producer.model.borrow().scroll, 0.);
        (trash, device, network.rect.height, laid.content_height)
    });
    shell.update(&mut cx, |shell, cx| shell.rail_focus(true, cx));
    producer.update(&mut cx, |producer, cx| producer.set_cursor(trash, cx));
    frame(&mut cx);
    cx.simulate_keystrokes("down");
    assert_eq!(
        producer.read_with(&cx, |producer, _| producer.cursor()),
        Some(device)
    );
    cx.simulate_keystrokes("up");
    assert_eq!(
        producer.read_with(&cx, |producer, _| producer.cursor()),
        Some(trash)
    );
    shell.update(&mut cx, |shell, cx| {
        shell.rail_state(&jsondoc::parse(DISABLED).unwrap(), cx);
    });
    frame(&mut cx);
    producer.read_with(&cx, |producer, _| {
        let laid = producer.laid.borrow();
        assert_eq!(laid.content_height + header_height, content_height);
        assert!(laid.headers.iter().all(|header| header.add.is_none()));
        assert_eq!(producer.cursor(), Some(trash));
    });
}

#[gpui::test]
fn issue_529_reveal_draws_the_same_empty_network_as_docked(cx: &mut TestAppContext) {
    let docked = docked_headings("", cx);
    let recorder = Rc::new(Recorder::default());
    let (shell, mut cx) = open(r#"{"places":{"autoHide":true}}"#, recorder.clone(), cx);
    assert!(recorder.listings().is_empty());
    reveal(&mut cx);
    assert!(polling(&shell, &mut cx));
    answer_empty(&recorder, &mut cx);
    assert!(!listing_running(&shell, &mut cx));
    assert!(network_section(&shell, &mut cx).unwrap().rows.is_empty());
    assert_eq!(headings(&shell, &mut cx), docked);
}
