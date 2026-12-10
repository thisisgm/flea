use super::{config_watch::Watch, model::Model, wire::Wire};
use std::{
    io,
    path::PathBuf,
    time::{Duration, Instant},
};

const LOCALE_RETRY: Duration = Duration::from_millis(50);

pub(super) struct Live {
    watch: Watch,
    paths: Vec<PathBuf>,
    retry_locale: Option<Instant>,
}

impl Live {
    pub fn new(model: &Model) -> Self {
        let paths = paths(model);
        let mut watch = Watch::default();
        watch.arm(&paths);
        Self {
            watch,
            paths,
            retry_locale: Some(Instant::now()),
        }
    }

    pub fn fd(&self) -> i32 {
        self.watch.fd()
    }

    pub fn deadline(&self) -> Option<Instant> {
        self.watch
            .deadline()
            .into_iter()
            .chain(self.retry_locale)
            .min()
    }

    pub fn prepare(&mut self, model: &mut Model, wire: &mut Wire) -> io::Result<()> {
        if self.watch.changed(&self.paths)
            || self.retry_locale.is_some_and(|at| Instant::now() >= at)
        {
            if model.refresh_frame_locale() {
                self.paths = paths(model);
                self.watch.arm(&self.paths);
                model.window(wire)?;
            }
            // A read that raced a save can decline the new catalog; sample again after the writer settles.
            self.retry_locale =
                (!model.i18n.sources_unchanged()).then(|| Instant::now() + LOCALE_RETRY);
        }
        Ok(())
    }
}

fn paths(model: &Model) -> Vec<PathBuf> {
    model
        .i18n
        .watched_paths()
        .map(ToOwned::to_owned)
        .collect()
}
