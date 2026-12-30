# ADR-0002: Apache OpenDAL Behind Capability Facade

- **Status:** Accepted
- **Context:** DriveQuilt needs to support 15+ cloud, object, protocol, and local storage services without writing and maintaining every wire protocol from scratch.
- **Alternatives:** Custom hand-rolled traits & HTTP clients (huge maintenance cost), wrapping `rclone` subprocess (loses native memory safety/tight control & ships Go binary), `object_store` (focused primarily on S3/GCS/Azure, lacks consumer clouds).
- **Selected Approach:** Wrap `opendal 0.60.0` (`Apache-2.0`) inside `drivequilt_storage`'s capability-based `StorageProvider` trait, adding thin control-plane extensions for quotas, Google Drive stable IDs, change cursors, and resumable sessions.
- **Tradeoffs:** Tracks OpenDAL's MSRV (`1.95`) and occasional minor-version API changes (e.g., `Operator::new` return change verified in Phase 0); some backends (`SMB`, `Alpha Cloud`, `MEGA`, `pCloud`, `Box`) require custom adapters.
- **Consequences:** Huge leverage across cloud/S3/protocol backends with built-in retry/throttle/timeout layers.
- **Reconsider If:** An OpenDAL backend proves persistently broken or unmaintained for a Tier-1 provider.
