# Third-Party Notices

DriveQuilt is dual-licensed under `MIT OR Apache-2.0`. The following MIT and Apache-2.0
licensed upstream engines are vendored directly under `vendor/` (see `vendor/VENDORED.md`
for exact modification logs) and integrated behind thin DriveQuilt adapters:

---

## RustyFiles (`vendor/rf-core-lite`, `vendor/rf-win-ops`, `vendor/rf-archive`)

- **Repository:** https://github.com/gelenmedya/rustyfiles
- **Pinned commit:** `03ba0a3b34fe286dcbbce846059f08ed0445d697`
- **Vendored crates & DriveQuilt adapters:**
  - `vendor/rf-core-lite` (14 pure modules incl. `sort.rs`, `rename.rs`, `treemap.rs`, `entry.rs`, `format.rs`, `namefilter.rs`, `openrules.rs`, `recycle_bin.rs`, `transfer.rs`) → wrapped by `drivequilt_native_ops` & `drivequilt_storage_analysis`
  - `vendor/rf-win-ops` (38 engine modules incl. `fastcopy.rs`, `fastdelete.rs`, `fastrecycle.rs`, `fileops.rs`, `listing.rs`, `wide.rs`, `drives.rs`, `journal.rs`, `diskusage.rs`, `foldersize.rs`, `hash.rs`, `duplicates.rs`, `recycle.rs`, `mft.rs`, `usn.rs`, `search.rs`, `security.rs`) → wrapped by `drivequilt_native_ops` & `drivequilt_storage_analysis`
  - `vendor/rf-archive` (`zip 9.10.1`, `sevenz-rust2`, `tar`, `flate2`, `zstd`, `bzip2`/`libbz2-rs-sys`, `lzma-rust2`, `hadris-iso`/`udf`; git-only `rarchive` RAR excluded per `deny.toml`) → wrapped by `drivequilt_archive`

```text
MIT License

Copyright (c) 2026 Özer Güzel (gelenmedya)

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

---

## Glint (`vendor/glint-num`, `vendor/glint-query`, `vendor/glint-index`)

- **Repository:** https://github.com/shadijhade/glint
- **Pinned commit:** `fec9eff0b8e8d724f9807c3b04ad52c514875dd5`
- **Vendored crates & DriveQuilt adapters:**
  - `vendor/glint-num` (verbatim) → transitive dependency of `glint-index`
  - `vendor/glint-query` (verbatim, incl. fixtures) → directly re-exported by `drivequilt_search` and `drivequilt_native_index`
  - `vendor/glint-index` (`tree`, `record`, `usn`, `snapshot`, `history`, `growth`, `store`, `shadow`, `query`, `wtf8`; excludes standalone service/CLI/self-updater) → directly re-exported and tested via `drivequilt_native_index`

```text
MIT License

Copyright (c) 2025-2026 Shadi Sadi

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

---

## Spacedrive (`vendor/sd-fs-watcher`)

- **Repository:** https://github.com/spacedriveapp/spacedrive
- **Pinned commit:** `3abbaaa857a8325f64e1182ad9ba3577571b70d3`
- **License:** Apache-2.0
- **Source:** `crates/fs-watcher` → `vendor/sd-fs-watcher` (re-exported by `drivequilt_native_index`)

---

## Portable Recycle Bin (`trash` crate)

- **Crate:** https://crates.io/crates/trash (`5.4.2`)
- **License:** MIT
- **Usage:** Non-Windows cross-platform Recycle Bin support in `drivequilt_native_ops`

---

## rclone (Optional Supervised Loopback RC Engine)

- **Repository:** https://github.com/rclone/rclone
- **Pinned tag & commit:** `v1.75.2` (`be8d6044eacb843b74d335db0c5fbe09222031fe`)
- **License:** MIT
- **Integration:** Optional external binary built via `scripts/build_rclone.ps1` / `scripts/build_rclone.sh` and supervised over authenticated loopback HTTP (`127.0.0.1`) with `--config NUL|/dev/null` in `crates/drivequilt_storage/src/rclone/` (ADR-0010). Zero Go source or binaries committed into this repository.

```text
MIT License

Copyright (C) 2012 by Nick Craig-Wood http://www.craig-wood.com/nick/

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```
