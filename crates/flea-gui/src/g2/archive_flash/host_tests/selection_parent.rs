use super::*;

const ONE: &str = "/files/a/b/one.txt";
const TWO: &str = "/files/a/b/two.txt";
const RAW_ONE: &str = "/files/a/b\u{fffd}\u{0}62ff/one\u{fffd}.txt\u{0}6f6e65ff2e747874";
const RAW_TWO: &str = "/files/a/b\u{fffd}\u{0}62ff/two.txt";

fn compress_dest(requests: &mut impl FnMut() -> Option<String>) -> String {
    drain(requests)
        .into_iter()
        .map(|line| flea::jsondoc::parse(&line).unwrap())
        .find(|reply| reply.get("c").and_then(Json::as_str) == Some("archive"))
        .and_then(|reply| reply.get("dest").and_then(Json::as_str).map(str::to_owned))
        .expect("the archive request has a destination")
}

#[test]
fn immediate_compress_selection_parent() {
    let mut cx = crate::list::bench::real_cx();
    let (handle, mut requests, _) = start(&mut cx);
    let destinations: Vec<_> = [&[ONE][..], &[ONE, TWO], &[RAW_ONE], &[RAW_ONE, RAW_TWO]]
        .into_iter()
        .enumerate()
        .map(|(index, paths)| {
            assert!(choose(&mut cx, handle, 41 + index as u64, "compress", "zip", paths).get());
            compress_dest(&mut requests)
        })
        .collect();
    assert_eq!(
        destinations,
        [
            "/files/a/b/one.zip",
            "/files/a/b/b.zip",
            "/files/a/b\u{fffd}\u{0}62ff/one\u{fffd}.zip\u{0}6f6e65ff2e7a6970",
            "/files/a/b\u{fffd}\u{0}62ff/b\u{fffd}.zip\u{0}62ff2e7a6970",
        ]
    );
}

#[test]
fn password_compress_selection_parent() {
    use crate::g2::archive_flash::cards::Block;

    let mut cx = crate::list::bench::real_cx();
    let (handle, mut requests, _) = start(&mut cx);
    let results: Vec<_> = [&[ONE][..], &[ONE, TWO], &[RAW_ONE], &[RAW_ONE, RAW_TWO]]
        .into_iter()
        .enumerate()
        .map(|(index, paths)| {
            assert!(choose(
                &mut cx,
                handle,
                41 + index as u64,
                "compress",
                "compressPassword",
                paths,
            )
            .get());
            let name = edit(&mut cx, handle, |shell, _, _| {
                let body = shell
                    .operations
                    .archive
                    .compress
                    .as_ref()
                    .unwrap()
                    .card(&shell.locale.catalog)
                    .body;
                match &body[1] {
                    Block::Field(field) => field.value.clone(),
                    _ => panic!("the card should show the default archive name"),
                }
            });
            keys(&mut cx, handle, "p->pw tab tab p->pw enter");
            (name, compress_dest(&mut requests))
        })
        .collect();
    assert_eq!(
        results
            .iter()
            .map(|(name, dest)| (name.as_str(), dest.as_str()))
            .collect::<Vec<_>>(),
        [
            ("one.7z", "/files/a/b/one.7z"),
            ("b.7z", "/files/a/b/b.7z"),
            (
                "one\u{fffd}.7z",
                "/files/a/b\u{fffd}\u{0}62ff/one\u{fffd}.7z\u{0}6f6e65ff2e377a"
            ),
            (
                "b\u{fffd}.7z",
                "/files/a/b\u{fffd}\u{0}62ff/b\u{fffd}.7z\u{0}62ff2e377a"
            ),
        ]
    );
}

#[test]
fn root_compress_selection_parent() {
    let mut cx = crate::list::bench::real_cx();
    let (handle, mut requests, _) = start(&mut cx);
    edit(&mut cx, handle, |shell, _, _| {
        shell.panes[0].as_mut().unwrap().path = "/".into();
    });
    assert!(choose(&mut cx, handle, 41, "compress", "zip", &["/file.txt"]).get());
    assert_eq!(compress_dest(&mut requests), "/file.zip");
}
