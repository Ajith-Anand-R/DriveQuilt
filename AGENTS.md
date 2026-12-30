# AGENTS.md — DriveQuilt Engineering Rules

This file governs **all** AI coding agents and automated contributors working in this repository. Follow these rules without exception.

## Permanent Engineering Rules

1. **Understand existing architecture before modifying code.** Inspect module boundaries, Cargo dependencies, and relevant ADRs before writing changes.
2. **Read relevant documentation before implementation.** Start at `docs/README.md` and read the design, security, and provider docs for the subsystem you touch.
3. **Never fabricate test results.** Only report commands actually executed and their real exit codes and output.
4. **Never suppress compiler errors to hide defects.** Do not add blanket `#[allow(...)]`, silence clippy warnings globally, or skip failing tests without documented justification.
5. **Never silently ignore failed operations.** Propagate errors explicitly with context; never swallow `Result` errors with `let _ = ...` on I/O, metadata, or credential paths.
6. **Never expose credentials.** Never commit, print, log, or embed OAuth tokens, refresh tokens, client secrets, API keys, encryption keys, or user file contents in errors or telemetry.
7. **Never introduce unnecessary dependencies.** Justify every new crate against existing workspace dependencies, license (`deny.toml`), MSRV (`1.95`), maintenance health, and binary/memory impact.
8. **Avoid `unsafe` Rust unless justified, reviewed, and documented.** The workspace enforces `unsafe_code = "forbid"`. Exceptions require an ADR, narrow module isolation, `// SAFETY:` invariants, and targeted review.
9. **Prefer clear and maintainable code over premature optimization.** Optimize hot paths after profiling reveals an actual bottleneck.
10. **Benchmark performance-sensitive changes.** Use Criterion benchmarks and documented reference hardware/datasets; never claim performance improvements without reproducible measurements.
11. **Maintain compatibility with documented platforms.** Keep core logic cross-platform across Windows, Linux, and macOS. Isolate platform-specific behavior behind explicit modules and `cfg` gates.
12. **Update documentation when architectural behavior changes.** Keep specs, capability matrices, schema docs, ADRs, and `CHANGELOG.md` synchronized with implementation changes.
13. **Write tests for critical behavior.** Cover happy paths, error paths, edge cases (Unicode, long paths, duplicate names, interrupted operations), and contract tests for every provider adapter.
14. **Preserve user data under failure conditions.** Never delete a source file before a cross-provider move is verified. Avoid silent overwrites. Persist durable journals for multi-step operations.
15. **Never implement fake production features.** Do not return stubbed success, hardcoded quota values, or simulated transfers disguised as working provider behavior.
16. **Never push, publish, or deploy without authorization.** Do not run `git push`, `cargo publish`, create releases, submit to Rustyard, or provision cloud resources unless the project owner explicitly authorizes it.
17. **Do not perform destructive operations without explicit approval.** Never delete user data, force-push, drop databases, wipe credential stores, or uninstall system tools unprompted.
18. **Keep the project usable by ordinary consumers.** Error messages, defaults, setup flows, and CLI help text must be clear, safe, and free of unnecessary jargon.
19. **Respect provider terms and API limitations.** Do not bypass OAuth policies, use Gmail attachments as unofficial storage, scrape private endpoints, or evade rate limits.
20. **Complete one verified milestone before beginning another.** Finish tests, lints, docs, and owner review for the current phase before implementing the next phase.

## Architecture Quick Reference

- **Target core rule:** `drivequilt_core` stays pure (no UI, no concrete provider SDKs, no SQLite, no OS keychain).
- **Storage rule:** All storage access goes through capability-aware abstractions in `drivequilt_storage` backed by Apache OpenDAL (`0.60.0+`). Never assume all providers support identical operations.
- **Security rule:** OS credential store (`keyring` / `keyring-core`) for tokens; loopback-only (`127.0.0.1` / `[::1]`) for any local HTTP/streaming API; zero plaintext token config files.
- **Current status:** Phase 0 (Foundation). Do **not** begin Phase 1 product implementation without explicit owner approval.

## Repository Quality Commands

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo check --workspace --all-targets
cargo test --workspace
cargo doc --workspace --no-deps
cargo deny check
cargo audit
```
