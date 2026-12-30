# Alpha Nexus — Product Vision

## Mission

**One App. All Your Storage.**

People scatter files across free consumer clouds (multiple Google accounts, OneDrive, Dropbox), external drives, USB sticks, home NAS boxes, personal servers (such as Alpha Cloud), and developer object stores (S3, R2, B2). Every vendor ships a separate client, siloed search, and conflicting quotas.

Alpha Nexus unifies all of them into a single, fast, private, open-source native application written in Rust—with **no mandatory subscription** and **no mandatory centralized server**.

## Strategic Separation from Alpha Cloud

- **Alpha Cloud** is a personal storage server product solving self-hosted storage.
- **Alpha Nexus** is an independent universal storage manager for everyone.
- **Relationship:** Alpha Cloud integrates as one optional provider adapter alongside Google Drive, OneDrive, Dropbox, S3, WebDAV, SFTP, and local disks. Neither product depends exclusively on the other.

## Product Pillars

1. **Simplicity Without Sacrificing Power:** Consumers get an intuitive native explorer and setup wizard; developers get a scriptable CLI and capability-aware policies.
2. **Local-First Privacy:** Credentials live in OS vaults; indexing, duplicate detection, encryption, and transfers execute directly on the user's machine.
3. **Data Safety Above Speed:** Non-destructive cross-provider moves, integrity checksums, durable transfer journals, and recoverable manifests.
4. **Native Efficiency:** Pure Rust core and native GPU-accelerated GUI with zero Electron, Node.js, or bundled browser engine. (Native C/system libraries such as SQLite and OS drivers are disclosed honestly.)
5. **Policy-Compliant Interoperability:** Official APIs, OAuth2 with PKCE, respect for rate limits and terms of service—never unofficial hacks such as Gmail attachment storage.

## Non-Goals

- Hosting a mandatory cloud relay or subscription SaaS for user files.
- Splitting ordinary single files across unrelated free cloud accounts by default.
- Claiming 100% pure-Rust transitive dependencies when native system libraries are required.
- Circumventing provider quota limits, OAuth verification, or API terms.
