// Starts the video thumbnail worker as soon as the window's first frame is on screen, so the first video does not wait for bwrap and the library.
use crate::backend::meta::thumbnailable;
use crate::backend::state::{State, Tables};
use crate::backend::thumbcache::{Cache, Hit};
use crate::backend::thumbs::Pool;
use crate::backend::workerlink::worker_shape;

// A client asks for its visible rows first, so a video further down is not worth a process yet.
const ROWS: usize = 64;
// The two names thumbworker opens; a system has one of them.
const DECODER: [&str; 2] = ["libffmpegthumbnailer.so.4", "libffmpegthumbnailer.so.5"];

pub(crate) fn start(st: &State, tb: &Tables, pool: &Pool, cache: &Cache) {
    if wanted(st, tb, cache) {
        // On its own thread, because the worker reads the same files from its start and overlaps it.
        let _ = std::thread::Builder::new()
            .name("flea-decoder-warm".into())
            .spawn(|| flea::prefetch::warm_libraries(&DECODER));
        pool.warm_video();
    }
}

// True for a video on a local disk that the worker can take and the shared cache does not hold.
pub(crate) fn wanted(st: &State, tb: &Tables, cache: &Cache) -> bool {
    let mut rows: Vec<usize> = st.window_meta.keys().copied().collect();
    rows.sort_unstable();
    let video = |row: &usize| {
        let Some(&(mode, mtime, _)) = st.window_meta.get(row) else {
            return false;
        };
        if *row >= st.listing.len() || !thumbnailable(mode) {
            return false;
        }
        let name = flea::bytename::display(st.listing.name(*row));
        let mime = tb
            .thumbs
            .listing_mime(&name, tb.mime.lookup(&name), &tb.aliases);
        let spec = mime.and_then(|mime| tb.thumbs.for_mime(mime, &tb.aliases));
        spec.and_then(worker_shape).is_some()
            && matches!(
                cache.lookup(
                    &st.listing.path(&st.base, *row),
                    mtime,
                    tb.thumbs.fingerprint()
                ),
                Hit::Miss
            )
    };
    rows.iter().take(ROWS).any(video) && crate::backend::rows::folder_class(&st.base).is_empty()
}
