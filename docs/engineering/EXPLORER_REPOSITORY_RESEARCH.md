# Explorer and storage source research — 2026-12-31

Nine verified public repositories were cloned with `--depth 1 --filter=blob:none
--sparse` into `target/references/`. Only root files are checked out initially;
individual source files can be inspected with `git show HEAD:<path>`. Reference
clones are ignored build artifacts, outside workspace members, and are not built,
executed, or shipped. Sparse checkout avoids importing unrelated applications.

| Project | Verified repository / pinned HEAD | Reuse decision |
| --- | --- | --- |
| Glint | [shadijhade/glint](https://github.com/shadijhade/glint), `fec9eff0b8e8d724f9807c3b04ad52c514875dd5` | MIT root license; study native navigation and bounded list rendering. GPUI UI crates do not drop into the existing Iced app. |
| RustyFiles | [gelenmedya/rustyfiles](https://github.com/gelenmedya/rustyfiles), `03ba0a3b34fe286dcbbce846059f08ed0445d697` | MIT root license; study navigation and file-operation UX. Keep the existing Rust storage and transfer engines rather than importing a second platform layer. |
| Arke | [Koimsurai/Arke](https://github.com/Koimsurai/Arke), `00edfa5389300ec144a1b2aa86dfda242087c554` | AGPL-3.0 root license; UX reference only in the current permissively licensed workspace. |
| 9Drive | [zenhosta/9drive](https://github.com/zenhosta/9drive), `55f58993f4e3fb2a7c1569e88766480f6877b575` | Apache-2.0 root license; multi-account organization reference. Its self-hosted web backend is a different runtime and persistence model. |
| Tele2Drive | [dimzfrantic/Tele2Drive](https://github.com/dimzfrantic/Tele2Drive), `1d758f09ddb8a33f0e54366b6a1a3eb1ff38eb4f` | Custom license with original Portuguese terms authoritative; not a permissive library. No source adoption. Telegram storage remains optional, after core workflows. |
| Spacedrive | [spacedriveapp/spacedrive](https://github.com/spacedriveapp/spacedrive), `3abbaaa857a8325f64e1182ad9ba3577571b70d3` | Pinned root LICENSE is Apache-2.0. Inspected source layout for content identity. Keep one SQLite index rather than import its competing VDFS/database. Check individual file notices before copying. |
| Rclone | [rclone/rclone](https://github.com/rclone/rclone), `a57c379c279b93b1941862a226cb851b607d9c17` | MIT (`COPYING`). Reviewed `backend/union/policy/policy.go`; existing DriveQuilt pool policies already follow this model. No Go runtime or binary added. |
| Czkawka | [qarmin/czkawka](https://github.com/qarmin/czkawka), `08fe47e9b16aaad5f4c77125a4b926f10688830c` | Reviewed `czkawka_core/docs/ARCHITECTURE.md`: UI-free engine, staged hashes, metadata-validated cache. Core has a separate MIT license; GUI/assets have their own terms. Reuse the existing BLAKE3 dependency and provider streams rather than a local-path-only scanner. |
| Cryptomator | [cryptomator/cryptomator](https://github.com/cryptomator/cryptomator), `ba97d53e665087b5164bd1b5eac816a9b17e6e8f` | GPL-3.0 root license, Java desktop application. Recovery/UX reference only; keep the existing authenticated-encryption crate and vault format. |

Additional requested applications were researched without substituting unrelated
GitHub projects for their engines:

- **Everything:** [voidtools](https://github.com/voidtools) publishes SDK/IPC and
  command-line projects, including `everything_sdk3` and `ES`; these are clients
  for a running Everything process, not its indexing engine. No reusable engine
  source was verified. Preserve cross-platform SQLite FTS5 search.
- **WizTree:** [official product](https://diskanalyzer.com/about) and
  [EULA](https://diskanalyzer.com/eula); no official reusable engine repository was
  verified. Use indexed directory-size aggregation and independently implemented
  visualizations, not a downloaded executable.
- **TreeSize:** [official documentation](https://manuals.jam-software.com/treesize/EN/overview.html);
  no official reusable engine repository was verified. Directory analysis stays
  within the existing metadata model.
- **FreeFileSync:** its [official source/archive distribution](https://freefilesync.org/archive.php)
  uses source archives rather than an official GitHub repository. A
  [third-party archive mirror](https://github.com/Forger125/FreeFileSync) was found
  and identified as a mirror, not an authoritative upstream. No mirror code was
  imported; use DriveQuilt's existing persistent sync engine.

No third-party source code was copied or adapted in the first file-intelligence
slice. It reuses the existing metadata single-writer, WAL transactions,
capability-aware provider streams, BLAKE3, Iced tasks and CLI framework. The only
manifest addition is the already-approved workspace Criterion dev dependency for
the metadata benchmark; no production crate dependency or runtime was added.
Source adoption later requires an exact source path/commit, file-level license
review and retained attribution in `THIRD_PARTY_NOTICES.md`.
