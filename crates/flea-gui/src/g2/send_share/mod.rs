//! LocalSend discovery and the Taildrop/provider send picker; every process runs through the host as an Action.
mod activation;
pub(crate) mod airdrop;
mod airdrop_config;
mod airdrop_edit;
pub(crate) mod airdrop_join;
pub mod airdrop_pids;
mod airdrop_run;
pub(crate) mod airdrop_shared;
#[cfg(test)]
mod airdrop_standin_tests;
mod chosen;
mod dropbox_status;
mod flux;
mod flux_process;
mod flux_settings;
pub mod ipc;
pub(crate) mod join;
#[cfg(test)]
mod join_tests;
mod localsend;
mod picker;
pub(crate) mod reader;
pub mod seams;
mod taildrop_drop;
#[cfg(test)]
mod tests;
pub mod view;
#[cfg(test)]
mod view_split_tests;
#[cfg(test)]
mod view_tests;

use crate::list::{Palette, Typeface};
pub use airdrop_shared::settle_stops;
use flea::ui_logic_context_menus::build::Peer;
use flea::ui_logic_send_share::providers::{self, Facts, Provider, Role};
use flea::ui_logic_send_share::{share, Send};
use seams::ProviderState;
use std::{cell::RefCell, rc::Rc};

/// One pane backend's provider send state, one per backend since each numbers its localsend requests from 1.
#[derive(Default)]
pub struct ProviderSend {
    db: dropbox_status::Daemon,
    next: u64,
    providers: Vec<Provider>,
    gated: bool,
    hidden: Vec<String>,
    // The facts the open menu was handed, kept so a plugin toggle re-derives rows without a spawn.
    facts: Facts,
    // LocalSend discovery starts on menu open and can hold settled peers during a refresh.
    ls_asking: Option<u64>,
    ls_settled: Option<flea::ui_logic_context_menus::refresh::Settled>,
    ls_addresses: std::collections::HashMap<String, (String, String)>,
    ls_reason: String,
    ls_code: String,
    ls_waiting: bool,
    ls_asked_at_ms: Option<u64>,
    // Taildrop: asked on menu open like its machines; no warm window, as ui/Taildrop.qml asks.
    td_peers: Vec<Peer>,
    td_addresses: std::collections::HashMap<String, String>,
    td_reason: String,
    td_code: String,
    td_checking: bool,
    // The newest status ask's number, so an older exit can never stand for it.
    td_generation: u64,
    // A menu opened while the one status run flew; ask again when it lands, as refreshWaiting does.
    td_waiting: bool,
    menu_open: bool,
    flux: flux::Picker,
    send_command: String,
    // One LocalSend send per request id, newest last; each ends exactly once on its verdict.
    sends: Vec<Send>,
    // One Taildrop send per request id, newest last; each ends exactly once on its verdict.
    td_sends: Vec<Send>,
    // The ShareBrowser overlay state shared with its Element and its IPC read-back.
    browser: Rc<RefCell<share::ShareBrowser>>,
    rows: Rc<RefCell<view::ShapedShares>>,
    probe: Rc<RefCell<view::Probe>>,
    link: share::ShareLink,
    // Times the peer rows were rebuilt, for tests and the headless gate.
    pub builds: std::cell::Cell<usize>,
}

