use super::*;
use crate::g2::send_share::seams::Wire;

// Radio up and a menu open: the browse it started, at time zero.
fn browsing() -> (AirDrop, u64) {
    let i18n = english();
    let mut air = window(None);
    opened(&mut air, 0);
    let radio = start(&on(&mut air, &i18n), Proc::Radio).unwrap();
    let acts = air.line(Proc::Radio, radio, UP, 0, &i18n);
    (air, start(&acts, Proc::Browse).unwrap())
}

#[test]
fn a_browse_that_exits_0_before_its_seconds_waits_for_the_next_menu_open_a_gap_on() {
    let i18n = english();
    let (mut air, browse) = browsing();
    assert!(
        air.ended(Proc::Browse, browse, 0, 5, &i18n).is_empty(),
        "no restart"
    );
    air.menu_closed();
    assert!(
        start(&opened(&mut air, 5 + BROWSE_GAP_MS - 1), Proc::Browse).is_none(),
        "a menu opened at once does not start another"
    );
    air.menu_closed();
    assert!(start(&opened(&mut air, 5 + BROWSE_GAP_MS), Proc::Browse).is_some());
}

#[test]
fn a_browse_that_ran_its_whole_seconds_listens_again_at_once() {
    let i18n = english();
    let (mut air, browse) = browsing();
    let whole = cli::BROWSE_SECS * 1_000;
    assert!(start(
        &air.ended(Proc::Browse, browse, 0, whole, &i18n),
        Proc::Browse
    )
    .is_some());
}

#[test]
fn the_palette_listens_once_and_keeps_the_devices_it_found() {
    let i18n = english();
    let (mut air, browse) = browsing();
    air.listen_once();
    air.line(Proc::Browse, browse, CHOSEN, 0, &i18n);
    let whole = cli::BROWSE_SECS * 1_000;
    assert!(
        air.ended(Proc::Browse, browse, 0, whole, &i18n).is_empty(),
        "an open palette starts no second listen"
    );
    assert_eq!(air.devices().len(), 1);
    air.menu_closed();
    assert!(
        start(&opened(&mut air, whole), Proc::Browse).is_some(),
        "the next menu listens again"
    );
}

#[test]
fn a_palette_beside_another_windows_radio_browses_once_under_the_watch() {
    let dir = machine_dir("palette-watch");
    let i18n = english();
    let (mut owner, mut reader) = (window(Some(&dir)), window(Some(&dir)));
    let radio = start(&on(&mut owner, &i18n), Proc::Radio).unwrap();
    owner.line(Proc::Radio, radio, UP, 0, &i18n);
    let browse = start(&opened(&mut reader, 0), Proc::Browse).expect("the reader browses");
    reader.listen_once();
    let whole = cli::BROWSE_SECS * 1_000;
    assert!(reader
        .ended(Proc::Browse, browse, 0, whole, &i18n)
        .is_empty());
    for second in 1..=3 {
        let look = seen(&reader);
        let (acts, watching) = reader.tick(whole + second * 1_000, &i18n, &look);
        assert!(watching, "the reader still follows the owner");
        assert!(
            start(&acts, Proc::Browse).is_none(),
            "the open palette starts a second browse: {acts:?}"
        );
    }
    reader.menu_closed();
    assert!(
        start(&opened(&mut reader, whole + 4_000), Proc::Browse).is_some(),
        "the next menu listens again"
    );
}

#[derive(Default)]
struct Wired(std::cell::RefCell<Vec<String>>);
impl Wire for Wired {
    fn send(&self, line: String) -> bool {
        self.0.borrow_mut().push(line);
        true
    }
}

// Two phones named alike, as cli 0.4.3 browsed them in the emulated F1 run: each row's link-local encodes its own MAC.
const CHOSEN: &str =
    r#"{"event":"peer","id":"86:08:04:8a:2b:f4","name":"Jane's iPhone","phone":true}"#;
const TWIN: &str =
    r#"{"event":"peer","id":"86:08:04:8a:2b:f5","name":"Jane's iPhone","phone":true}"#;

#[test]
fn two_phones_with_one_name_are_listed_by_their_awdl_address_and_the_chosen_one_is_sent_to() {
    let i18n = english();
    let (mut air, browse) = browsing();
    for row in [CHOSEN, TWIN] {
        air.line(Proc::Browse, browse, row, 0, &i18n);
    }
    let ids: Vec<_> = air.devices().into_iter().map(|(p, _)| p.id).collect();
    assert_eq!(ids, ["86:08:04:8a:2b:f4", "86:08:04:8a:2b:f5"]);
    let wire = Wired::default();
    air.send(
        &wire,
        "86:08:04:8a:2b:f4",
        &["/a/b.png".to_string()],
        41,
        &i18n,
    );
    assert_eq!(
        wire.0.borrow().as_slice(),
        [
            r#"{"c":"airdrop","op":"send","id":1,"peer":"86:08:04:8a:2b:f4","name":"Jane's iPhone","paths":["/a/b.png"],"menuId":41}"#
        ]
    );
}

#[test]
fn one_phone_answering_by_mdns_and_by_its_awdl_row_is_listed_once() {
    let i18n = english();
    let (mut air, browse) = browsing();
    air.line(Proc::Browse, browse, CHOSEN, 0, &i18n);
    air.line(
        Proc::Browse,
        browse,
        r#"{"event":"peer","id":"86:08:04:8a:2b:f4","name":"Jane's iPhone","phone":true}"#,
        0,
        &i18n,
    );
    assert_eq!(air.devices().len(), 1);
}

// A row with no AWDL MAC has no argv that a name cannot also match, so the flyout never offers it.
#[test]
fn a_row_without_an_awdl_mac_is_not_offered() {
    let i18n = english();
    let (mut air, browse) = browsing();
    air.line(
        Proc::Browse,
        browse,
        r#"{"event":"peer","id":"5b2e00c1d9aa","name":"86:08:04:8a:2b:f4","phone":false}"#,
        0,
        &i18n,
    );
    assert!(air.devices().is_empty());
}
