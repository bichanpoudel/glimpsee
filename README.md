# <img src="assets/icon.png" width="40" alt=""> Glimpsee

A small native Windows viewer for PDFs, images, text and any other file. Written in Rust, with no
browser engine inside.

![Glimpsee showing a document](assets/screenshot.png)

## Download

Get the zip from the [latest release](https://github.com/bichanpoudel/glimpsee/releases/latest),
unpack it anywhere and run `glimpsee.exe`. Keep `pdfium.dll` in the same folder; it is needed for PDFs.
Glimpsee runs on 64-bit Windows.

The program is not code signed, so Windows SmartScreen may warn you the first time. Each release has
a `.sha256` file. To check your download, compare it with the output of:

```powershell
Get-FileHash glimpsee-<version>-windows-x64.zip
```

## Open files from your file manager

Start Glimpsee without a file and press **Add to right-click menu**. Glimpsee then appears under
**Open with**, and as **Open with Glimpsee** in the right-click menu (on Windows 11, under **Show
more options**). This works in File Explorer and in other file managers that use the Windows app
list, such as [filEx](https://github.com/bichanpoudel/filEx). It is set for your user only and
needs no administrator rights.

To open files with a double click, press **Choose default apps** and pick Glimpsee for the types you
want. If you move the folder, add it again. Remove it from the menu before you delete the folder.

`glimpsee.exe --register` and `glimpsee.exe --unregister` do the same from a script.

## Supported files

| Type | Formats |
| --- | --- |
| Documents | PDF, including password-protected files |
| Images | PNG, JPEG, GIF, WebP, BMP, TIFF, ICO, SVG |
| Text | Plain text, source code, logs, Markdown, JSON and similar, shown as plain text |
| Anything else | A read-only byte (hex) view |

## Shortcuts

| Key | Action |
| --- | --- |
| Ctrl+O | Open a file |
| Left / Right | Previous / next file or page |
| Page Up / Page Down, Space | Scroll by one screen (PDF and text) |
| Ctrl+Left / Ctrl+Right | Previous / next file, also inside a PDF |
| Ctrl+Plus / Ctrl+Minus / Ctrl+0 | Zoom in / out / reset |
| F | Fit width or whole page |
| R | Rotate |
| S | Show or hide the sidebar |
| Ctrl+F | Find; Enter and Shift+Enter move between matches |
| F11 | Full screen |
| T | Switch theme |
| Esc | Close find, leave full screen, or quit |

## Limits

- View only: no editing, annotating or form filling.
- Office files (Word, Excel, PowerPoint) are not rendered; they open in the byte view.
- Very large images may be scaled down to fit in memory.

## Privacy

Glimpsee makes no network connections. It has no telemetry, accounts or update checks.

## Build from source

You need 64-bit Windows, a current stable [Rust](https://rustup.rs) toolchain and the Visual Studio
C++ build tools.

```powershell
git clone https://github.com/bichanpoudel/glimpsee
cd glimpsee
powershell -ExecutionPolicy Bypass -File scripts/fetch-pdfium.ps1
cargo build --release --locked
Copy-Item pdfium/pdfium.dll target/release/
target/release/glimpsee.exe
```

`fetch-pdfium.ps1` downloads a pinned PDFium build and checks its SHA-256.
`scripts/package.ps1` builds the program and writes the release zip to `dist/`.

## Licence

[MIT](LICENSE). PDFium and the Rust crates have their own licences; see [THIRD_PARTY.md](THIRD_PARTY.md).
