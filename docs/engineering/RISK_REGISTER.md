# Risk Register

| ID | Risk | Likelihood | Impact | Mitigation | Owner / Phase |
| --- | --- | --- | --- | --- | --- |
| R-01 | Google OAuth restricted scope (`auth/drive`) triggers CASA/third-party audit cost & delay | High | High | Evaluate `drive.file` vs full `drive` + BYO Google Client ID option for power users; start verification early | Owner / Phase 2 |
| R-02 | Data loss or silent corruption during cross-provider moves | Low | Critical | Durable journal, verify destination size+hash before deleting source, fault-injection tests | Engineering / Phase 4 |
| R-03 | `iced 0.14.0` RAM usage or virtual list performance misses `< 80 MB` / smooth scrolling goal | Medium | Medium | Measure baseline early in Phase 5; keep UI strictly thin behind trait so framework pivot remains possible | Engineering / Phase 5 |
| R-04 | Provider API changes or aggressive rate limits (OneDrive RU throttling, Dropbox 429) | High | Medium | Honor `Retry-After`, per-account rate limiters, OpenDAL upgrades, clear degraded status | Engineering / Phase 2 & 8 |
| R-05 | Free-tier account suspension or policy change breaks pooled storage assumptions | Medium | High | Whole-file placement only (no cross-account striping!); exportable placement manifests; zero ToS circumvention | Product / Phase 6 |
| R-06 | Local metadata DB corruption loses pool mappings | Low | High | WAL + `quick_check` + sidecar manifest export + full remote rebuild path | Engineering / Phase 3 & 6 |
| R-07 | Credential theft from local disk or logs | Low | Critical | OS keyring only, `secrecy`/`zeroize`, redaction tests, loopback API random tokens | Security / Phase 2 |
| R-08 | WinFsp `LGPL-3.0-only` / driver redistribution complicates licensing & AV flags | Medium | Medium | Isolate behind optional Phase 11 feature flag; use unmodified official MSI; FLOSS exception review | Legal / Phase 11 |
| R-09 | Rustyard `New project` VirusTotal false positives on unsigned Windows binaries | Medium | Medium | GitHub Actions `attest-build-provenance`, reproducible clean releases, code signing evaluation | Release / Phase 10 |
| R-10 | `rust-version` creep (`opendal` already at `1.95`) breaks older distros/builds | Medium | Low | Pin and verify MSRV in CI; document explicitly in `ENVIRONMENT_SETUP.md` | Engineering / Ongoing |
