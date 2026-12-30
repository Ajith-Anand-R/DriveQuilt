# Data Integrity Guarantees

1. **Streaming Checksums:** Compute `BLAKE3` on every copied/uploaded byte stream when moving across providers or verifying replicas. Also cross-check provider-reported `SHA-256` / `MD5` / `size` where available.
2. **Write-Then-Verify-Then-Commit:**
   - Local writes write to a sibling `.part` temporary file, flush/fsync, verify size/hash, and atomically rename into place.
   - Remote writes verify returned metadata (`size_bytes` + checksum if exposed) before marking journal `completed`.
3. **Move Safety Invariant:** Source deletion is strictly forbidden until destination verification is durably committed in SQLite.
4. **Duplicate Detection Safety:** Size match narrows candidates only; content equality requires matching strong hash (`BLAKE3` or verified `SHA-256`) before labeling files "Exact Duplicate."
5. **Bit-Rot / Replica Audits (Protection Mode):** Optional scheduled verification re-reads replicas and alerts on any checksum mismatch or missing remote object.
6. **Corruption Response:** On mismatch, quarantine/delete invalid `.part` artifact, keep source untouched, log diagnostic event, and surface clear user alert.
