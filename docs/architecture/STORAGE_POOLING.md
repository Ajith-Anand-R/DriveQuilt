# Storage Pooling Modes

Alpha Nexus offers **three explicit modes**, keeping every ordinary file intact on a single provider unless replication is requested.

## 1. Namespace Mode (Default / Manual)
- Every connected account appears as an independent root under `/accounts/<label>/`.
- User explicitly chooses the exact destination for every upload or copy.
- Zero magic, zero surprise placement, maximum predictability.

## 2. Intelligent Pool Mode
- User groups chosen accounts into a named pool (e.g., `Personal Pool`) with per-account safety reserves (e.g., keep 1 GB free on Google accounts shared with Gmail/Photos!) and priority weights.
- On write, the Storage Router selects **one** optimal destination account for the intact file.
- Pool view merges folder trees logically while showing a subtle provider badge on every file so physical residency is never hidden.
- Portable manifest export tracks `pool_path -> (account_id, native_id/path)` so mappings survive local DB loss.

## 3. Protection Mode
- User assigns a redundancy policy (e.g., `min_replicas = 2`, `distinct_failure_domains = true`) to important folders or pools.
- Writes replicate the intact file to independent providers (e.g., Alpha Cloud + Backblaze B2, or Local HDD + Google Drive).
- Background verification monitors replica presence, checksum health, and offline windows, displaying `Healthy`, `Degraded`, or `Syncing`.

## Policy on Cross-Provider File Splitting (Chunking)
- **Disabled by default.** Splitting single files across unrelated free cloud accounts multiplies failure probability, breaks native previews, and risks permanent loss if any one account is suspended or rate-limited.
- If ever explored in a future post-v1 phase, chunking must be strictly opt-in, restricted to compatible destinations, and backed by durable manifests, per-chunk checksums, and standalone recovery CLI tools.
