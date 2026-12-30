# Coding Standards

## Formatting & Linting
- **Formatter:** `rustfmt.toml` (Edition 2024, `max_width = 100`, LF line endings, 4-space indent).
- **Linter:** `clippy::all` + `clippy::pedantic` + `unwrap_used`, `expect_used`, `panic`, `todo`, `unimplemented`, `dbg_macro`, `print_stdout`, `print_stderr` set to `warn` (enforced with `-D warnings` in CI).
- **Docs:** `missing_docs = "warn"` across all public items; `cargo doc --workspace --no-deps` runs with `RUSTDOCFLAGS="-D warnings"`.
- **Unsafe:** `unsafe_code = "forbid"` workspace-wide.

## Naming & Style
- Crate names: `drivequilt_<domain>` (`drivequilt_core`, `drivequilt_storage`), binaries: `drivequilt`.
- Async functions express cancellation safety and ownership clearly in doc comments.
- Prefer explicit domain newtypes (`AccountId`, `VirtualPath`, `PoolId`) over bare `String` or `Uuid`.
- Keep functions focused (`too-many-lines-threshold = 120`, `cognitive-complexity-threshold = 25` in `clippy.toml`).

## Error & Logging Rules
- Use `tracing` (`info!`, `warn!`, `error!`, `debug!`) — never `println!`/`eprintln!` outside intentional CLI stdout payloads.
- Never log secrets, tokens, auth headers, or private encryption material.
