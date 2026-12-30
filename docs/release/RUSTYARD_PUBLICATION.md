# Rustyard Publication Requirements

Verified directly against upstream `https://github.com/rustyardorg/rustyard/blob/main/CONTRIBUTING.md` on **2026-12-30**.

## Eligibility Rules (What CI Rejects)
- **Public GitHub repository** with an **OSI-recognized license** (GitHub-detected).
- **Rust share:** Rust must be ≥ 30% of code and the largest or second-largest language.
- **Unique entry:** Repository or case-insensitive name must not already be listed.
- **Data-only manifest:** Unknown fields rejected; no scripts/commands permitted.
- **Unambiguous release assets:** At most one matching release file per platform/arch (use `asset_pattern` if needed).
- **Installable artifact:** Must provide at least one release asset or verified package manager entry.

## Draft Manifest (`registry/apps/alpha-nexus.toml` — DO NOT SUBMIT UNTIL PHASE 10)

```toml
name = "Alpha Nexus"
repository = "https://github.com/Ajith-Anand-R/Alpha-Nexus"
category = "files" # verify valid category slug in Rustyard before PR
gui = true
binaries = ["alpha-nexus"]
alternatives_to = [
  { name = "rclone", relation = "partial",
    notes = "Placeholder: update honestly at Phase 10 with exact missing backends/features.",
    compared_on = "windows",
    checked = "2026-12-30" },
]
```

## Automated Checks & Badges
- **VirusTotal Scan:** Every new project's release files are scanned; ≥ 3 engines flagging stops listing; Defender-only routes to maintainer review.
- **Automated Source Review:** Claude scans the release tag source for malware indicators.
- **Verified Build Badge:** Enabled automatically when release files are built by GitHub Actions and attested via `actions/attest-build-provenance` (already prepared in `.github/workflows/release.yml`!).
- **Vulnerable Dependencies Label:** Compares `Cargo.lock` against RustSec (serious network-reachable advisories with fixes ≥ 3 months old).
- **New Project Label:** Applies until repository reaches 1,000+ stars (or 100+ stars and ≥ 6 months old).

## Local Pre-Submission Verification Command
```bash
GITHUB_TOKEN=... cargo run -p rustyard-core --bin rustyard-registry -- check registry alpha-nexus
```

## Unresolved Prerequisites
- Final approved license (`MIT OR Apache-2.0` proposed) replacing draft `LICENSE` notice.
- Phase 10 release tag with attested build provenance.
- Verify exact allowed `category` and `incumbents.toml` entries in `rustyardorg/rustyard` at submission time.
