// Image paths from the standing name arena, with the same MIME table as the listing's rows.
use flea::bytename::ExactText as _;
use super::{listing::Listing, mime::Db};
use std::path::Path;

#[derive(Debug)]
pub struct Ask {
    pub start: usize,
    pub rows: Option<Vec<usize>>,
    pub selected: bool,
}

pub fn ordered(base: &Path, listing: &Listing, mime: &Db, ask: &Ask) -> Vec<String> {
    if ask.start >= listing.len() {
        return Vec::new();
    }
    let rows: Box<dyn Iterator<Item = usize>> = match &ask.rows {
        Some(scope) => {
            let mut rows = scope.clone();
            rows.sort_unstable();
            rows.dedup();
            // A filter is exactly its held subsequence; an explicit empty scope never expands to the folder.
            if !rows.contains(&ask.start) {
                return Vec::new();
            }
            if !ask.selected {
                let first = rows.partition_point(|row| *row < ask.start);
                rows.rotate_left(first);
            }
            Box::new(rows.into_iter())
        }
        None => Box::new((ask.start..listing.len()).chain(0..ask.start)),
    };
    let image = |name: &str| mime.lookup(name).is_some_and(|kind| kind.starts_with("image/"));
    // The opened row leads: one the window drew as an image whose type is not (a .blend shares image-x-generic) opens alone.
    if !ask.selected && !listing.is_dir(ask.start) && !image(listing.name(ask.start)) {
        return vec![base.join(listing.name(ask.start)).exact_text().into_owned()];
    }
    let mut budget = crate::imageopen::Budget::new();
    let mut out = Vec::new();
    for row in rows {
        if row >= listing.len() || listing.is_dir(row) {
            continue;
        }
        let name = listing.name(row);
        if !image(name) {
            continue;
        }
        let path = base.join(name);
        if !budget.take(&path) {
            break;
        }
        out.push(path.exact_text().into_owned());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    fn listing() -> (Listing, Db) {
        let mut listing = Listing::new();
        for (name, directory) in [
            ("z.png", false),
            ("notes.txt", false),
            ("folder.jpg", true),
            ("middle.CR2", false),
            ("a.jpg", false),
        ] {
            listing.push(name, directory);
        }
        (listing, Db::from_str("50:image/png:*.png\n50:image/jpeg:*.jpg\n50:image/x-canon-cr2:*.cr2\n50:text/plain:*.txt\n"))
    }
    #[test]
    fn the_standing_sort_rotates_at_the_opened_image_without_touching_the_filesystem() {
        let (listing, mime) = listing();
        let out = ordered(
            Path::new("/does-not-exist"),
            &listing,
            &mime,
            &Ask {
                start: 3,
                rows: None,
                selected: false,
            },
        );
        assert_eq!(
            out,
            [
                "/does-not-exist/middle.CR2",
                "/does-not-exist/a.jpg",
                "/does-not-exist/z.png"
            ]
        );
    }
    // B128: .blend draws image-x-generic but is application/x-blender, so Enter on it opened the next .dxf instead.
    #[test]
    fn b128_an_opened_row_whose_type_is_not_an_image_opens_alone_and_first() {
        let mut listing = Listing::new();
        for (name, directory) in [
            ("FROM RHINO", true),
            ("New Folder", true),
            ("OLD", true),
            ("test", true),
            ("parete 5.blend1", false),
            ("parete 4 realize.20261107-191215.FCBak", false),
            ("parete 4 realize.FCStd", false),
            ("parete 2.blend", false),
            ("parete 3.blend", false),
            ("parete 4.blend", false),
            ("parete 5.blend", false),
            ("parete 6.blend", false),
            ("parete.blend", false),
            ("parete 4 realize.dxf", false),
            ("parete 4 realize2.dxf", false),
        ] {
            listing.push(name, directory);
        }
        let mime = Db::from_str("50:application/x-blender:*.blend\n50:image/vnd.dxf:*.dxf\n");
        let base = Path::new("/d");
        for (start, name) in (7..=12).map(|row| (row, listing.name(row).to_owned())) {
            for rows in [None, Some((0..listing.len()).collect::<Vec<_>>())] {
                let ask = Ask { start, rows, selected: false };
                assert_eq!(ordered(base, &listing, &mime, &ask), [format!("/d/{name}")], "{ask:?}");
            }
        }
        let dxf = Ask { start: 13, rows: None, selected: false };
        assert_eq!(ordered(base, &listing, &mime, &dxf), ["/d/parete 4 realize.dxf", "/d/parete 4 realize2.dxf"]);
        // A selection asks from its first mark, not from a row the user opened, so it keeps only its images.
        let marked = Ask { start: 7, rows: Some(vec![7, 13, 14]), selected: true };
        assert_eq!(ordered(base, &listing, &mime, &marked), ["/d/parete 4 realize.dxf", "/d/parete 4 realize2.dxf"]);
    }
    #[test]
    fn filter_and_selection_keep_only_their_rows_in_listing_order() {
        let (listing, mime) = listing();
        let base = Path::new("/d");
        assert_eq!(
            ordered(
                base,
                &listing,
                &mime,
                &Ask {
                    start: 4,
                    rows: Some(vec![0, 4]),
                    selected: false
                }
            ),
            ["/d/a.jpg", "/d/z.png"]
        );
        assert_eq!(
            ordered(
                base,
                &listing,
                &mime,
                &Ask {
                    start: 4,
                    rows: Some(vec![4, 0, 4, 100]),
                    selected: true
                }
            ),
            ["/d/z.png", "/d/a.jpg"]
        );
        assert!(ordered(
            base,
            &listing,
            &mime,
            &Ask {
                start: 4,
                rows: Some(vec![]),
                selected: false
            }
        )
        .is_empty());
        assert!(ordered(
            base,
            &listing,
            &mime,
            &Ask {
                start: 100,
                rows: None,
                selected: false
            }
        )
        .is_empty());
    }
}
