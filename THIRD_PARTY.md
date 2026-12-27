# Third-party software

Glimpsee itself is MIT licensed (see `LICENSE`). It uses the work below, under each project's own licence.

## PDFium

`pdfium.dll` renders PDF files. It is an unmodified build from
[bblanchon/pdfium-binaries](https://github.com/bblanchon/pdfium-binaries), version `chromium/8230`.
[PDFium](https://pdfium.googlesource.com/pdfium/) is copyright the PDFium Authors, and its licence
file contains both the BSD 3-Clause and the Apache 2.0 terms. It also includes other libraries,
such as FreeType and libjpeg-turbo. All of their licence texts are in `pdfium-licenses/` in the
release zip, and in `pdfium/licenses/` after running `scripts/fetch-pdfium.ps1`.

## Rust crates

| Crate | Used for | Licence |
| --- | --- | --- |
| eframe / egui | window and interface | MIT or Apache-2.0 |
| image | image decoding | MIT or Apache-2.0 |
| memmap2 | reading large files | MIT or Apache-2.0 |
| pdfium-render | PDFium bindings | MIT or Apache-2.0 |
| resvg | SVG rendering | Apache-2.0 or MIT |
| rfd | file dialogs | MIT |
| windows-sys | "Open with" registration | MIT OR Apache-2.0 |

These bring in further crates; `Cargo.lock` has the exact versions. `RUST_LICENSES.txt` in the
release zip lists every crate built into the program, with the licence files it ships.

egui's built-in fonts have their own licences: Ubuntu Light (Ubuntu Font Licence), Noto Emoji
(SIL Open Font License), Hack and emoji-icon-font (MIT). Their texts are also in `RUST_LICENSES.txt`.

### Crates that ship no licence file

A few crates name their licence but do not include its text:

- egui, eframe, ecolor, egui-winit, egui_glow, emath, epaint, epaint_default_fonts,
  egui_system_font_provider:
  used under MIT, Copyright (c) 2018-2021 Emil Ernerfeldt
- accesskit, accesskit_consumer, accesskit_windows, profiling: used under MIT,
  copyright their respective authors
- accesskit_winit: Apache-2.0 (the text appears in `RUST_LICENSES.txt` with other crates)
- clipboard-win: [Boost Software License 1.0](https://www.boost.org/LICENSE_1_0.txt)

The MIT licence text:

```text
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
