use async_channel::Receiver;
use gpui::{App, Task};
use std::time::Duration;

// Accommodate a busy compositor's 300 ms reply without waiting out its 500 ms socket timeout.
const MAP_WAIT: Duration = Duration::from_millis(350);

/// Receipt for the initial Glassy enable command, if the tagger needs to run it.
#[derive(Default)]
pub struct Premap(pub(super) Option<Receiver<()>>);

impl Premap {
    pub(in crate::window) fn before_open<T: 'static>(
        self,
        cx: &mut App,
        open: impl FnOnce(&mut App) -> Task<T> + 'static,
    ) -> Task<T> {
        let Some(ready) = self.0.filter(|ready| !ready.is_closed()) else {
            return open(cx);
        };
        if std::env::var_os("FLEA_GUI_RENDER_DIAGNOSTICS").is_some() {
            eprintln!("flea-render: waiting for the initial Glassy rule");
        }
        let limit = cx.background_executor().timer(MAP_WAIT);
        cx.spawn(async move |cx| {
            futures_lite::future::or(
                async {
                    let _ = ready.recv().await;
                },
                limit,
            )
            .await;
            cx.update(open).await
        })
    }
}
