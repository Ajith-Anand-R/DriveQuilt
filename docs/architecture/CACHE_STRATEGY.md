# Cache Strategy

## Design Goals
- Keep idle memory low and disk footprint bounded by explicit user-configurable limits.
- Never silently cache sensitive encrypted plaintext to disk without opt-in and cleanup rules.

## Cache Tiers

| Tier | What Is Stored | Default Cap | Eviction Policy |
| --- | --- | --- | --- |
| Metadata DB (SQLite) | Directory trees, sizes, hashes, quotas | Unbounded (compact; ~150–300 MB per 1M rows est.) | Explicit account removal / vacuum |
| In-Memory Metadata/UI Cache | Visible virtualized rows + optional `moka` cache (only if profiling justifies) | `< 16 MB` target | Sliding window / bounded TTL+capacity LRU |
| Thumbnail Cache | Downscaled preview images (optional, Phase 5/8) | `256 MB` configurable | LRU by last access |
| Streaming Chunk Cache | Byte-range blocks for smooth media seeking (Phase 8) | `512 MB` configurable | LRU; purged on stream close for encrypted items |
| Staging Temp Dir | `.part` download files during transfers | Disk free-space guarded | Removed on completion/cancel/startup GC |

## Consistency

- Directory listings use stale-while-revalidate: render cached SQLite entries immediately (`< 16 ms` target), then refresh incrementally via provider delta cursor (`change_cursor`) or background listing.
- Cache entries for encrypted files are purged immediately on cancel/lock; plaintext previews require explicit user toggle.
