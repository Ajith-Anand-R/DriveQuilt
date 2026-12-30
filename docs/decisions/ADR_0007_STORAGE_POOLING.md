# ADR-0007: Whole-File Pooling Without Default Splitting

- **Status:** Accepted
- **Context:** Users want to combine capacity across multiple accounts/drives (e.g., four 15 GB Google accounts + Alpha Cloud + HDD).
- **Alternatives:** Default RAID-0-like chunking/striping across unrelated free cloud accounts (catastrophic failure multiplication, breaks native cloud previews, complicates recovery).
- **Selected Approach:** Three explicit modes — `Namespace`, `IntelligentPool`, and `Protection` — keeping every ordinary file **intact** on one provider (or replicated whole in `Protection`).
- **Tradeoffs:** Single file size cannot exceed the largest single eligible provider's free space.
- **Consequences:** Dramatically safer recovery, native browser access to every file even if Alpha Nexus is uninstalled, clear physical residency transparency.
- **Reconsider If:** Users with homogeneous high-reliability object stores explicitly request an opt-in manifest-backed chunking mode in a future post-v1 release.
