//! Test-only access to the production presentation input reader and resolver.
use super::{Snapshot, Sources, GTK_CSS};
use std::path::PathBuf;

impl Snapshot {
    pub(crate) fn glass_fixture(paths: &[PathBuf], cache: PathBuf) -> Self {
        let sources = Sources::at(
            std::array::from_fn(|at| {
                // Fixtures name the seven Omarchy inputs; the GTK inputs after them stay absent.
                if at < GTK_CSS {
                    paths[at].clone()
                } else {
                    PathBuf::from("/proc/self/flea-absent-gtk-input")
                }
            }),
            cache,
        );
        let inputs = sources
            .read(|_, _, _| unreachable!())
            .expect("the marked glass inputs are readable");
        sources.resolve(&inputs, "monospace").0
    }
}
