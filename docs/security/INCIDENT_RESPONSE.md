# Incident Response Plan

## Pre-Release Prerequisites
Before Phase 10 public launch, the project owner must:
- Enable GitHub **Private Vulnerability Reporting** on the repository.
- Publish a monitored security contact email in `SECURITY.md`.

## Severity Classification
- **Critical:** Arbitrary code execution, credential/token exfiltration, silent data loss/corruption, or broken encryption confidentiality. Target acknowledgment: 24 h; fix/advisory: 72 h.
- **High:** Path traversal, loopback auth bypass, symlink escape, or severe DoS. Target acknowledgment: 48 h; fix: 7 days.
- **Medium/Low:** Non-exploitable warnings, dependency advisories without reachable impact, UI leaks. Scheduled in next patch release.

## Response Workflow
1. **Triage & Confirm:** Reproduce privately on a clean branch; avoid disclosing exploit details publicly.
2. **Assess Blast Radius:** Identify affected versions, platforms, and whether user credentials/keys may need rotation.
3. **Patch & Test:** Write regression test, apply minimal fix, verify across CI matrix.
4. **Coordinate Release:** Publish patched tag via attested CI, issue SHA-256 checksums, and notify users via GitHub Security Advisory (and Rustyard maintainer yank/update if applicable).
5. **Post-Mortem:** Update `THREAT_MODEL.md`, regression suite, and `CHANGELOG.md`.
