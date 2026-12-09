## Preview worker

**The window decodes no picture the user opened.** Every picture Quick Look and the preview pane
draw from a file goes to `flea-gui --preview-worker`
(`crates/flea-gui/src/g2/quick_look_overlay/jail/`), a copy of the GUI binary run inside bubblewrap. It loads every
decoder once, then forks one confined child per picture, the way the thumbnail worker does for
videos. The window links no decoder library and loads none for a preview, which `crates/flea-gui/tests/e2e_gui/g2_pv1_jail.rs`
checks against the binary's `DT_NEEDED` list and its own `/proc/self/maps` before and after every kind decodes. The one
decoder in the window's maps is libpng16, which libfontconfig's libfreetype links for colour glyphs; no previewed
file reaches it.

**One worker per window, started on demand.** The first picture, or a timer one second after the
first frame, starts it under the same bwrap words as the other GUI helpers (`media_preview::sandbox::jail`),
with the executable bound read-only at `/flea-preview` and nothing else of the user's. Right after
`READY` it loads the decoders in the worker itself (libturbojpeg, libheif, and the font database
SVG text needs), one per pass of its serve loop with no request waiting and no child running (`forkjail::serve_idle`), then returns the
warm-up's freed memory with `malloc_trim`, so every child starts with them. A request that arrives
meanwhile waits for one step at most, and its job first loads the one decoder it needs, since the
confined child could not load it. bwrap's `--die-with-parent` is
`PR_SET_PDEATHSIG`, which fires when the starting thread ends, so every worker is started from one
thread (`flea-preview-owner`) that lives as long as the window. A worker that dies is started again
on the next picture; three deaths within a minute stop the restarts for the session.

**One job sees one file and answers in sealed memory.** The window opens the file itself
(`regfile::open_regular`, so a FIFO or a device never blocks it) and passes the descriptor with a
reply socket over `SCM_RIGHTS`, with a 9-byte request naming the mode and the target size. The
child confines itself with `src/forkjail.rs`, the code the thumbnail worker uses, keeping only
its input and reply, with `RLIMIT_CPU` 30 s and `RLIMIT_AS` 4 GiB, the Landlock write ruleset and
signal scope, and the seccomp filter. It decodes, writes the frames into a memfd (`FLPX`, a frame
count, 16 bytes per frame, then BGRA rows) and seals it against shrinking, growing and writing
before it sends it. The window refuses a memfd without those seals, a frame larger than the target,
more than 4096 frames, or a size that does not match the frame table, before it copies a byte.
The child writes the pixels on up to four threads in 1 MiB pieces. A sealed answer that passes these
checks is drawn as soon as it arrives; the window does not wait for the child's exit verdict.

**A picture nobody wants is ended at once.** The window polls its reply socket in 20 ms slices and
drops it when the selection moves on. The worker polls every reply descriptor beside the
children's pidfds; a cancel byte (`C`) or a hang-up kills the child of a caller that left, and the
`X` verdict follows only after the child is reaped. A child still running after 15 s is killed too,
and the card says it could not read the file.

**An animation streams.** An animated GIF or WebP is decoded on the child's main thread while a
writer thread sends what is ready. For `First`, frame 0 leaves alone as a `LEAD` memfd the moment it
decodes, and the card draws it. Every frame, frame 0 included, then follows in `CHUNK` memfds of at
least 2 MiB of pixels each, in order, and `END` closes the animation; each chunk carries the same
layout and passes the same checks as a whole answer, and the sum is held to one answer's frame and
byte bounds. The window copies each chunk on a `flea-preview-rest` thread while the child decodes
the next, for as long as the card still holds the lead. The `Sharp` request for the same file and
size claims the whole animation from that thread, waiting for `END` if it has not arrived, so the
animation is decoded once. A lead the window lets go ends the copy and drops the socket, which
kills the child.

**Modes.** `First` is the card's first picture. A JPEG goes through libturbojpeg's DCT scaling at
one eighth-step above the smallest scale that covers the drawn size, decoded as RGB, then the
Catmull-Rom reduction to BGRA, then its EXIF orientation; without libturbojpeg it falls back to the
full decode inside the pixel bound. An opaque HEIC or AVIF that shrinks is decoded by libheif as
interleaved RGB and reduced straight from libheif's plane, with no source-sized RGBA copy and no
alpha passes; the held bytes match the RGBA path's.
`Sharp` is the full-source refinement. `Vector` and `CompressedVector` are SVG and SVGZ, `Heif` is
HEIC and AVIF through libheif, and `Picture` is TIFF and ICO through the host rasterizer. The
worker never learns the file's name, only the mode's.

**A request that would repeat a decode is answered without one.** For every kind but PNG and JPEG,
`First` and `Sharp` run the same decode, and a host-decoded mode (`Vector`, `CompressedVector`, `Heif` or `Picture`) is
asked for once per stage with the same request, so the worker marks those answers final
(`PIXELS_FINAL`, `Z`). The window keeps the last few of them weakly, keyed by the file's identity
(device, inode, size, modification and change times), the drawn size and the mode, and answers the
matching `Sharp` request, or the host-decoded repeat, with a copy, so the two images never share a
sprite-atlas entry. A picture the window already let go, another size or a changed file is decoded
again.

**No sandbox means no picture.** When bubblewrap is missing or cannot start, every picture answers
`NoSandbox` and the card shows the existing "Preview sandbox unavailable." sentence. There is no
in-process fallback, which `crates/flea-gui/tests/e2e_gui/g2_pv1_jail_closed.rs` checks with an empty `PATH`.

**Tests.** Unit tests decode in process through `jail::worker::decode_open`, the function the child
runs. The integration suites point the client at the built binary with `jail::use_worker`, so they
exercise the real worker and its sandbox. The `g2_pv1_jail` suites return early on a host where
bubblewrap cannot unshare its namespaces, with a skipped line that `--nocapture` shows; `g2_pv1` has no
such check, so the PKGBUILDs run it only on a builder with namespaces.
