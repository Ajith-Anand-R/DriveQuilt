# Provider Contract Tests

Every storage provider adapter must pass the shared `drivequilt_testkit` conformance suite before being marked ready:

1. Create, read, overwrite (with explicit flag), and delete a small file.
2. Empty file (`0` bytes) round-trip.
3. Multi-chunk file larger than streaming buffer boundary.
4. Range read (start, middle, end, past-EOF handling) where `range_read` capability is advertised.
5. Nested directory creation, listing, pagination, and missing-path error mapping (`NotFound`).
6. Special filenames: spaces, Unicode (CJK, Indic scripts, accents, emoji), punctuation.
7. Same-account copy and rename (or explicit `UnsupportedCapability` fallback).
8. Quota reporting contract (never panics; marks shared/unavailable honestly).
9. Cancellation mid-stream leaves no corrupted committed target.
10. Unsupported operations return typed `UnsupportedCapability` — never panic or fake success.
