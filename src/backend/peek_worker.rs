use super::*;
use crate::backend::{
    events::{Event, Sender},
    peekpump::Pump,
};
use std::sync::Arc;

pub(in crate::backend) const QUEUE: usize = 24;

pub(in crate::backend) struct Job {
    pub path: String,
    pub first: usize,
    pub details: bool,
    pub hidden: bool,
    pub order: Order,
    pub focus: String,
    pub watch: Option<Arc<Pump>>,
    pub tx: Sender<Event>,
    pub mime: Arc<Db>,
    pub icons: Arc<Names>,
}

impl Job {
    pub(in crate::backend) fn run(self) {
        let reply = self.reply("failed");
        let base = flea::bytename::exact(&self.path);
        let tx = self.tx.clone();
        let body = match super::super::iomount::mountinfo() {
            Ok(body) => body,
            Err(err) => {
                eprintln!(
                    "flea: /proc/self/mountinfo: {err} while peeking {}",
                    base.display()
                );
                let _ = tx.send(Event::PeekResult(reply));
                return;
            }
        };
        // Guard peek_line_details when iomount::call runs the local scan inline.
        let scanned = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            super::super::iomount::call(&base, &body, "peek", move || {
                // Arm before scanning so a creation during the scan can trigger a refresh.
                if let Some(pump) = self.watch {
                    let wd = crate::backend::watch::Watch::add_raw(
                        pump.fd,
                        &flea::bytename::view(&self.path),
                    );
                    let _ = self
                        .tx
                        .send(Event::PeekArmed(wd, flea::bytename::exact(&self.path)));
                }
                peek_line_details(
                    &self.path,
                    self.first,
                    self.details,
                    self.hidden,
                    self.order,
                    &self.focus,
                    (&self.mime, &self.icons),
                )
            })
        }));
        let _ = tx.send(Event::PeekResult(
            scanned.ok().and_then(Result::ok).unwrap_or(reply),
        ));
    }

    pub(in crate::backend) fn reply(&self, flag: &str) -> String {
        format!(
            "{{\"t\":\"peeked\",\"path\":\"{}\",\"hidden\":{},\"hiddenLast\":{},\"first\":{}{},\"n\":0,\"{flag}\":true,\"rows\":[]}}",
            escape(&self.path), self.hidden, self.order.hidden_last, self.first, self.order.echo(),
        )
    }
}
