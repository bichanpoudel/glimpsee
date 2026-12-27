# Glimpsee design

A small native Windows viewer: PDF, images, text, and a byte view for anything else.
Goals: opens fast, low memory, zero CPU when idle, offline, view only.
Non-goals: editing, Office formats, accounts, telemetry, in-app AI.

## Approaches considered
- **egui + PDFium (chosen)**: small native binary, accurate PDF rendering.
- Web UI (Tauri): easier styling, but a browser engine costs far more memory.
- Pure-Rust PDF engine: no DLL, but less proven on real-world files.

## Layout
- `src/lib.rs`, `src/loader/*`: file decoding, no UI dependency.
- `src/main.rs`, `src/ui/*`: the egui app.
- `pdfium/pdfium.dll`: fetched by `scripts/fetch-pdfium.ps1` (pinned SHA-256), never committed.

## Loader contract
```rust
// loader/mod.rs
pub enum Kind { Pdf, Image, Text, Binary }            // Copy, Eq, Debug
pub fn detect(path: &Path) -> io::Result<Kind>;       // magic bytes first, then extension/UTF-8 sniff; reads <= 8 KiB
pub struct Bitmap { pub width: u32, pub height: u32, pub rgba: Vec<u8> } // straight-alpha RGBA8
pub type Waker = Arc<dyn Fn() + Send + Sync>;         // called after each event so the UI repaints

// loader/image.rs  (blocking; the UI calls it on a thread)
pub struct Frame { pub bitmap: Bitmap, pub delay_ms: u32 }
pub struct ImageDoc { pub frames: Vec<Frame>, pub original: [u32; 2], pub downscaled: bool }
pub fn load(path: &Path, max_side: u32) -> Result<ImageDoc, String>;

// loader/text.rs
impl TextDoc { pub fn open(&Path) -> Result<Self, String>; pub fn line_count(&self) -> usize;
  pub fn line(&self, i: usize) -> Cow<'_, str>;       // no newline, cut at 4000 chars
  pub fn find(&self, query: &str) -> Vec<usize>; }    // case-insensitive line numbers, max 10_000
impl BinDoc { pub fn open(&Path) -> Result<Self, String>; pub fn len(&self) -> usize;
  pub fn row(&self, i: usize) -> &[u8]; }             // 16 bytes per row

// loader/pdf.rs  (one worker thread owns PDFium; every method returns at once)
pub struct RenderKey { pub page: u32, pub width: u32 } // Copy, Eq, Hash, Debug; width in pixels
pub struct Hit { pub page: u32, pub rects: Vec<[f32; 4]> } // x0,y0,x1,y1 in 0..1, top-left origin
pub enum PdfEvent { Opened { pages: Vec<[f32; 2]> }, NeedsPassword, Failed(String),
  Page { key: RenderKey, bitmap: Bitmap }, PageFailed { key: RenderKey },
  Hits { query: String, hits: Vec<Hit>, done: bool }, PageText { page: u32, text: String } }
impl PdfHandle { pub fn open(path: PathBuf, password: Option<String>, waker: Waker) -> Self;
  pub fn set_wanted(&self, keys: Vec<RenderKey>);     // replaces the queue, first = most urgent
  pub fn search(&self, query: String);                // replaces any running search; "" cancels
  pub fn page_text(&self, page: u32);
  pub fn poll(&self) -> Option<PdfEvent>; }
// Dropping PdfHandle stops the worker and frees the document without blocking the UI.
```
PDFium is loaded only by absolute path: beside the exe, or `CARGO_MANIFEST_DIR/pdfium` in debug
builds. Never from the current directory or PATH, since a document folder could hold a planted DLL.
