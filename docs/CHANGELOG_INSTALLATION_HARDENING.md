# Installation hardening and archive inspection

- Reject junctions/symlinks in the destination, existing ancestors and known managed files; no shared parent deletion. Mandatory Windows layout evidence now includes junction rejection and exact reason logs.
- Read-only Inspect archive control in Library and Settings, with counts and strict validation before a user chooses restore; existing collection unchanged. Added portable corruption/inspection test.
- 82 portable Rust tests PASS, 7 installer contract tests PASS, 160 geometry PASS, 11 visual validator PASS, full native Linux all-targets typecheck PASS. Real Windows installer and visual acceptance remain pending. No deployment.
