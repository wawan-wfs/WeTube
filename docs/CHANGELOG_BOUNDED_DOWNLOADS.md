# Bounded download dispatcher and WFS installer baseline

- WFS installer e88efebc verified by CI 46248368649: 126 Windows tests and eight mandatory reports PASS; junction gate from cf566fb0 remains pending.
- FIFO dispatcher admits up to three running transfers; waiting items have no sleeping worker thread. Session pause/resume, immediate queued cancellation, terminal/worker-creation error handling.
- Atomic clean retry validates eligibility before rotating durable identity; existing partial files remain. Dependency waitlists separated, bounded and deduplicated; failure explicitly reports abandoned unstarted requests.
- Downloads UI exposes waiting/active counts and admission state. 86 portable Rust tests PASS, strict Hybrid Local CI and native all-targets typecheck PASS; 160 geometry/11 visual validator/seven installer contract tests PASS. Native linked execution and actual visual/provider acceptance not tested. No gate changes or deployment.
