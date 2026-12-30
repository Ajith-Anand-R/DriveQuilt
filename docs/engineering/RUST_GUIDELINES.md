# Rust Engineering Guidelines (Local Skill Replacement)

## Ownership, Lifetimes & Allocation
- Prefer borrowing (`&str`, `&[u8]`, `&VirtualPath`) on read-only paths; clone intentionally with clear cost awareness (use `Arc<str>` or `Bytes` for shared immutable buffers).
- Avoid unnecessary `Vec<u8>` copies in transfer pipelines — stream through reusable fixed-size buffers.
- Keep domain structs `Send + Sync + 'static` when crossing Tokio task boundaries.

## Error Handling
- Library crates define explicit enums with `thiserror` (`#[derive(Debug, Error)]`).
- Never use `.unwrap()` or `.expect()` in production code paths; return `Result` and propagate with `?` or contextual error variants.
- Never discard `Result` values silently (`let _ = op.delete(...)` is forbidden for I/O/DB/auth).

## Safety & Invariants
- Validate untrusted external input (provider filenames, MIME types, content lengths, redirect URLs) at boundary parsers before entering domain logic.
- Use checked arithmetic (`checked_add`, `saturating_sub`) for quota totals, byte offsets, and disk space calculations.
- Never bypass `unsafe_code = "forbid"` without an approved ADR and targeted `// SAFETY:` proofs.

## Testing Expectations
- Test boundary conditions: empty files, zero-byte reads, huge sizes (`> 4 GiB`), Unicode/emoji/RTL filenames, Windows reserved names, duplicate Drive names, and path traversal attempts.
