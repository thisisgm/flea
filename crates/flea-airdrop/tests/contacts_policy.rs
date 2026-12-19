use std::collections::BTreeSet;

use flea_airdrop::identity::{is_contact, Record};

#[test]
fn signature_account_and_contact_match_are_all_required() {
    let contact = "a".repeat(64);
    let known = BTreeSet::from([contact.clone()]);
    let valid = Record {
        account: "12345".into(),
        hashes: BTreeSet::from([contact]),
    };
    assert!(is_contact(Some(&valid), Some("12345"), &known));
    assert!(!is_contact(None, Some("12345"), &known));
    assert!(!is_contact(Some(&valid), None, &known));
    assert!(!is_contact(Some(&valid), Some("54321"), &known));
    assert!(!is_contact(
        Some(&valid),
        Some("12345"),
        &BTreeSet::from(["b".repeat(64)])
    ));
}

#[tokio::test]
async fn malformed_record_is_rejected_before_contacts_check() {
    use flea_airdrop::identity::apple;
    assert!(apple::verify(b"unsigned validation record").await.is_err());
}
