# API & CLI Conventions

## Internal Rust APIs
- Return typed `Result<T, DomainError>` from all library functions.
- Accept `AsRef<str>` or typed newtypes (`&AccountId`, `&VirtualPath`) rather than raw `String` where zero-copy borrowing helps.
- Use builder structs for configuration with > 4 fields.
- Document cancellation safety, idempotency, and provider capability prerequisites on async storage methods.

## CLI Conventions (Phase 1+)
- Binary name: `alpha-nexus`.
- Subcommand structure: `alpha-nexus <resource> <action>` (e.g., `account list`, `ls`, `stat`, `cp`, `mv`, `rm`, `search`, `health`).
- Support `--json` for machine-readable output on all read/query commands.
- Support `--dry-run` on destructive or bulk commands (`mv`, `rm`, `sync`, `dedup`).
- Use standard exit codes: `0` success, `1` runtime/operation error, `2` invalid arguments/usage, `3` auth required, `4` partial/conflict failure.
- Send structured logs to `stderr`; reserve `stdout` strictly for command results.

## Loopback HTTP API (Phase 8)
- Strictly bound to `127.0.0.1` / `[::1]`, ephemeral port, per-session random token, strict `Host` validation, standard HTTP `Range` semantics (`206 Partial Content`).
