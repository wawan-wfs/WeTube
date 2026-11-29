# Collection archive and queue management
- Bounded offline playlist-only archive with explicit export/restore, strict schema and transaction, no overwrite, 10k-entry tested roundtrip, no credentials/settings fields. Restore creates copies; plaintext; remote linkage not restored.
- Local-history metadata hydration for exact placeholder IDs. No provider call.
- Stable-occurrence queue controls: copy links in order, explicit 200-entry window save, token-guarded trim upcoming.
- 79 portable Rust tests PASS; SQLite 7/7, FFmpeg, geometry 160/160, visual validator 11/11 PASS. Native typecheck timed out in dependency compilation; visual acceptance, linked execution and live provider remain open. No deployment.

CI 46244986992: 114 passed, 1 failed, 20 ignored (Windows loopback fixture WSA10035). Accepted socket explicitly blocking; existing deadlines and assertions retained. 79 portable tests PASS after correction; Windows retest pending.
