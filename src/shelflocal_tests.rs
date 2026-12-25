use super::*;

#[test]
fn localsend_send_keeps_the_address_the_name_and_every_path() {
    let rest: Vec<String> = ["192.0.2.7", "Twin", "/d/one.txt", "/d/two.txt"].map(String::from).to_vec();
    let (address, name, paths) = parse_send(&rest).unwrap();
    assert_eq!((address, name), ("192.0.2.7", "Twin"));
    assert_eq!(paths, ["/d/one.txt", "/d/two.txt"]);
    assert!(parse_send(&[]).is_err());
    assert!(parse_send(&rest[..2]).is_err(), "a device with nothing to send is refused");
    for blank in 0..2 {
        let mut asked = rest.clone();
        asked[blank].clear();
        assert!(parse_send(&asked).is_err(), "a device with no address or no name is refused");
    }
}
