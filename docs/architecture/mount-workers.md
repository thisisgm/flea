## Mount workers

Path syscalls leave the loop for mount-keyed workers, which is what keeps one hung server from
wedging the window. `src/backend/iomount.rs` owns the mechanism. `mount_key` names the mount a
path sits under lexically, never by stat, so a dead server costs no syscall there, and `is_remote`
says whether its syscalls can wedge: gvfs, network fstypes and any FUSE daemon. A local mount runs
inline with no hop. A remote one runs on a worker with a deadline, `CALL_DEADLINE` of 5 s for a
single call and `BULK_DEADLINE` of 15 s for a bulk pass, and past it the loop answers
"<mount> is not responding." A mount past its deadline is marked stuck for `STUCK_TTL` of 30 s, and
a call on one answers at once without a worker until that passes, when the next request probes it
again. A worker that dies before answering is this machine's fault and marks nothing: only a
deadline still running marks the mount stuck. Every `rename`, local or remote, runs on its own worker,
and its journal publication runs off the dispatcher too. Remote `mkdir`, `newfile`, `bulkrename`,
`settags`, `permissions` apply and `permissionsBatch` leave the loop immediately on their own worker
with a CALL_DEADLINE slow timer, while their local paths stay inline with no hop; remote `permissions`
inspect and remote destination checks (`transfer`, `link`, `pasteimage`) run on their own workers with
CALL_DEADLINE. Inspections run one at a time per mount however many files a dialog asks about, the rest
wait beside the loop, and a thread the system refuses is an answered error (`permissions_inspect.rs`). A
dialog that closes drops its inspections not started yet, each answered as cancelled, and the close of one
that is out is answered right after it. While a remote write is out and has not answered `slow`, what depends on it waits in the
undo queue, in the order it was asked (`remotewait.rs`): a write on the same mount, `undo` and `redo`,
a write that names a file a waiting write names, and a list, search or peek of the folder the write
changes. Everything else passes, so local folders and other mounts keep answering, and `window` and
`sort` pass until something waiting would replace the listing they mean. `menuaction` `snapshot` and
`close` drop the one selection a menu holds, so they wait behind a waiting request sent from a menu, and a
newer menu's requests wait for its own `snapshot`; a `permissions` `inspect` waits behind a waiting `apply`
for the same reason. Each remote write reserves its
journal place when it starts, so `undo` takes back the last write asked, whichever server answers last.
Until that write lands or the backend quits, the entries of later local writes stay in memory behind it,
so another window's `undo` does not see them yet.
`quit` waits for every accepted write that still waits, and the drain finishes the ones that are out.
A remote write past CALL_DEADLINE answers a `slow` line and refuses waiting
and later writes on that mount as busy (a batch across two servers: on the mount of its first remote item), while the dispatcher keeps serving other requests and never
marks the mount stuck for a write still running. An in-time write answers exactly as before. The worker
stays tracked and reports through the op channel when it lands, journalled exactly as the in-time path
would, so one journal entry per request and one undo reverses it. A `link` claims the one-operation slot
through `start_link` and runs every item on a worker from the start, so the loop stays responsive with
no `slow` line; one `linked` line and one journal entry land with the batch and release the slot. A batch in which every link failed answers one `error` line
instead (`<source>: this drive cannot hold links` for EPERM on vfat or exfat, else the failure's own reason, as EEXIST or ENOENT give), records no journal entry and still releases the slot.
Only `rename`, `mkdir`, `newfile`, `bulkrename`, `settags` and `permissions` answer `slow`. A worker that dies before answering marks nothing,
like a dead read worker.

What runs where: `list_dir` scans, sorts and stats the first window on the worker; `search` reads
each directory as one bound call returning (name, is_dir) pairs; `window` stats inline with no
listing clone on a local mount and moves only the window's rows to the worker on a remote one;
`sort` re-sorts on the bulk worker. For a remote folder the loop does not wait for either: the listing
gate holds the requests behind the read, see "Request order is what `Gate` keeps". `peek`, `thumb` and `listpaths` bound their per-row stats the
same way; the search root's dev and writability go through the bound before any walk starts, behind the listing gate
when the root is on a server.
`listpaths`' first window goes through `write_window`, which runs `window_metas`: a local base stats
inline on the loop's thread, a remote one moves its rows to the mount worker under `call_paced_capped_in`
with a 5 s silence limit. A
window whose call fails answers its rows with zeroed metadata, then one error line naming the mount, so
the listing hold ends and the failure is still said. The zeroes are not cached in `window_meta`, so the
next window over those rows asks the mount again. A plain `window` request still answers only its error
line (`backend/run.rs`). The watch is armed on the list worker beside the current one: `Watch::add_raw` before the
scan, `set_incoming` plus `commit` on success, and on failure the loop drops the armed descriptor through `abandon_wd`;
a worker that outlives its call hands its descriptor back as `Event::AbandonWatch` for the same
guarded drop, kept when a re-list aliased it onto the live watch.

Remote folder windows, folder sorts and contents results all run through `call_paced_in` or
`call_paced_capped_in`: each row that answers resets the silence clock (`Pace`), so the limit is silence
(5 s for rows, 15 s for a sort) and not total time during normal browsing. Once quit or stdin close is
waiting on the listing gate, `ReadCap` caps the active remote read's total runtime at that same limit
(without marking a still-beating mount stuck) so queued writes still run before exit. On `fuse.sshfs`,
an expired window or flat-folder sort refills the directory once via `drain_dir` when row 0 is slow and
the recorded folder read time is plausible for a pipelined READDIR of the folder's entry count and under
half the silence limit.
A local listing can hold rows of a server: a mount point, a link to one, a Recent file, a match of a name or content
search. `rowreach.rs` takes those rows, by the mount table alone, out of the pass over the local ones and reads them
with the pass's own function on a reader of its own per mount (more threads once a pass turns slow, as for any pass),
so an answering server gives the bytes and the order an inline read gives. Only network kinds
(`netfs::is_network_fstype`) and idle automounts count, never a disk or a mergerfs pool. The wait of one pass is 500
ms without a single answer, doubled after each miss up to 5 s and kept until a minute passes without a late answer;
while the server is silent it is 50 ms. Past it the entry keeps zeroes, or a link its own facts. The shared stuck mark
is neither set nor cleared, so a copy or an Undo keeps its 5 s. One mount holds at most two row passes in a
backend, each until it really returns. A late pass reads the rows again with a 5 s silence limit between
answers, then verifies that the filesystem answers. An idle automount trigger inode provides no such proof.
Recovery clears the silent mark and can raise the wait to twice the longest observed gap, capped at
5 s. Continuous progress can take more than 5 s overall. A read refused because both slots were
occupied is rechecked when a slot is released if the listing still needs it. Recovery compares the
answer with the published facts. A refresh covers overlapping windows and sort passes on the same
mount, and a new miss can request another one. A quick answer beside a pass that is still out can come
from a cache, so it leaves the silent mark in place. The same reader serves size, date and
created sorts, tags and emblems. The walk of a folder with a server below it needs none: it asks for the mount point
with `AT_STATX_DONT_SYNC`, which sends nothing. A search's link targets are left to its own probes there too, so a
link on one server into a silent second one holds nobody. Search and Recents rows are read again with the next window.
`contentsaway.rs` holds the requests behind a contents read, as the listing gate does for a folder, and
a list or a new search lets the read go unless an action on unnumbered rows waits behind it.
Copies, moves and the menu's Trash check remote sources through `sourcereads.rs`. Up to two readers per mount
and device share a queue of up to 32 pending checks. A second reader can check a responsive sibling while
the first path is still blocked, even if the first job is still waiting for its result. A full queue returns
a busy message. Cancel or a waiter dropping removes its queued check immediately. In-flight checks only read
and drop late answers. The readers exit when their last batch and check are done.

A copy or move waits for an answer or Cancel or quit. Menu Trash has a 5 s wait for a reader and a separate 5 s
silence limit once its check starts. A queue timeout reports the delay without marking the mount stuck. These
checks probe even when another request marked the mount stuck. Cancel frees the destination for a copy from a
responsive source. A cancelled move does so only before any file lands. Once files land, `close_cancelled`
finishes them first and can wait for the server. Once four size passes are held on a mount, a further copy shows
no total. A server that goes silent in the middle of a file still holds that copy.

A rename is journaled from the successful final lookup at its new name. If that lookup fails, `renamelanded.rs`
asks eligible remote filesystems for fresh metadata and compares the device, inode, kind, size, modification
time and birth time where available. Flea declines recovery on FUSE drives such as SSHFS and GVfs after a
failed final lookup. They can supply stale attributes or give a replacement the original item's inode number.
A refused recovery returns the `journal` error with the new name. A pause that ends before the
final lookup may go unnoticed. An answered retry clears the stuck mark for its mount.
A Taildrop, LocalSend or AirDrop job looks at its files before its program starts (sizes, identities, the check of the
selection and, for Taildrop and LocalSend, is it a folder) through `printtool::asked`: every look is a call of
its own with the 5 s silence limit, and Cancel ends the wait without marking the mount stuck.
A send that fails before every identity is read keeps none of them, so Retry sends its whole list and reads them again.

---

Navigation: [architecture index](README.md),
[load-bearing rules](../../AGENTS.md#the-seven-load-bearing-rules).
Source paths in this reference are relative to the repository root.
