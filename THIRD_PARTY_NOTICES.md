# Third-Party Notices

DriveQuilt is dual-licensed under `MIT OR Apache-2.0`. The following MIT-licensed
components were selectively adapted into this repository under their respective licenses:

---

## RustyFiles (`rf-core`, `rf-win`, `rf-archive`)

- **Repository:** https://github.com/gelenmedya/rustyfiles
- **Pinned commit:** `03ba0a3b34fe286dcbbce846059f08ed0445d697`
- **Adapted source paths & DriveQuilt destinations:**
  - `crates/rf-core/src/sort.rs` → `crates/drivequilt_core/src/natural_sort.rs` (`natural_cmp`, stem-before-extension splitting, overflow-safe digit-run comparison)
  - `crates/rf-core/src/rename.rs` → `crates/drivequilt_native_ops/src/rename.rs` (bulk rename modes, validation, collision detection, swap-safe planning, undo)
  - `crates/rf-win/src/wide.rs` → `crates/drivequilt_native_ops/src/win/wide.rs` (UTF-16 helpers, exact `\\?\` long-path prefixing, double-NUL shell lists)
  - `crates/rf-win/src/listing.rs` → `crates/drivequilt_native_ops/src/win/listing.rs` (`FindFirstFileExW` large-fetch enumeration, placeholder visibility, junction retry)
  - `crates/rf-win/src/fastcopy.rs` → `crates/drivequilt_native_ops/src/win/fastcopy.rs` (`CopyFile2` V2/V1, unbuffered/restartable thresholds, atomic temp-swap replace, small-file folder spreading, progress/pause/cancel/throttle, `MoveFileExW`)
  - `crates/rf-win/src/fastdelete.rs` → `crates/drivequilt_native_ops/src/win/fastdelete.rs` (parallel permanent delete, reparse-point safety, deepest-first removal, read-only clearing)
  - `crates/rf-win/src/mft.rs` → `crates/drivequilt_native_index/src/mft.rs` (NTFS boot sector & fixup helpers)
  - `crates/rf-core/src/treemap.rs` → `crates/drivequilt_storage_analysis/src/treemap.rs` (squarified treemap layout)
  - `crates/rf-archive/` (design concepts, Zip Slip safety; excludes git-only `rarchive`) → `crates/drivequilt_archive/src/lib.rs`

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

## Glint (`glint-query`, `glint-index`)

- **Repository:** https://github.com/shadijhade/glint
- **Pinned commit:** `fec9eff0b8e8d724f9807c3b04ad52c514875dd5`
- **Adapted source paths & DriveQuilt destinations:**
  - `crates/glint-query/src/typos.rs` → `crates/drivequilt_search/src/typos.rs` (`typo_edit_budget`, `MAX_NEAR`)
  - `crates/glint-index/src/le.rs` → `crates/drivequilt_native_index/src/le.rs` (bounds-checked little-endian readers)
  - `crates/glint-index/src/usn.rs` → `crates/drivequilt_native_index/src/usn.rs` (`USN_RECORD_V2`/`V3` bounds-checked parser)
  - `crates/glint-index/src/record.rs` → `crates/drivequilt_native_index/src/mft.rs` (NTFS data-run mapping pair decoder)
  - `crates/glint-index/src/win/volumes.rs` & `crates/glint-index/src/tree/` & `crates/glint-index/src/history.rs` (concepts) → `crates/drivequilt_native_index/src/win/mod.rs` & `crates/drivequilt_native_index/src/index.rs`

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
