# Versioning Policy

Alpha Nexus follows **Semantic Versioning 2.0.0** starting at `0.1.0`:
- `0.0.0-phase0`: Phase 0 foundation scaffold (current).
- `0.x.y`: Pre-1.0 releases; minor bumps may include config/CLI adjustments documented with migration notes.
- `1.0.0+`: Stable CLI flags, config format compatibility, versioned forward-only SQLite migrations, and documented recovery guarantees.
- Database schemas carry independent integer versions in `schema_migrations`.
