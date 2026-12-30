# Storage Router

The Storage Router (`drivequilt_pool`, Phase 6) selects target accounts/providers for incoming writes according to the active operating mode and user-defined policies.

## Routing Inputs

- **File metadata:** name, extension, MIME guess, exact byte size (when known)
- **Active mode:** `Namespace` (manual), `IntelligentPool`, or `Protection`
- **Account snapshot:** online/health status, real free space (with safety reserve!), quota confidence, provider capabilities (max file size, write support), user priority weight, recent EWMA throughput, failure rate
- **Constraints:** user include/exclude rules, residency tags (e.g., `local-only`, `no-cloud`), independent failure-domain requirements for Protection Mode

## Routing Algorithm (Intelligent Pool Mode)

1. **Filter eligible accounts:** online, writable, `max_file_size >= file_size`, `free_space - safety_reserve >= file_size`, matches user tags/rules, not in cooldown/rate-limit backoff.
2. **Score candidates (transparent & explainable):**
   - Capacity headroom (avoid pushing any free tier to 100%)
   - User priority preference (`pinned`, `preferred`, `normal`, `overflow`)
   - Recent transfer throughput & reliability score
   - Keep related folder contents co-located when configured (reduces scatter)
3. **Explain decision:** Emit a structured `RoutingDecision { chosen_account, reason, rejected_candidates }` persisted with the transfer job so users always understand *why* a file went where it did.
4. **No eligible destination:** Return explicit `NoEligibleDestination` with per-account rejection reasons (e.g., `Google Account 1: below 500 MB reserve`, `OneDrive: offline`). Never fall back to splitting a file automatically.

## Failure-Domain Awareness (Protection Mode)

Replication targets must span **distinct failure domains** (e.g., `local_disk` + `google_drive`, or `alpha_cloud` + `b2`). Placing two replicas on the same physical disk or the same Google account does not satisfy a 2-copy Protection policy and triggers a clear warning.
