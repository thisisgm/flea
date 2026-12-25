use super::*;
use std::path::Path;

#[test]
fn split_keeps_one_batch_at_exact_limit_and_splits_in_order_just_over() {
    let items = [
        Path::new("/a/001.txt"),
        Path::new("/a/002.txt"),
        Path::new("/a/003.txt"),
        Path::new("/a/004.txt"),
    ];
    let exact = raw_arg_bytes(b"/a/001.txt") * 4;
    let one = split_in(exact, &items, |p| p.as_os_str().as_bytes().len()).unwrap();
    assert_eq!(one.len(), 1);
    assert_eq!(one[0], &items);

    let split = split_in(exact - 1, &items, |p| p.as_os_str().as_bytes().len()).unwrap();
    assert_eq!(split.len(), 2);
    assert_eq!(split[0], &items[..3]);
    assert_eq!(split[1], &items[3..]);
    assert_eq!(split.concat(), items);
}

#[test]
fn uri_mode_accounts_for_scheme_and_percent_encoding() {
    let spaced = Path::new("/tmp/a b.txt");
    // "file://" (7) + "/tmp/a%20b.txt" (14) = 21 bytes.
    assert_eq!(uri_encoded_len(spaced.as_os_str().as_bytes()), 21);
    let raw_cost = raw_arg_bytes(spaced.as_os_str().as_bytes());
    let pair = [spaced, spaced];
    assert_eq!(
        split_in(raw_cost * 2, &pair, |p| p.as_os_str().as_bytes().len())
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        split_in(raw_cost * 2, &pair, |p| uri_encoded_len(
            p.as_os_str().as_bytes()
        ))
        .unwrap()
        .len(),
        2
    );
}

#[test]
fn oversized_single_item_is_refused_in_both_fits_and_split() {
    let one = Path::new("/a/file.txt");
    let cost = raw_arg_bytes(b"/a/file.txt");
    assert_eq!(
        split_in(cost - 1, &[one], |p| p.as_os_str().as_bytes().len()),
        None
    );
    assert!(!fits_raw_in(cost - 1, [b"/a/file.txt".as_slice()]));

    let huge = vec![b'x'; MAX_SINGLE_ARG_BYTES];
    assert!(!fits_raw_in(usize::MAX, [huge.as_slice()]));
    assert_eq!(split_in(usize::MAX, &[huge.as_slice()], |b| b.len()), None);
}

#[test]
fn fits_raw_distinguishes_exact_limit_and_one_byte_over() {
    let items: [&[u8]; 3] = [b"/p/one", b"/p/two", b"/p/six"];
    let total: usize = items.iter().map(|b| raw_arg_bytes(b)).sum();
    assert!(fits_raw_in(total, items));
    assert!(!fits_raw_in(total - 1, items));
    assert!(fits_raw_in(0, std::iter::empty::<&[u8]>()));
    assert_eq!(
        split_in(0, &[] as &[&Path], |p| p.as_os_str().as_bytes().len())
            .unwrap()
            .len(),
        0
    );
}
