//! Switching "Open folders in place" off takes back an open whose listing has not landed.
use super::opens_in_place;
use crate::{backend::Event, pane::Pane, state::Shell};
use gpui::{Context, Window};
use std::path::Path;

/// Closes every open the backend still holds unsettled, so it names none.
const UNDO: &str = r#"{"c":"outline","undo":true}"#;

/// The opens a pane has sent and not seen drawn, and the undos it has not seen answered.
#[derive(Default)]
pub(crate) struct Opening {
    out: Vec<Sent>,
    /// What each listing the pane can still adopt drew; one it passes over goes with the next.
    drew: Vec<Drew>,
    undos: usize,
    /// How many of those undos the newest listing was asked behind; until their answers, a listing answer is an older one.
    stale: usize,
    /// The newest listing asked for is a list of paths over "/", and nothing of its numbered answer has come yet.
    paths: bool,
}

/// One request with a folder no adopted listing has drawn open.
struct Sent {
    folder: String,
    /// The listing it was asked from, which names it to the backend.
    from: usize,
}

struct Drew {
    listing: usize,
    /// The opens it drew, by the backend's own ids.
    drawn: Vec<usize>,
    /// The listings that every open it did not draw was asked from, ascending.
    left: Vec<usize>,
}

/// A listing of either folder can draw rows opened in the other.
fn nested(one: &str, other: &str) -> bool {
    Path::new(one).starts_with(other) || Path::new(other).starts_with(one)
}

// Sample output: {"c":"outline","settle":[1,2]}
pub(super) fn settle(ids: &[usize]) -> String {
    let ids: Vec<String> = ids.iter().map(usize::to_string).collect();
    format!(r#"{{"c":"outline","settle":[{}]}}"#, ids.join(","))
}

impl Opening {
    pub(super) fn sent(&mut self, folder: &str, line: &str) {
        let Some(from) = flea::json::field_usize(line, "listing") else {
            return;
        };
        // A refused open asked again from the same listing is still one request.
        if self.out.last().is_none_or(|open| open.from != from) {
            self.out.push(Sent {
                folder: folder.to_owned(),
                from,
            });
        }
    }

    /// A listing went out. One asked before an undo keeps its answer, since nothing newer is owed.
    pub(super) fn listed(&mut self, paths: bool) {
        self.stale = self.undos;
        self.paths = paths;
    }

    /// The opens the adopted listing drew. They stay open from now on, whatever closes over them later.
    pub(super) fn landed(&mut self, pane: &Pane) -> Vec<usize> {
        // A plugin place numbers its own listings, so its number can match a native listing passed over.
        let plugin = |path: &str| path.starts_with("plugin://");
        if pane.listed.as_deref().is_none_or(plugin) {
            return Vec::new();
        }
        let listing = pane.held.listing;
        let Some(at) = self.drew.iter().position(|drew| drew.listing == listing) else {
            return Vec::new();
        };
        let drew = self.drew.swap_remove(at);
        self.drew.retain(|later| later.listing > listing);
        self.out
            .retain(|open| open.from >= listing || drew.left.binary_search(&open.from).is_ok());
        drew.drawn
    }

    // Sample input: {"t":"outlinedrew","listing":7,"drawn":[1],"left":[3]}
    fn draws(&mut self, line: &str, pane: &Pane) {
        let Some(listing) = flea::json::field_usize(line, "listing") else {
            return;
        };
        if self.out.is_empty() || self.stale > 0 {
            return;
        }
        let swap = &pane.swap;
        let ready = swap.pending.as_ref().and_then(|out| out.ready.as_ref());
        let unheld = swap.unheld_ready.as_ref().map(|(held, _)| held);
        self.drew.retain(|drew| {
            [ready, unheld, Some(&*pane.held)]
                .into_iter()
                .flatten()
                .any(|held| held.listing == drew.listing)
        });
        self.drew.push(Drew {
            listing,
            drawn: flea::json::field_usize_array(line, "drawn"),
            left: flea::json::field_usize_array(line, "left"),
        });
    }

    /// The requests still out, and the notes for listings not adopted yet.
    #[cfg(test)]
    pub(crate) fn retained(&self) -> (usize, usize) {
        (self.out.len(), self.drew.len())
    }

    // The backend answers in order, so what arrives before the undo's answer was read before the undo.
    fn takes(&mut self, event: &Event, pane: &Pane) -> bool {
        // An older scan or sort of "/" names the same path, but only the answer to the paths carries their number.
        let older = self.stale > 0 || (self.paths && pane.busy());
        match event {
            Event::Numbered { request, event } => {
                if *request == pane.list_requests {
                    self.paths = false;
                }
                self.takes(event, pane)
            }
            Event::Producer(line) if line.starts_with(r#"{"t":"outline"#) => {
                match flea::json::field_str(line, "t").as_deref() {
                    Some("outlinedrew") => self.draws(line, pane),
                    Some("outlineundone") => {
                        self.undos = self.undos.saturating_sub(1);
                        self.stale = self.stale.saturating_sub(1);
                    }
                    _ => return false,
                }
                true
            }
            // Without its listed line a pair's rows have no listing to join.
            Event::FolderListed { .. } | Event::Reply(_) | Event::ReloadChanged(_) => older,
            Event::Refused { operation, .. } => {
                older && matches!(operation.as_str(), "scan" | "outline" | "window")
            }
            _ => false,
        }
    }
}

impl Shell {
    pub(in crate::window) fn outline_undo_event(&mut self, side: usize, event: &Event) -> bool {
        self.panes[side]
            .as_mut()
            .is_some_and(|host| host.outline_opening.takes(event, &host.pane))
    }

    /// Settled folders stay open; only the opens still out are taken back, and a folder on its way that could show one is listed again.
    pub(in crate::window) fn undo_outline_opens(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if opens_in_place(&self.launch.settings.data) {
            return;
        }
        for side in 0..2 {
            let Some(host) = self.panes[side].as_mut() else {
                continue;
            };
            let out = std::mem::take(&mut host.outline_opening.out);
            host.outline_opening.drew.clear();
            let Some(backend) = host.backend.as_ref().filter(|_| !out.is_empty()) else {
                continue;
            };
            if let Err(error) = backend.line(UNDO.into()) {
                host.stopped = true;
                host.record_error(error, &self.locale);
                continue;
            }
            host.outline_opening.undos += 1;
            // Recent lists its files over "/", above every folder, and draws none of them open.
            let place = host.pane.place();
            if host.pane.busy()
                && !host.recent.on
                && out.iter().any(|open| nested(place, &open.folder))
            {
                host.nav.ask_again(&mut host.pane);
                self.run_navigation(side, window, cx);
            }
        }
    }
}
