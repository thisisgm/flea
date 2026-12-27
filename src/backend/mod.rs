mod actionmanifest;
mod actionpreview;
mod actionrun;
mod actions;
pub mod birthtime;
mod findnames;
mod findnormalizer;
mod jobdrive;
mod jobevents;
mod jobs;
mod jobstart;
mod jobview;
mod jobwork;
pub mod linkheld;
pub(crate) mod locale;
mod paritysort;
mod peekdetail;
mod rclone;
mod rcloneenv;
mod rclonefolders;
mod rclonelog;
mod rcloneproc;
mod rclonerun;
pub(crate) mod statx;

pub mod aliases;
pub mod appicon;
pub mod archive;
pub mod archiveenc;
pub mod archivefree;
pub mod archivelist;
pub mod archiveops;
pub mod archivepass;
pub mod archivereq;
pub mod archivespec;
pub mod archivework;
pub mod extclass;
mod extractindex;
mod extractprogress;
mod extractrun;
pub mod filter;
#[cfg(test)]
mod filter_tests;
pub mod fsinfo;
pub mod fsinforeq;
pub mod fsname;
#[cfg(test)]
pub(crate) mod gitfixture;
pub mod gitprobe;
pub mod gitreq;
#[cfg(test)]
mod gitreq_process_tests;
pub mod gitstatus;
pub mod gvfsroot;
pub mod listing;
pub mod mime;
mod mimelookups;
pub mod nearby;
pub mod nearbyrows;
mod nearbytool;
pub mod netfs;
pub mod networkaddress;
pub mod outline;
// Settings > Plugins; see docs/protocol.md "plugins".
pub mod durable;
pub mod icons;
pub mod pluginadd;
#[cfg(test)]
mod pluginadd_tests;
#[cfg(test)]
mod pluginbound_tests;
pub mod pluginfs;
pub mod plugingit;
pub mod pluginhost;
mod pluginops;
mod pluginpreview;
#[cfg(test)]
mod pluginpreview_tests;
pub(crate) mod pluginruntime;
#[cfg(test)]
mod pluginruntime_tests;
pub mod plugins;
#[cfg(test)]
mod plugins_tests;
#[cfg(test)]
mod pluginsafe_tests;
mod pluginshelf;
#[cfg(test)]
mod pluginsource_tests;
#[cfg(test)]
mod rev2_st2_tests;
#[cfg(test)]
mod rev3_st2_tests;
#[cfg(test)]
mod rev4_st2_tests;
pub use flea::backend::rastertemp;
pub mod exiffacts;
pub mod imageformats;
pub mod imagesize;
pub mod regfile;
pub use flea::imagesvg;
pub mod dirsize;
pub mod dirsizereq;
pub mod imagevector;
pub mod kind;
pub mod linecount;
pub mod listpaths;
pub mod viewerpaths;
// Issue 144: a remote list scans off the event loop; see src/backend/listwork.rs.
pub mod events;
pub mod fuzzy;
pub mod gvfslist;
pub mod inbox;
pub mod listwork;
pub mod scan;
pub mod unmount;
pub mod wake;
// The path bar's folder jump; see docs/protocol.md "jump".
pub mod jump;
// A drop target's device, stat'd off the loop; see docs/protocol.md "devs".
pub mod answersizes;
pub mod codereq;
pub mod compare;
pub mod contents;
mod contentsreq;
pub mod devsreq;
mod htmlcache;
mod htmldeps;
pub mod htmlreq;
mod htmlsandbox;
pub mod journalgate;
pub(crate) mod lazy;
pub mod localsend;
pub mod mediaprobe;
pub mod menu_actions;
mod menu_many;
pub(crate) mod menu_registry;
mod menu_registry_work;
mod menu_slot;
#[cfg(test)]
#[path = "menu_snapshot_names_tests.rs"]
mod menu_snapshot_names_tests;
mod menucontents;
mod menudelete;
mod menufacts;
mod menuproperties;
#[cfg(test)]
mod menuproperties_tests;
pub mod meta;
pub mod metareq;
mod metarow;
pub mod metasort;
pub mod model3d;
mod model3dadmit;
mod model3dcache;
pub mod model3dreq;
pub mod officepdf;
pub mod ordering;
pub mod owner;
pub mod pdfcopy;
pub mod peek;
pub mod permissions;
pub mod picker;
pub mod proto;
mod providers;
pub(crate) mod renamework;
pub mod rowguard;
pub mod rows;
pub mod search;
mod searchbits;
mod searchblocks;
mod searchdelta;
pub mod searchhold;
pub mod searchindex;
mod searchjobs;
mod searchmatch;
mod searchnames;
pub mod searchpatch;
mod searchprior;
mod searchread;
mod searchremap;
pub mod searchreq;
mod searchrowcache;
mod searchrowinodes;
pub mod searchsession;
pub mod searchtags;
mod searchtypo;
pub mod searchwalk;
#[cfg(test)]
pub(crate) mod searchwalkhold;
mod searchwalkread;
pub(crate) mod searchwatch;
mod searchwatchpump;
pub mod sgr;
pub mod shebang;
pub mod sort;
pub mod sortkey;
pub mod state;
#[cfg(test)]
pub(crate) mod tagreadprobe;
pub mod trashbrowse;
pub mod trashdelete;
pub mod trashland;
pub mod trashmanifest;
pub(crate) mod trashthumb;
pub(crate) mod trashthumbcache;
mod tuifolders;
mod walkmounts;
mod windowreq;
// Dolphin-compatible file tags in user.xdg.tags, read per viewport row and never swept.
pub mod filegen;
pub mod jail;
pub mod md5;
mod menutags_io;
mod menutags_states;
pub mod run;
pub mod sandbox;
pub mod shelfdrop;
pub mod tags;
mod tagsedit;
pub mod tagsreq;
pub mod tagsundo;
pub mod thumbargv;
pub mod thumbbind;
pub mod thumbcache;
pub mod thumbspec;
pub mod timing;
// The bounded reap kill_tree ends a jail with, so a child the kernel holds never holds a caller; see jail.rs.
pub mod child;
pub mod jailreap;
pub mod thumbdefer;
pub mod thumbreq;
pub mod thumbs;
pub mod tiffbudget;
// Test-only: a request wider than the pool's queue waits for a worker rather than being answered empty.
#[cfg(test)]
mod thumbdefer_tests;
pub mod thumbwrite;
// The pre-linked image thumbnailer and its backend link; see docs/architecture/thumbnail-worker.md.
pub mod imgthumb;
// The pre-linked video thumbnailer and the backend's link to it; see AGENTS.md "Thumbnail worker".
pub mod thumbworker;
pub mod workerlink;
// File operations and the undo journal they record into.
pub mod collide;
pub mod collidelink;
pub mod combine;
pub mod convert;
pub mod convertbatch;
pub mod fatnames;
pub mod merge;
pub mod mergeapply;
pub mod pagerange;
pub mod pasteimage;
pub mod printconvert;
pub mod printing;
pub mod printreq;
pub mod printtool;
// Quick Look's font page: the facts from the font's tables and the sample job; see src/backend/fontinfo/render.rs.
pub mod bulkrename;
pub mod copyfile;
pub mod copymanifest;
pub mod copynode;
mod copyread;
mod copystage;
mod copysweep;
pub mod fontinfo;
pub(crate) mod homerestore;
pub mod hometrash;
pub mod iomount;
pub mod manifestdir;
pub mod mountinfo;
pub mod movebatch;
mod newfolder;
pub mod ops;
pub mod opscancel;
pub mod opsdispatch;
pub mod opsname;
pub mod opsreq;
pub(crate) mod renamecompat;
pub(crate) mod topdirtrash;
pub mod trash;
pub(crate) mod trashdate;
pub mod undo;
pub mod undocodec;
mod undorebase;
pub mod undoshare;
mod undostage;
pub mod unheld;
// The image flasher's backend: eligibility, probe, write loop and helper.
pub mod flash;
pub mod flashdesc;
pub(crate) mod flashdisk;
pub mod flasheject;
pub mod flasheligible;
// Test-only: the fake /sys trees the flasher tests share.
#[cfg(test)]
pub(crate) mod flashfake;
// Test-only: the disk chains the system, a swap and a mount rest on.
#[cfg(test)]
mod flashdisk_tests;
// Test-only: the write loop, verify and wipe against an O_DIRECT target.
#[cfg(test)]
mod flashdirect_tests;
pub mod flashhelper;
pub mod flashimage;
pub(crate) mod flashio;
pub mod flashmeter;
pub mod flashop;
pub mod flashpipe;
pub(crate) mod flashpump;
// The bench seam exists only with the flash-test-seam feature, so a release build holds no symbol of it.
#[cfg(feature = "flash-test-seam")]
pub(crate) mod flashseam;
pub mod flashslot;
pub mod flashverify;
pub mod flashwrite;
pub(crate) mod flashzstd;
pub mod xxh64;
// Test-only: per-thread work counters the shared journal's count tests read.
#[cfg(test)]
mod undocost_tests;
#[cfg(test)]
pub(crate) mod undoprobe;
// Test-only: per-thread work counters the paste cost test reads.
#[cfg(test)]
pub(crate) mod opsprobe;
// Test-only: the work one paste of many small files costs.
#[cfg(test)]
mod opscopymany_tests;
#[cfg(test)]
mod undostage_tests;
// Test-only: a kernel network mount's EINVAL on RENAME_NOREPLACE, routed to a plain rename and never a copy.
#[cfg(test)]
mod renamecompat_tests;
// Test-only: a program's execute bit through a copy and the two moves the ops run.
#[cfg(test)]
mod copyexec_tests;
// Test-only: the closing progress line a paced transfer sends after its last item.
#[cfg(test)]
mod transferclose_tests;
// Test-only: a copied file or new folder takes its name only whole, a quit cancels at the door, and dead siblings are swept.
#[cfg(test)]
mod copystage_tests;
pub mod link;
pub mod redo;
// The open listing's directory, watched so an outside change reaches the client; see docs/protocol.md "changed".
pub mod watch;
// The walk over a buffer of inotify events, shared by both watches.
pub mod inotifyburst;
// The thread behind the peek watch, stoppable by its owner.
pub mod peekpump;
// The directories the columns view peeks at, watched the same way; see docs/protocol.md "changed".
pub mod peekwatch;
// Network folders inotify cannot see, re-statted at a named interval for the open folder only.
pub mod watchpoll;
// The system clipboard for files: set, get, clear and watch beside the request loop.
pub mod clipreq;
// Test-only: the failing-first manifest behaviour for undo of a failed tree copy.
#[cfg(test)]
mod undomanifest_tests;
// Test-only: the copy manifest under a failing filesystem, each cap in a re-executed child.
#[cfg(test)]
mod manifestfsize_tests;
// Test-only: hard rule 9's sandbox root, so no destructive test names a path outside one.
#[cfg(test)]
pub mod testdir;
// Test-only: bounded inode-reuse attempts and an asserted replacement identity on every filesystem.
#[cfg(test)]
mod inodereuse;
// Test-only: the fifo, writer and bound every hang test shares.
#[cfg(test)]
pub mod fifotest;
// Test-only: the one probe that says whether this box can actually run the bwrap jail.
#[cfg(test)]
pub mod sandboxprobe;
// Test-only: the host's process table, so a test can follow a jailed child and everything below it.
#[cfg(test)]
pub mod procwatch;
// Test-only: holds one path's directory read or mode stat, so a test can prove which thread made the call.
#[cfg(test)]
pub mod scanhold;
// Test-only: keeps the deliberate worker panics quiet without any test swapping the process-wide hook.
#[cfg(test)]
pub mod quietpanic;
// Test-only: holds a child's reap as an uninterruptible sleep would, so kill_tree's bound is pinned.
#[cfg(test)]
pub mod reaphold;

#[cfg(test)]
pub mod renametiming;

pub mod dirsizewatch;
pub mod dirsizeworker;
// The decode-free RAW container walker: the largest embedded JPEG preview plus EXIF facts.
pub mod previewraster;
pub mod rawbmff;
pub mod rawembed;
pub mod rawexif;
pub mod rawnote;
pub mod rawpreview;
pub mod rawraf;
pub mod rawtiff;

#[cfg(test)]
mod jobtests;

#[cfg(test)]
#[path = "tree_outline_tests.rs"]
mod tree_outline_tests;
