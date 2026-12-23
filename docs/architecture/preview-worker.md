## Preview worker

**The window decodes no picture and parses no PDF the user opened.** Every picture Quick Look, the preview pane and a
Markdown document draw from a file, and every PDF page, goes to `flea-gui --preview-worker`
(`crates/flea-gui/src/g2/quick_look_overlay/jail/`), a copy of the GUI binary run inside bubblewrap. It loads decoders on demand
and forks one confined child per picture, the way the thumbnail worker does for
videos. The window links no decoder library and loads none for a preview, which `crates/flea-gui/tests/e2e_gui/g2_pv1_jail.rs`
checks against the binary's `DT_NEEDED` list and its own `/proc/self/maps` before and after every kind decodes. The one
decoder in the window's maps is libpng16, which libfontconfig's libfreetype links for colour glyphs; no previewed
file reaches it.

**One worker per window, started on demand.** Resting the cursor on an image or PDF row for 200 ms
after moving it starts the worker in the background. The first picture starts it directly if
needed. An untouched window or a rest on any other row leaves it stopped. The worker uses the
same bwrap words as the other GUI helpers (`media_preview::sandbox::jail`), with the executable
bound read-only at `/flea-preview` and nothing else of the user's. After `READY` it waits for jobs.
The first raster, HEIF, or SVG request loads libturbojpeg, libheif, or the SVG font database,
respectively, in the worker. It returns freed warm-up heap pages with `malloc_trim` once per
group before forking the confined child, which inherits what it needs. bwrap's `--die-with-parent` is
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

**A PDF is one child for as long as the document is open.** The window opens the file, passes it with a
one-byte request, and keeps two sockets: the channel the child answers on, and a control socket whose
closing makes the worker kill the child whatever it is doing. The worker loads Poppler, cairo and the font
tables once, by drawing one line of built-in text, and every later child inherits them. The child
(`jail/pdf.rs`) opens the document, says how many pages it has, then answers one question at a time: a
page's size in the message itself, a page's pixels as a sealed `FLPX` memfd written straight from cairo's
surface, or its text and boxes as a sealed memfd. The window (`doc_preview/pdf_jail.rs`) computes the raster
size itself and refuses a page of any other size, text whose boxes do not match its letters, a size that is
not finite and a document claiming more than a million pages. A child has `RLIMIT_CPU` 120 s over its whole
life and `RLIMIT_AS` 4 GiB; the window waits 30 s for any one answer, then hangs up. A child that died is
replaced by the next question, from the file the window still holds, so a long session outlives the CPU
limit. A document whose font is not embedded is drawn with the system's fonts; a font installed only in the
user's home is not visible in the sandbox.

**A Markdown document's picture is drawn at its own size, inside caps.** `markdown/contained.rs` follows the
file's links and opens it only when it lives under the document's real folder. The child (`jail/art.rs`,
drawing with `markdown/drawn.rs`) refuses a header past 64 Mi pixels before it decodes, reduces a still past
16 Mi pixels and keeps its natural size, lets an animation hold 256 MiB in at
most 4,096 frames, what one answer carries, and otherwise stands it on its first frame, and holds an SVG to
4 MiB of text and 16 Mi pixels, with no file of the user's reachable from its `<image>`. One document's pictures hold 1 GiB before the rest are drawn at 1 Mi pixels, and 2 GiB before no
more are drawn. A figure's or a formula's SVG, which the figure helper wrote, is drawn in the window under
the same SVG caps.

**No sandbox means no picture and no page.** When bubblewrap is missing or cannot start, every picture and PDF answers
`NoSandbox` and the card, a PDF's through `PdfView::fail_sentence`, shows the existing "Preview sandbox
unavailable." sentence. There is no in-process fallback, which `crates/flea-gui/tests/e2e_gui/g2_pv1_jail_closed.rs` checks with an empty `PATH`.

**Tests.** Unit tests decode in process through `jail::worker::decode_open`, the function the child
runs; a PDF's and a Markdown picture's child loop runs on a thread there, over the same sockets and memfds. The integration suites point the client at the built binary with `jail::use_worker`, so they
exercise the real worker and its sandbox. The `g2_pv1_jail` suites return early on a host where
bubblewrap cannot unshare its namespaces, with a skipped line that `--nocapture` shows; `g2_pv1` has no
such check, so the PKGBUILDs run it only on a builder with namespaces.
