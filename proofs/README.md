# Formal checks

Run from the repository root with Kani 0.69.0 (CBMC 6.11.0) and
Verus 0.2026.12.27.fb52791 (bundled Z3 4.16.0).

~~~sh
cargo kani -p flea --lib -Z stubbing -Z unstable-options --harness-timeout 30s -j 2
cargo kani -p flea --bin flea -Z stubbing -Z unstable-options --harness-timeout 30s -j 2
verus --num-threads 1 proofs/verus/glob.rs
~~~

Kani checks the real Rust functions. The harnesses state their input bounds.
The placement proof supplies symbolic answers for destination review and the
replacement guard. The short ASCII search and quote scanner use the
byte-search contracts of their memchr calls to avoid hardware detection.
One Trash match proof replaces the stamp parser with arbitrary readable times
and a refused stamp. Two others run the real parser.
Kani also checks the ASCII KMP loop and the packed '?' matcher directly.

The Verus proof checks soundness, completeness, shortest-prefix selection,
and termination at arbitrary input lengths for the scalar fallback in
[src/ui_logic_listing_filter/matcher/glob.rs](../src/ui_logic_listing_filter/matcher/glob.rs).
The executable body follows the source at
f3246785636126346f123dbaa048859f7d2a9263, omitting test step counters and
spelling Option::filter as a guarded match. Update the proof with any change
to that loop.