impl ProviderSend {
    fn request_id(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    fn provider(&self, role: Role) -> Provider {
        providers::provider(&self.providers, role)
            .cloned()
            .unwrap_or_default()
    }

    // One row per provider, suppressed while disabled or failed once the st2 join lands.
    fn derive_providers(&mut self, states: Option<&[ProviderState]>) {
        self.providers = [
            Role::Tailscale,
            Role::LocalSend,
            Role::Dropbox,
            Role::AirDrop,
            Role::Flux,
        ]
        .iter()
        .map(|role| Provider {
            plugin: role.plugin_id().into(),
            installed: installed(*role, &self.facts),
            enabled: states
                .and_then(|states| states.iter().find(|s| s.plugin == role.plugin_id()))
                .map(|s| s.enabled)
                .unwrap_or(true),
            failed: states
                .and_then(|states| states.iter().find(|s| s.plugin == role.plugin_id()))
                .map(|s| s.failed)
                .unwrap_or(false),
        })
        .collect();
    }

    pub(crate) fn set_hidden(&mut self, hidden: &[String]) {
        self.hidden = hidden.to_vec();
    }

    pub fn row_on(&self, role: Role) -> bool {
        if self.gated {
            self.provider(role).row_on(&self.hidden, role.menu_id())
        } else {
            // AirDrop ships off, so until the plugin listing lands its row stays out.
            !matches!(role, Role::AirDrop | Role::Flux)
                && self.provider(role).installed
                && !self.hidden.iter().any(|id| id == role.menu_id())
        }
    }

    // The peers mn1 draws under each row. LocalSend can keep its last answer while reading.
    pub fn peers_for(&self, role: Role) -> Vec<Peer> {
        match role {
            Role::LocalSend => self
                .ls_settled
                .as_ref()
                .and_then(|settled| settled.localsend(self.row_on(Role::LocalSend)))
                .unwrap_or_default()
                .to_vec(),
            Role::Tailscale => self.td_peers.clone(),
            Role::Dropbox | Role::AirDrop | Role::Flux => Vec::new(),
        }
    }

    pub fn localsend_checking(&self) -> bool {
        self.ls_asking.is_some()
    }

    // The last peers reply's reason, which mn1 words when no device answered.
    pub fn localsend_reason(&self) -> &str {
        &self.ls_reason
    }

    // MenuContext.js dims the row only while a look is in flight before the first answer.
    pub fn localsend_answered(&self) -> bool {
        self.ls_settled.is_some()
    }

    pub fn taildrop_refreshing(&self) -> bool {
        self.td_checking
    }

    pub(crate) fn flux_checking(&self) -> bool {
        self.flux.checking()
    }

    pub fn taildrop_code(&self) -> &str {
        &self.td_code
    }

    // Live sends only: a terminal verdict is pruned in `line`, and backend death in `backend_dead`.
    pub fn live_sends(&self) -> usize {
        self.sends.len() + self.td_sends.len()
    }

    // The ShareBrowser overlay over the listing slot; the shares list arrives from pl2 at join.
    pub fn browser_shared(&self) -> Rc<RefCell<share::ShareBrowser>> {
        Rc::clone(&self.browser)
    }

    pub fn browser_probe(&self) -> Rc<RefCell<view::Probe>> {
        Rc::clone(&self.probe)
    }

    // The mountable overlay view for one Slots.states side: G1 mounts it, then drains browser_take_pick.
    pub fn browser_view(&self, typeface: Typeface, palette: Palette) -> view::ShareBrowserView {
        view::ShareBrowserView::new(
            Rc::clone(&self.browser),
            Rc::clone(&self.rows),
            Rc::clone(&self.probe),
            typeface,
            palette,
        )
    }

    // The overlay Element over the listing slot, drawn from this host's browser state each frame.
    pub fn browser_element(
        &self,
        typeface: Typeface,
        palette: Palette,
    ) -> view::ShareBrowserElement {
        view::ShareBrowserElement::new(
            Rc::clone(&self.browser),
            Rc::clone(&self.rows),
            Rc::clone(&self.probe),
            typeface,
            palette,
        )
    }

    // A row click makes that row the cursor and its share the pick; a gap or shut overlay picks nothing.
    pub fn browser_click(&mut self, row: Option<usize>) -> Option<(String, String)> {
        self.browser.borrow_mut().pick(row)
    }

    // The pick an overlay click published for the host to open, taken once.
    pub fn browser_take_pick(&self) -> Option<(String, String)> {
        self.probe.borrow_mut().pick.take()
    }

    pub fn browser_open(&mut self, uri: &str, label: &str, names: &[String]) {
        self.browser.borrow_mut().open(uri, label, names);
    }

    pub fn browser_close(&mut self) -> bool {
        self.browser.borrow_mut().close()
    }

    pub fn browser_move(&mut self, delta: i64) {
        self.browser.borrow_mut().move_cursor(delta);
    }

    pub fn browser_activate(&self) -> Option<(String, String)> {
        self.browser.borrow().activate()
    }

    pub fn browser_open_ipc(&self) -> bool {
        self.browser.borrow().active
    }

    pub fn browser_entries_ipc(&self) -> String {
        self.browser.borrow().entries_text()
    }

    pub fn browser_cursor_ipc(&self) -> i64 {
        self.browser.borrow().cursor_ipc()
    }
}

fn installed(role: Role, facts: &Facts) -> bool {
    if role == Role::Flux {
        return facts.installed.contains(&role) && !facts.flux_command.is_empty();
    }
    // Pane.qml taildropInstalled: an installed provider that cannot run (no command) keeps its row, which then reads unavailable.
    facts.installed.contains(&role)
        || !match role {
            // LocalSend drives localsend-cli, never the app's own window, as providers.rs documents.
            Role::LocalSend => &facts.localsend_command,
            Role::Tailscale => &facts.tailscale_command,
            Role::Dropbox => &facts.dropbox_command,
            Role::AirDrop => &facts.airdrop_command,
            Role::Flux => &facts.flux_command,
        }
        .is_empty()
}
