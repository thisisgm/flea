# Flea 0.6.1

- Shorten the Sinhala `Swap panes` shortcut label so the Keyboard Shortcuts sheet stays within its column width budget with newer Noto Sans Sinhala font metrics (`noto-fonts` 2026.12) (#869).
- Scan and sum every `[heap]` VMA in `/proc/self/maps` and `/proc/self/smaps` in `src/heap_tests.rs` so heap reclamation checks handle split `[heap]` mappings on glibc 2.43+ AArch64 systems with transparent huge pages (#869).
- Allow single-LSB (`+/- 1`) rounding tolerance in Quick Look JPEG full-source reuse checks while keeping strict length and bounded-frame separation assertions so package checks pass on x86_64 processors with AVX2 and FMA (#869).
- Synchronize the mock systemd socket thread and separate test probe budgets from the 50 ms production timeout in `app_scope` tests so loaded multi-core builds do not race probe authentication (#871).
