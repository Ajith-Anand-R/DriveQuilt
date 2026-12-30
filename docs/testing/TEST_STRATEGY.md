# Test Strategy

DriveQuilt prioritizes **data safety, provider correctness, security, and recovery** over raw test count.

## Testing Pyramid
1. **Unit Tests (fast, deterministic):** Domain invariants (`VirtualPath`, pool scoring, error mapping, conflict resolution, crypto chunk framing).
2. **Property-Based Tests (`proptest` `1.12.0`):** Hostile paths, Unicode normalization, chunk boundaries, quota arithmetic overflow checks, encryption round-trips.
3. **Provider Contract Tests (`drivequilt_testkit`):** Shared conformance suite run identically against `memory`, `local_fs`, `wiremock`-backed HTTP/cloud mocks, and optional live sandbox accounts.
4. **Integration & Recovery Tests:** Multi-crate flows including simulated crashes, dropped connections, expired tokens, corrupted `.part` artifacts, and SQLite WAL recovery.
5. **Security & Fuzz Tests (Phase 9):** Path parser fuzzing, loopback auth bypass tests, log-redaction assertions, `cargo-audit`, `cargo-deny`.
6. **Performance Benchmarks (`criterion` `0.8.2`):** Executed in `--release` on documented reference hardware.

## Tooling
- Runner: `cargo nextest` (`0.9.154`) locally / `cargo test --workspace` in CI.
- Coverage: `cargo llvm-cov` (`0.9.4`) targeting ≥ 80% on critical core/transfer/pool/crypto crates.
