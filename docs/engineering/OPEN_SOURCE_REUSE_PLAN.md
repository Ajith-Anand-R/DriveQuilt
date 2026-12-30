# Open Source Reuse Plan — Maximize Velocity Without Compromising Quality

**Goal:** Deliver the full DriveQuilt product (`One App. All Your Storage.`) in the **minimum development time** by reusing battle-tested, license-compatible open-source GitHub repositories and Rust crates wherever possible — without inheriting copyleft contamination, mandatory foreign runtimes, or architectural dead weight.

> **Project Name Note:** Your reuse note mentioned *"DriveQuilt"*. Repository, crates, CLI (`drivequilt`), and docs remain **DriveQuilt** unless you explicitly approve a rename.

> **License Gate:** DriveQuilt is dual-licensed **`MIT OR Apache-2.0`**. Every crate/snippet pulled into the default workspace MUST pass `cargo deny check` (`MIT`, `Apache-2.0`, `BSD-*`, `ISC`, `CC0-1.0`, `CDLA-Permissive-2.0`, etc.). Copyleft code (`GPL-3.0`, `AGPL-3.0`) is **strictly forbidden** from being copied into default builds.

---

## 1. Reuse Matrix (Verified 2026-12-30)

| Project | Verified License | Strategy | Exact Reuse Scope | Why / Guardrail |
| --- | --- | --- | --- | --- |
| **[apache/opendal](https://github.com/apache/opendal)** (`0.60.0`) | `Apache-2.0` | **Direct dependency (backbone)** | **Services** (`s3`, `r2`, `b2`, `onedrive`, `dropbox`, `pcloud`, `koofr`, `azblob`, `gcs`, `webdav`, `sftp`, `ftp`, `http`, `fs`, `memory`) + **Layers** (`retry`, `timeout`, `concurrent-limit`, `throttle`, `aimd`, `checksum`, `metrics`, `logging`, `tracing`, `mime-guess`, `sanity-check`, `cache`) | Already locked in `Cargo.toml`. Build a **generic OpenDAL Provider Factory** in Phase 8 so 20+ providers require config/auth wiring instead of hand-written clients. |
| **[spacedriveapp/spacedrive](https://github.com/spacedriveapp/spacedrive)** | **`Apache-2.0`** *(since **2026-03-24**; earlier commits/releases are **`AGPL-3.0`**!)* | **Selective module/concept reuse** | Study & selectively adapt pure patterns/helpers for: (1) **content-identity** (fast partial size+header+tail fingerprint -> full `blake3`), (2) **multi-tier indexing** (`shallow` -> `content` -> `deep`), (3) thumbnail/EXIF pipelines, (4) job checkpointing. | **DO NOT** vendor full `sd-core` / VDFS — brings competing DB, daemon, and heavy deps. For *any* copied code: pin post-`2026-03-24` commit SHA, verify `NOTICE`, add attribution in `THIRD_PARTY_NOTICES.md`. |
| **[rclone/rclone](https://github.com/rclone/rclone)** | `MIT` *(Go)* | **Algorithm & behavior reference** | Port **union backend** policies to Rust (`drivequilt_pool`, Phase 6): `action` / `create` / `search` categories with `epff`, `epmfs`, `mfs`, `lfs`, `eplfs`, `epall`, `ff`, `rand`. Reuse provider quirk knowledge (`429`, `Retry-After`, chunk sizes). | **NO** Go runtime dependency. Pure Rust implementation keeps binary small, privacy local, and error handling unified. |
| **[apache/opendal-oli](https://github.com/apache/opendal-oli)** | `Apache-2.0` | **Reference + selective reuse** | CLI URI/profile conventions, streaming copy UX, OpenDAL benchmark patterns. | Do not ship `oli` as a runtime binary; keep `drivequilt` UX unified. |
| **[iced-rs/iced](https://github.com/iced-rs/iced)** | `MIT` | **Direct dependency (Phase 5)** | Native cross-platform GPU-accelerated desktop UI + compatible ecosystem crates (`rfd` file dialogs; evaluate `iced_aw`). | Already selected in `ADR_0003`. Avoid Electron/Node/JS entirely. |
| **[open-source-cooperative/keyring-rs](https://github.com/open-source-cooperative/keyring-rs)** (`keyring 4.2.0`) | `MIT OR Apache-2.0` | **Already integrated** | Native Windows Credential Manager, macOS Keychain, Linux Secret Service in `crates/drivequilt_auth`. | Track upstream updates for Linux-only transitive `zbus` unmaintained advisories (`RUSTSEC-2026-0370/0371/0372`). |
| **[dermesser/yup-oauth2](https://github.com/dermesser/yup-oauth2)** | `MIT OR Apache-2.0` | **Optional fallback only** | Keep our **already-implemented & tested** `drivequilt_auth` PKCE `S256` + `LoopbackListener` + `TokenManager` for now. | `yup-oauth2` uses `hyper` directly (not `reqwest`) and targets Google primarily, whereas `drivequilt_auth` already works across Google Drive + future OneDrive/Dropbox over our single `reqwest 0.13.6` + `rustls` stack. Reconsider **only** if Google Device Code or Service Account flows are added. |
| **[SnowflakePowered/winfsp-rs](https://github.com/SnowflakePowered/winfsp-rs)** (`winfsp`) | **`LGPL-3.0-only`** *(upstream WinFsp C core: GPLv3 + FLOSS exception or commercial)* | **Optional Phase 11 feature gate** | Windows virtual drive mounting in isolated `crates/drivequilt_mount` crate. | Intentionally excluded from default `deny.toml` allowlist. Must ship strictly opt-in behind a feature flag after FLOSS-exception / redistribution review. |
| **[pop-os/cosmic-files](https://github.com/pop-os/cosmic-files)** | **`GPL-3.0`** | **UX reference only (zero code!)** | Study file explorer layout, Iced ergonomics, column views, keyboard shortcuts, and transfer notifications. | **Strong copyleft (`GPL-3.0`)** — copying code violates `MIT OR Apache-2.0`. |
| **[apache/opendal-yinyang](https://github.com/apache/opendal-yinyang)** | `Apache-2.0` | **Watch & evaluate (Phase 11)** | Experimental cross-platform filesystem foundation (RFC-0016 active redesign): Linux FUSE Managed Mount, `yy` CLI, Direct S3 mode, macOS FSKit / File Provider prototypes. | **Not production-ready yet** (active redesign). Re-evaluate before building custom FUSE/FileProvider code in Phase 11 — could save months! |

---

## 2. Biggest Dev-Time Shortcut: Reuse Already-Built OpenDAL `0.60.0` Internals

Inspecting our locked `opendal 0.60.0` manifest confirms we already have access to **dozens of services and composable layers** without writing new HTTP clients:

### Ready-Made Storage Services (Phase 8 Provider Factory)
- **Single `services-s3` feature covers 20+ S3-compatible providers:** AWS S3, Cloudflare R2, Backblaze B2 (`services-b2-s3`), MinIO, Wasabi, Hetzner, Storj, DigitalOcean Spaces, Oracle Cloud, Garage, Ceph RGW, SeaweedFS, Tigris, Scaleway, OVHcloud, Exoscale, IDrive e2, IONOS, Supabase, Neon, LakeFS.
- **Consumer & Personal Cloud:** `services-onedrive`, `services-dropbox`, `services-pcloud`, `services-koofr`, `services-seafile`, `services-yandex-disk`, `services-aliyun-drive`.
- **Enterprise & Protocols:** `services-azblob`, `services-azfile`, `services-gcs`, `services-webdav` *(already enabled)*, `services-sftp`, `services-ftp` *(with plain-FTP warning)*, `services-http` *(read-only)*.

> **Rule of Thumb:** Only write a thin custom API adapter (like we did for Google Drive v3) when OpenDAL genuinely lacks a required product feature (`about.get` shared quota, `drive.file` duplicate disambiguation, `VirtualDocument` typing, soft-delete trash, single-flight keyring refresh).

### Ready-Made OpenDAL Layers (Replace Custom Plumbing Gradually)
- `layers-retry`, `layers-timeout`, `layers-concurrent-limit`, `layers-throttle`, `layers-aimd` (adaptive rate limiting!)
- `layers-checksum`, `layers-mime-guess`, `layers-sanity-check`
- `layers-metrics`, `layers-logging`, `layers-tracing`, `layers-cache`

---

## 3. High-Leverage Rust Crates by Upcoming Phase

Maximize speed by adopting mature, permissively licensed crates instead of hand-rolling infrastructure:

| Phase | Milestone | Reuse First (Exact Crates / Sources) | Do NOT Hand-Roll |
| --- | --- | --- | --- |
| **3** | SQLite Metadata & FTS5 Search | `rusqlite` (`bundled-full`, WAL, FTS5); optional `moka` cache only if benchmarked | Custom B-tree, custom search engine (skip Tantivy unless 1M-row FTS5 fails `<100 ms` p95) |
| **4** | Persistent Transfer Engine | Reuse Phase 3 SQLite DB for durable job queue; `indicatif` for CLI progress bars | External Redis/broker; bespoke WAL file format |
| **5** | Native Desktop GUI | `iced` + `rfd` (native pickers); study `cosmic-files` UX only (zero GPL code) | Custom widget toolkit, Electron/WebView |
| **6** | Smart Storage Pooling & Dedup | Port **Rclone union** policies (`epff`, `epmfs`, `mfs`, `lfs`, `epall`) into `drivequilt_pool`; `fs4` or `sysinfo` for real local disk free-space quota; **Spacedrive** content-identity fast fingerprint -> `blake3` | Ad-hoc placement heuristics; naive full-file hashing on every duplicate check |
| **7** | Backup & Sync | `notify` (cross-platform file watcher) + `blake3` + SQLite conflict state | OS-specific polling loops |
| **8** | 20+ Providers, Encryption, Streaming | **OpenDAL Provider Factory** (`services-*` + `layers-*`); `axum` + `tower-http` HTTP `206` streaming; `chacha20poly1305` + `argon2`; `image` + `kamadak-exif` (thumbnails/metadata) | Individual HTTP SDKs per S3 vendor; custom crypto |
| **11** | Virtual Drive Mounting | Re-evaluate **`opendal-yinyang`** (Linux/macOS); optional feature-gated **`winfsp-rs`** (Windows, FLOSS review) | Raw kernel/WDM drivers |

---

## 4. What We Will **NOT** Reuse Blindly

- **Complete Rclone runtime/binary:** Forces a mandatory Go dependency and splits config/credentials/errors across two runtimes.
- **Complete Spacedrive codebase:** Pulls an entire competing VDFS, sync engine, and database architecture that fights our lean SQLite + OpenDAL core.
- **Any `pop-os/cosmic-files` code:** `GPL-3.0` strong copyleft is incompatible with `MIT OR Apache-2.0`.
- **Entire third-party sync engines:** Risk clashing with DriveQuilt's non-destructive move and durable journal invariants.
- **Unmaintained GitHub repositories / pre-`2026-03-24` Spacedrive tags:** Long-term reliability and AGPL-3.0 legal risks.

---

## 5. Mandatory Reuse Checklist (Before Adopting Any External Code)

1. Confirm exact commit SHA / crate version and **SPDX license** (especially **post-`2026-03-24`** for Spacedrive!).
2. Run `cargo deny check` and `cargo audit` after adding any crate.
3. Verify MSRV (`1.95`), Rust 2024 compatibility, and Windows + Linux + macOS support.
4. Keep `unsafe_code = "forbid"` in all DriveQuilt crates; isolate optional FFI/mount crates behind feature flags.
5. Record attribution, upstream URL, commit/version, and license in `THIRD_PARTY_NOTICES.md` whenever any source code is adapted or vendored.
