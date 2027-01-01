// Test-only work counters for the shared journal, per thread so parallel tests never see each other's.
use std::cell::{Cell, RefCell};

type ListLstatHook = Box<dyn FnMut(u64)>;

thread_local! {
    static LIST_LSTAT_HOOK: RefCell<Option<ListLstatHook>> = const { RefCell::new(None) };
}

pub(crate) struct ListLstatGuard;

impl Drop for ListLstatGuard {
    fn drop(&mut self) {
        LIST_LSTAT_HOOK.with(|slot| *slot.borrow_mut() = None);
    }
}

pub(crate) fn on_list_lstat(hook: impl FnMut(u64) + 'static) -> ListLstatGuard {
    LIST_LSTAT_HOOK.with(|slot| *slot.borrow_mut() = Some(Box::new(hook)));
    ListLstatGuard
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Counts {
    // Passes over a whole journal text, by the scan or by the parser.
    pub decodes: u64,
    // Documents put together for the file.
    pub renders: u64,
    // Stored steps read into values, and bytes rendered from values.
    pub parsed: u64,
    pub rendered: u64,
    // Identity comparisons: one per same_item call.
    pub compares: u64,
    // Stored steps a rebase walk looked at.
    pub visits: u64,
    // Candidate pair indexes inspected inside Pairs::chase.
    pub candidates: u64,
    // Symlink and metadata disk probes made by Capture / list open, and how many occurred under undosharelock (must stay 0).
    pub disk_read_links: u64,
    pub locked_read_links: u64,
    pub disk_lstats: u64,
    pub locked_disk_lstats: u64,
    pub list_lstats: u64,
    pub locked_list_lstats: u64,
    // Unlocked/retry capture journal reads and redo-only JSON slice parses.
    pub capture_reads: u64,
    pub capture_bytes_read: u64,
    pub capture_decodes: u64,
    pub capture_bytes_parsed: u64,
    // Symlink and directory-origin trie visits by move/copy/expire operations.
    pub link_index_visits: u64,
    pub origin_index_visits: u64,
    // Peak deduplicated backing nodes, map nodes, and payload bytes in Capture's PathTrie.
    pub max_trie_nodes: usize,
    pub max_trie_map_nodes: usize,
    pub max_trie_bytes: usize,
    pub bytes_read: u64,
    pub bytes_written: u64,
}

thread_local! {
    static COUNTS: Cell<Counts> = const { Cell::new(Counts {
        decodes: 0,
        renders: 0,
        parsed: 0,
        rendered: 0,
        compares: 0,
        visits: 0,
        candidates: 0,
        disk_read_links: 0,
        locked_read_links: 0,
        disk_lstats: 0,
        locked_disk_lstats: 0,
        list_lstats: 0,
        locked_list_lstats: 0,
        capture_reads: 0,
        capture_bytes_read: 0,
        capture_decodes: 0,
        capture_bytes_parsed: 0,
        link_index_visits: 0,
        origin_index_visits: 0,
        max_trie_nodes: 0,
        max_trie_map_nodes: 0,
        max_trie_bytes: 0,
        bytes_read: 0,
        bytes_written: 0,
    }) };
}

fn bump(change: impl FnOnce(&mut Counts)) {
    COUNTS.with(|cell| {
        let mut counts = cell.get();
        change(&mut counts);
        cell.set(counts);
    });
}

pub(crate) fn reset() {
    COUNTS.with(|cell| cell.set(Counts::default()));
}

pub(crate) fn snapshot() -> Counts {
    COUNTS.with(|cell| cell.get())
}

// One bump per pass over a journal text, from the scan and the parser themselves.
pub(crate) fn decode() {
    bump(|c| c.decodes += 1);
}

pub(crate) fn render() {
    bump(|c| c.renders += 1);
}

pub(crate) fn parsed() {
    bump(|c| c.parsed += 1);
}

pub(crate) fn rendered(bytes: usize) {
    bump(|c| c.rendered += bytes as u64);
}

pub(crate) fn compare() {
    bump(|c| c.compares += 1);
}

pub(crate) fn visit() {
    bump(|c| c.visits += 1);
}

pub(crate) fn candidate() {
    bump(|c| c.candidates += 1);
}

pub(crate) fn disk_read_link(under_lock: bool) {
    bump(|c| {
        c.disk_read_links += 1;
        if under_lock {
            c.locked_read_links += 1;
        }
    });
}

pub(crate) fn disk_lstat(under_lock: bool) {
    bump(|c| {
        c.disk_lstats += 1;
        if under_lock {
            c.locked_disk_lstats += 1;
        }
    });
}

pub(crate) fn list_lstat(under_lock: bool) {
    let prior = snapshot().list_lstats;
    LIST_LSTAT_HOOK.with(|slot| {
        if let Some(hook) = slot.borrow_mut().as_mut() {
            hook(prior);
        }
    });
    bump(|c| {
        c.list_lstats += 1;
        if under_lock {
            c.locked_list_lstats += 1;
        }
    });
}

pub(crate) fn capture_read(bytes: usize) {
    bump(|c| {
        c.capture_reads += 1;
        c.capture_bytes_read += bytes as u64;
    });
}

pub(crate) fn capture_decode(bytes: usize) {
    bump(|c| {
        c.capture_decodes += 1;
        c.capture_bytes_parsed += bytes as u64;
    });
}

pub(crate) fn link_index_visit() {
    bump(|c| c.link_index_visits += 1);
}

pub(crate) fn origin_index_visit() {
    bump(|c| c.origin_index_visits += 1);
}

pub(crate) fn trie_backing(nodes: usize, map_nodes: usize, bytes: usize) {
    bump(|c| {
        c.max_trie_nodes = c.max_trie_nodes.max(nodes);
        c.max_trie_map_nodes = c.max_trie_map_nodes.max(map_nodes);
        c.max_trie_bytes = c.max_trie_bytes.max(bytes);
    });
}

pub(crate) fn read(bytes: usize) {
    bump(|c| c.bytes_read += bytes as u64);
}

pub(crate) fn wrote(bytes: usize) {
    bump(|c| c.bytes_written += bytes as u64);
}
