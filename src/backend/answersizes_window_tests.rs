use super::*;

#[test]
fn only_complete_sizes_inside_the_window_ride_in_row_order() {
    let mut dirsizes = HashMap::new();
    dirsizes.insert(2, crate::backend::dirsize::CachedSize::Unpinned(9));
    dirsizes.insert(0, crate::backend::dirsize::CachedSize::Unpinned(40));
    dirsizes.insert(1, crate::backend::dirsize::CachedSize::WorkerFloor(5));
    dirsizes.insert(7, crate::backend::dirsize::CachedSize::Unpinned(3));
    let line = with_sizes(
        r#"{"t":"rows","start":0,"rows":[],"gen":3}"#.to_string(),
        &dirsizes,
        0..3,
    );
    assert_eq!(
        line,
        r#"{"t":"rows","start":0,"rows":[],"gen":3,"z":[[0,40],[2,9]]}"#
    );
    let line = with_sizes(r#"{"t":"rows"}"#.to_string(), &HashMap::<_, _>::new(), 0..3);
    assert_eq!(line, r#"{"t":"rows"}"#, "no known size adds no field");
}

#[test]
fn inline_sizes_make_one_lookup_per_window_row() {
    use crate::backend::dirsize::CachedSize;
    use std::hash::{BuildHasher, DefaultHasher};

    #[derive(Default)]
    struct CountLookups(std::cell::Cell<usize>);

    impl BuildHasher for CountLookups {
        type Hasher = DefaultHasher;

        fn build_hasher(&self) -> Self::Hasher {
            self.0.set(self.0.get() + 1);
            DefaultHasher::new()
        }
    }

    let mut sizes = HashMap::with_capacity_and_hasher(100_000, CountLookups::default());
    for row in 0..100_000 {
        sizes.insert(row, CachedSize::Unpinned(row as u64));
    }
    sizes.insert(98_001, CachedSize::WorkerFloor(5));
    sizes.hasher().0.set(0);
    let line = with_sizes(r#"{"t":"rows"}"#.into(), &sizes, 98_000..98_003);
    assert_eq!(sizes.hasher().0.get(), 3);
    assert_eq!(line, r#"{"t":"rows","z":[[98000,98000],[98002,98002]]}"#);
}
