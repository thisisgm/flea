use super::*;
use crate::backend::{
    events::{Event, Sender},
    iomount,
    metareq::{bounded, resolve_key, ProbeKey},
    peekpump::Pump,
};
use std::{io, sync::Arc, time::Duration};

pub(in crate::backend) const QUEUE: usize = 24;

pub(in crate::backend) struct Job {
    pub path: String,
    pub first: usize,
    pub details: bool,
    pub folder_mtimes: bool,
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
        self.run_with(iomount::mountinfo(), iomount::CALL_DEADLINE, Self::scan);
    }

    fn run_with(
        self,
        body: io::Result<Arc<str>>,
        deadline: Duration,
        scan: impl FnOnce(Self) -> String + Send + 'static,
    ) {
        let reply = self.reply("failed");
        let base = flea::bytename::exact(&self.path);
        let tx = self.tx.clone();
        let body = match body {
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
        let scanned = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let key = resolve_key(base, body, deadline)?;
            let run = move || {
                // Arm before scanning so a creation during the scan can trigger a refresh.
                if let Some(pump) = &self.watch {
                    let wd = crate::backend::watch::Watch::add_raw(
                        pump.fd,
                        &flea::bytename::view(&self.path),
                    );
                    let _ = self
                        .tx
                        .send(Event::PeekArmed(wd, flea::bytename::exact(&self.path), self.hidden));
                }
                scan(self)
            };
            match key {
                ProbeKey::Local(_) => Some(run()),
                ProbeKey::Mount(_) | ProbeKey::Isolated(_) => {
                    bounded(key, deadline, move |active| {
                        active.check_deadline()?;
                        Ok(Some(run()))
                    })
                }
            }
        }));
        let _ = tx.send(Event::PeekResult(scanned.ok().flatten().unwrap_or(reply)));
    }

    fn scan(self) -> String {
        peek_line_details(
            &self.path,
            self.first,
            Fields::new(self.details, self.folder_mtimes),
            self.hidden,
            self.order,
            &self.focus,
            (&self.mime, &self.icons),
        )
    }

    pub(in crate::backend) fn reply(&self, flag: &str) -> String {
        format!(
            "{{\"t\":\"peeked\",\"path\":\"{}\",\"hidden\":{},\"hiddenLast\":{},\"first\":{}{},\"n\":0,\"{flag}\":true,\"rows\":[]}}",
            escape(&self.path), self.hidden, self.order.hidden_last, self.first, self.order.echo(),
        )
    }
}

#[cfg(test)]
#[path = "peek_worker_tests.rs"]
mod tests;
