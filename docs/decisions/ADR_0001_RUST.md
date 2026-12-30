# ADR-0001: Rust (Edition 2024) as Core Language

- **Status:** Accepted
- **Context:** Alpha Nexus requires low idle memory, reliable async I/O, strong data-safety invariants, zero Electron/Node runtime overhead, and strong suitability for Rustyard.
- **Alternatives:** Go (GC pauses, weaker desktop GUI ecosystem), C++ (memory-safety risk), TypeScript/Electron (high RAM/startup footprint), C#/.NET (heavier runtime, Windows-skewed).
- **Selected Approach:** Rust Edition 2024 with MSRV `1.95` (dictated by `opendal 0.60.0`) and `unsafe_code = "forbid"`.
- **Tradeoffs:** Longer initial compile times and stricter borrow-checker ergonomics; higher upfront architectural discipline.
- **Consequences:** Native cross-platform binaries, safe concurrency, strong supply-chain tooling (`cargo-deny`, `cargo-audit`).
- **Reconsider If:** Unlikely; foundational to the product vision.
