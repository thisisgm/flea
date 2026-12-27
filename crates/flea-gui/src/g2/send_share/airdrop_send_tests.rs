//! Peer send requests and the backend replies the sender owns.
use super::*;

#[test]
fn a_send_goes_to_the_backend_as_a_job_and_its_answer_is_said_once() {
    let i18n = english();
    let (mut air, browse) = on_with_menu();
    air.line(
        Proc::Browse,
        browse,
        r#"{"event":"peer","id":"02:00:00:00:00:01","name":"Jane's iPhone","phone":true}"#,
        0,
        &english(),
    );
    let wire = Lines::default();
    let paths = vec!["/a/b.png".to_string()];
    assert_eq!(
        air.send(&wire, "02:00:00:00:00:01", &paths, 41, &i18n),
        [Act::Say(
            "Sending b.png to Jane's iPhone with AirDrop".into(),
            false
        )]
    );
    assert_eq!(
        wire.0.borrow()[0],
        r#"{"c":"airdrop","op":"send","id":1,"peer":"02:00:00:00:00:01","name":"Jane's iPhone","paths":["/a/b.png"],"menuId":41}"#
    );
    let declined = r#"{"t":"airdropsent","id":1,"ok":false,"code":"declined","reason":""}"#;
    assert_eq!(
        air.backend_line(declined, &i18n),
        [Act::Say("Jane's iPhone declined the files.".into(), true)]
    );
    assert!(air.backend_line(declined, &i18n).is_empty(), "said once");
    // A device that never answered this radio sends nothing.
    assert!(matches!(
        air.send(&wire, "77c2", &paths, 41, &i18n)[0],
        Act::Say(_, true)
    ));
    // A radio that is not on sends nothing, even to a device still listed.
    air.radio = Radio::Starting;
    assert!(matches!(
        air.send(&wire, "02:00:00:00:00:01", &paths, 41, &i18n)[0],
        Act::Say(_, true)
    ));
    air.radio = Radio::On;
    // A pane whose backend is gone says its menu is out of date rather than nothing.
    assert_eq!(
        air.send(&Gone, "02:00:00:00:00:01", &paths, 41, &i18n),
        [Act::Say(
            "That menu is out of date. Reopen it.".into(),
            true
        )]
    );
    assert_eq!(wire.0.borrow().len(), 1);
}

struct Gone;
impl Wire for Gone {
    fn send(&self, _line: String) -> bool {
        false
    }
}

#[test]
fn two_devices_with_one_name_are_both_listed_and_each_is_sent_to_by_its_awdl_mac() {
    let i18n = english();
    let (mut air, browse) = on_with_menu();
    air.line(
        Proc::Browse,
        browse,
        r#"{"event":"peer","id":"02:00:00:00:00:01","name":"iPhone","phone":true}"#,
        0,
        &english(),
    );
    air.line(
        Proc::Browse,
        browse,
        r#"{"event":"peer","id":"02:00:00:00:00:02","name":"iPhone","phone":true}"#,
        0,
        &english(),
    );
    let ids: Vec<_> = air.devices().into_iter().map(|(p, _)| p.id).collect();
    assert_eq!(ids, ["02:00:00:00:00:01", "02:00:00:00:00:02"]);
    let wire = Lines::default();
    air.send(
        &wire,
        "02:00:00:00:00:02",
        &["/a/b.png".to_string()],
        41,
        &i18n,
    );
    assert!(wire.0.borrow()[0].contains(r#""peer":"02:00:00:00:00:02""#));
}
