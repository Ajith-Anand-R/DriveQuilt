# Phase 6 Execution Plan — Smart Storage Pooling & Duplicate Detection

> **Status:** Planned — **DO NOT START until project owner approves Phase 5 completion.**

## Scope & Open-Source Reuse
- **Rclone Union Policies (`MIT`, algorithm port to pure Rust — zero Go dependency!):** Port `create` / `action` / `search` placement policies (`epff`, `epmfs`, `mfs`, `lfs`, `eplfs`, `epall`, `ff`, `rand`) into new `crates/drivequilt_pool`.
- **Real Local Disk Quota:** Reuse `fs4` or `sysinfo` (`MIT`) so local HDD/USB/SSD roots report real free/total space instead of `Unknown`.
- **Spacedrive Content-Identity Dedup (conceptual reuse, post-`2026-03-24` Apache-2.0):** Query `entries` grouped by `size_bytes > 0` (`HAVING COUNT(*) >= 2` — already indexed in Phase 3!), compute fast `blake3-partial` fingerprint, then confirm true duplicates with full `blake3` before recommending cleanup.

## Ordered Implementation Steps
1. Wire real OS disk free/total space into `LocalFsProvider::quota()`.
2. Create `crates/drivequilt_pool`:
   - `PoolMode::{Namespace, IntelligentPool, Protection}` (never split single files across unrelated providers by default!).
   - Union policy router (`mfs`, `epmfs`, `lfs`, `eplfs`, `epff`, `ff`) + shared-quota deduplication guard.
   - `Protection` mode enqueuing redundant `TransferOpKind::Replicate` jobs through `drivequilt_transfer`.
3. Duplicate Finder CLI & Desktop view (zero auto-delete; explicit user confirmation).
4. Benchmarks & unit/integration tests for placement fairness, disk-full fallback, and duplicate detection.
