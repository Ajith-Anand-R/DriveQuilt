# Data Privacy Principles

- **Zero Mandatory Cloud Relay:** File contents transfer directly between user devices and user-chosen storage providers.
- **Zero Hidden Telemetry:** No analytics, usage tracking, filename reporting, or crash uploads enabled without explicit opt-in consent.
- **Local-First Indexing:** File catalogs, search indexes, and duplicate hashes stay exclusively on the user's machine.
- **Diagnostic Log Safety:** Default logs avoid full user filenames/paths at `info` level where practical and strictly redact credentials, tokens, emails, and query strings.
- **User-Controlled Data:** Uninstalling or disconnecting an account cleanly offers removal of local catalog cache and OS vault tokens.
- **Google API Limited Use Compliance:** If/when using Google Drive APIs in production, Alpha Nexus handles Drive data strictly to deliver user-requested storage features—never for ads, AI training, or resale.
