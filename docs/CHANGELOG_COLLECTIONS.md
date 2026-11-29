# Offline collection feature completion

- Import explicitly selected UTF-8 text files containing public video URLs or IDs into a new local playlist, or append to an existing local playlist.
- Validate complete input before writing, bound input size and counts, deduplicate, and commit atomically.
- Copy canonical links for an entire local playlist; duplicate local playlist metadata and order without changing the source. Invalid legacy rows fail explicitly.
- Replace unavailable account history control with a local-history shortcut and documented Takeout import. No live account sync or authorization bypass.
- Local tests: 70 portable Rust PASS, 2 ignored; SQLite and FFmpeg probes PASS, 160 geometry and 11 evidence validator tests PASS. Native typecheck attempt timed out during dependency compilation; Windows candidate acceptance pending.
