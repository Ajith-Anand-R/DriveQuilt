# Core Use Cases

## UC-01: Connect Multiple Accounts of the Same Provider
User connects four Google Drive accounts using distinct account labels (`google-personal`, `google-college`, `google-archive`, `google-work`). Tokens are isolated per `account_id` in the OS credential vault, and quota usage reflects shared Drive/Gmail/Photos consumption accurately.

## UC-02: Global Instant Search Across Online and Offline Sources
User types `invoice 2026 pdf` in global search. Alpha Nexus queries the local SQLite FTS5 index (offline-capable) and returns matches across connected clouds and currently unplugged external HDDs, clearly indicating offline status.

## UC-03: Safe Cross-Provider File Move
User moves a 2 GB video from Google Account 1 to an external hard disk. Alpha Nexus streams the file to a staging path with bounded memory, verifies size and checksum (BLAKE3 locally / provider hash where exposed), records completion in the durable transfer journal, and only then removes the source file.

## UC-04: Intelligent Pool Upload
In Intelligent Pool Mode, user drops a folder into the pool root. The Storage Router evaluates free capacity, provider quota limits, capability compatibility, health status, and user rules, then places each intact file on the best single provider and records the physical location transparently.

## UC-05: Protection Mode Redundancy
User marks `~/Documents/Tax` with a 2-copy policy targeting distinct failure domains (e.g., Alpha Cloud + Backblaze B2). Alpha Nexus verifies both replicas independently and flags degraded redundancy if one provider fails or disconnects.

## UC-06: Duplicate Detection Across Accounts
User runs Duplicate Finder across connected accounts and local drives. Candidates are grouped first by exact byte size (zero network reads), then verified with streaming BLAKE3 (or matching strong provider checksums where trusted), requiring explicit user confirmation before any deletion.

## UC-07: Interrupted Transfer Recovery
Internet drops at 68% of a 10 GB upload. On restart or reconnect, Alpha Nexus inspects the durable SQLite journal: resumes via provider session URI if supported and unexpired, or cleanly retries with clear user notification without creating orphan duplicates or silent corruption.

## UC-08: Disconnected Drive Inspection
User unplugs their 1 TB USB drive. Its indexed directory tree, sizes, hashes, and last-seen timestamps remain browsable offline with a visible `Offline` badge. Attempts to open or copy content show actionable reconnection instructions.
