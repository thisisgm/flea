//! The phone rows read off the shared gio listing; a phone only lists and unmounts here, never with -f.
use super::process::{Job, Outcome};
use flea::ui_logic_device_rail::mounts::{row_by_key, same_entries};
use flea::ui_logic_device_rail::phones::parse_phones;
use flea::ui_logic_device_rail::power::{mount_error, Op};
use flea::ui_logic_device_rail::{Kind, Note, RailEntry};

/// gvfs asks for no password here, so a phone that has not answered by then is hung.
pub const UNMOUNT_WAIT_MS: u64 = 15_000;

#[derive(Debug)]
pub enum Effect {
    Start(Job),
    /// Kills a hung unmount and frees its slot; its late exit answers nothing.
    Retire,
    Message(Note, bool),
    Released,
}

#[derive(Debug, Default)]
pub struct Phones {
    pub entries: Vec<RailEntry>,
    pub revision: u64,
    pub answered: bool,
    pub running: bool,
    unmount_label: String,
    deadline: Option<u64>,
}

impl Phones {
    /// An unchanged listing assigns nothing, so a row being edited keeps what was typed.
    pub fn rebuild(&mut self, listing: &str) {
        self.answered = true;
        let rows = parse_phones(listing);
        if !same_entries(&self.entries, &rows) {
            self.entries = rows;
            self.revision += 1;
        }
    }

    /// The rail hands back a key, resolved fresh because a poll may have rebuilt the rows.
    pub fn release(&mut self, key: &str) -> Vec<Effect> {
        match row_by_key(&self.entries, key) {
            Some(row) => self.unmount(row),
            None => Vec::new(),
        }
    }

    pub fn unmount(&mut self, index: usize) -> Vec<Effect> {
        let Some(e) = self
            .entries
            .get(index)
            .filter(|e| e.kind == Kind::Phone && e.mounted)
        else {
            return Vec::new();
        };
        if self.running {
            let busy = Note::new("device.still_unmounting", &[&self.unmount_label]);
            return vec![Effect::Message(busy, false)];
        }
        self.unmount_label = e.label.clone();
        self.running = true;
        // The untranslated answer, since the exit is judged by gio's own words.
        let argv = ["gio", "mount", "-u", &e.uri].map(String::from).to_vec();
        vec![Effect::Start(Job::c_locale(argv))]
    }

    /// The driver has started the unmount child, which is timed from here.
    pub fn started(&mut self, now: u64) {
        self.deadline = Some(now + UNMOUNT_WAIT_MS);
    }

    pub fn deadline(&self) -> Option<u64> {
        self.deadline
    }

    /// A phone that stopped answering frees the rail: the child ends and the row can be released again.
    pub fn tick(&mut self, now: u64) -> Vec<Effect> {
        if !self.deadline.is_some_and(|at| now >= at) {
            return Vec::new();
        }
        self.deadline = None;
        self.running = false;
        let note = Note::new("device.unmount_failed", &[&self.unmount_label]);
        vec![
            Effect::Retire,
            Effect::Message(note, true),
            Effect::Released,
        ]
    }

    pub fn exited(&mut self, outcome: &Outcome) -> Vec<Effect> {
        self.running = false;
        self.deadline = None;
        let mut out = Vec::new();
        if outcome.code != 0 {
            let label = &self.unmount_label;
            // Only gio's own busy answer blames a transfer; any other failure says what it is.
            let note = match mount_error(Op::Unmount, outcome.code, &outcome.stderr, label) {
                Some(note) if note.key == "device.busy" => {
                    Note::new("device.transfer_using", &[label])
                }
                Some(note) => note,
                None => Note::new("device.unmount_failed", &[label]),
            };
            out.push(Effect::Message(note, true));
        }
        out.push(Effect::Released);
        out
    }
}
