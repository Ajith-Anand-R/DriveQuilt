# Git Workflow

## Branching
- Default branch: `main` (always green, releasable, protected once hosted on GitHub).
- Short-lived topic branches:
  - `feat/<short-name>`
  - `fix/<short-name>`
  - `docs/<short-name>`
  - `perf/<short-name>`
  - `sec/<short-name>`
  - `refactor/<short-name>`

## Commit Messages (Conventional Commits)
`<type>(<scope>): <imperative summary>`

Examples:
- `feat(storage): add capability-aware local filesystem adapter`
- `fix(transfer): retain source on destination checksum mismatch`
- `docs(adr): document WinFsp LGPL isolation strategy`

## Hygiene Rules
- Never commit secrets, `.env`, tokens, local SQLite databases, or large binary fixtures.
- Never force-push `main` or rewrite published tags.
- Keep pull requests focused and linked to a single milestone task.
- All PRs require passing CI (`fmt`, `clippy`, `doc`, `test-matrix`, `msrv-check`, `security`).
