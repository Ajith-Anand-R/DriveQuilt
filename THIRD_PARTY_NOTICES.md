# Third-Party Notices

DriveQuilt is dual-licensed under `MIT OR Apache-2.0`. The following MIT-licensed
components were selectively adapted into this repository with permission under
their respective licenses:

---

## RustyFiles (`rf-core`)

- **Repository:** https://github.com/gelenmedya/rustyfiles
- **Pinned commit:** `03ba0a3b34fe286dcbbce846059f08ed0445d697`
- **Source path:** `crates/rf-core/src/sort.rs` (`natural_cmp`, stem-before-extension
  splitting, overflow-safe digit-run comparison, character ranking)
- **DriveQuilt destination:** `crates/drivequilt_core/src/natural_sort.rs`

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

## Glint (`glint-query`)

- **Repository:** https://github.com/shadijhade/glint
- **Pinned commit:** `fec9eff0b8e8d724f9807c3b04ad52c514875dd5`
- **Source path:** `crates/glint-query/src/typos.rs` (`edits`, `MAX_NEAR`)
- **DriveQuilt destination:** `crates/drivequilt_search/src/typos.rs`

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
