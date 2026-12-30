# Development Workflow

## Daily Cycle
1. Pull latest `main` and create a scoped topic branch.
2. Read the relevant subsystem docs under `docs/` and check `AGENTS.md`.
3. Write failing unit or contract tests covering the behavior and edge cases.
4. Implement the minimal clean change respecting crate boundaries.
5. Run local verification:
   ```bash
   cargo fmt --all -- --check
   cargo clippy --workspace --all-targets -- -D warnings
   cargo test --workspace
   cargo deny check
   ```
6. Update docs/ADRs/CHANGELOG if architecture, schema, or capabilities changed.
7. Run `scripts/verify_doc_links.ps1` when modifying documentation.
8. Open PR and verify green CI across all target OSes.

## Phase Gating
Do not start a subsequent phase until the current phase's exit criteria, tests, and owner approval are complete.
