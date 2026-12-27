//! PDF rendering, search and text through PDFium, on one worker thread per document.
use std::collections::VecDeque;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError};

use pdfium_render::prelude::*;

use super::{Bitmap, Waker};

const MAX_SIDE: f32 = 8192.0;
const MAX_PIXELS: f32 = (32 << 20) as f32;
const MAX_HITS: usize = 10_000;
/// Used when a damaged page has no usable size: US Letter, in points.
const DEFAULT_SIZE: [f32; 2] = [612.0, 792.0];

/// `width` is in pixels. Very large requests give a smaller bitmap of the same shape.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct RenderKey {
    pub page: u32,
    pub width: u32,
}

/// One search match; it has several rects when it wraps over lines.
#[derive(Clone, PartialEq, Debug)]
pub struct Hit {
    pub page: u32,
    /// x0, y0, x1, y1 as fractions of the page, from its top-left corner.
    pub rects: Vec<[f32; 4]>,
}

#[derive(Debug)]
pub enum PdfEvent {
    /// Page sizes in points.
    Opened {
        pages: Vec<[f32; 2]>,
    },
    /// No password was given, or it was wrong. Open again with another one.
    NeedsPassword,
    Failed(String),
    Page {
        key: RenderKey,
        bitmap: Bitmap,
    },
    PageFailed {
        key: RenderKey,
    },
    /// Only the hits found since the previous `Hits` event, in page order.
    Hits {
        query: String,
        hits: Vec<Hit>,
        done: bool,
    },
    PageText {
        page: u32,
        text: String,
    },
}

#[derive(Clone)]
struct Search {
    id: u64,
    query: String,
    page: u32,
    found: usize,
}

#[derive(Default)]
struct State {
    wanted: VecDeque<RenderKey>,
    /// Being rendered, or rendered but not polled yet; asking again must not repeat them.
    in_flight: Vec<RenderKey>,
    texts: VecDeque<u32>,
    search: Option<Search>,
    search_id: u64,
    stop: bool,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    work: Condvar,
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn update(&self, change: impl FnOnce(&mut State)) {
        change(&mut self.state());
        self.work.notify_one();
    }

    /// Sleeps until there is something to do; `None` means stop.
    fn next_job(&self) -> Option<Job> {
        let mut state = self.state();
        loop {
            if state.stop {
                return None;
            }
            if let Some(key) = state.wanted.pop_front() {
                state.in_flight.push(key);
                return Some(Job::Render(key));
            }
            if let Some(page) = state.texts.pop_front() {
                return Some(Job::Text(page));
            }
            if let Some(search) = &state.search {
                return Some(Job::Search(search.clone()));
            }
            state = self.work.wait(state).unwrap_or_else(PoisonError::into_inner);
        }
    }
}

enum Job {
    Render(RenderKey),
    Text(u32),
    Search(Search),
}

/// Events carry the search they belong to, so results of a replaced search are dropped.
type Message = (u64, PdfEvent);

pub struct PdfHandle {
    shared: Arc<Shared>,
    events: Receiver<Message>,
}

impl PdfHandle {
    pub fn open(path: PathBuf, password: Option<String>, waker: Waker) -> Self {
        let shared = Arc::new(Shared::default());
        let (sender, events) = channel();
        let out = Output { sender, waker };
        let worker = {
            let (shared, out) = (shared.clone(), out.clone());
            move || run(&path, password.as_deref(), &shared, &out)
        };
        if let Err(e) = std::thread::Builder::new().name("pdf".into()).spawn(worker) {
            out.send(PdfEvent::Failed(e.to_string()));
        }
        Self { shared, events }
    }

    /// Replaces the render queue; the first key is the most urgent.
    pub fn set_wanted(&self, keys: Vec<RenderKey>) {
        self.shared.update(|s| {
            s.wanted = keys.into();
            let State { wanted, in_flight, .. } = s;
            wanted.retain(|key| !in_flight.contains(key));
        });
    }

    /// Replaces any running search; an empty query cancels it.
    pub fn search(&self, query: String) {
        self.shared.update(|s| {
            s.search_id += 1;
            s.search =
                (!query.is_empty()).then_some(Search { id: s.search_id, query, page: 0, found: 0 });
        });
    }

    pub fn page_text(&self, page: u32) {
        self.shared.update(|s| s.texts.push_back(page));
    }

    pub fn poll(&self) -> Option<PdfEvent> {
        loop {
            let (search, event) = self.events.try_recv().ok()?;
            let mut state = self.shared.state();
            match &event {
                PdfEvent::Hits { .. } if search != state.search_id => continue,
                PdfEvent::Page { key, .. } | PdfEvent::PageFailed { key } => {
                    state.in_flight.retain(|k| k != key);
                }
                _ => {}
            }
            return Some(event);
        }
    }
}

impl Drop for PdfHandle {
    fn drop(&mut self) {
        self.shared.update(|s| s.stop = true);
    }
}

#[derive(Clone)]
struct Output {
    sender: Sender<Message>,
    waker: Waker,
}

impl Output {
    fn send(&self, event: PdfEvent) {
        self.send_for(0, event);
    }

    fn send_for(&self, search: u64, event: PdfEvent) {
        // The handle may be gone already; then nobody needs the event.
        if self.sender.send((search, event)).is_ok() {
            (self.waker)();
        }
    }
}

fn run(path: &Path, password: Option<&str>, shared: &Shared, out: &Output) {
    // A NUL cannot be part of a password and would panic inside the bindings.
    if password.is_some_and(|p| p.contains('\0')) {
        return out.send(PdfEvent::NeedsPassword);
    }
    let opened = exclusive(|| {
        if shared.state().stop {
            return Err(PdfEvent::Failed("Closed".into()));
        }
        open(path, password)
    });
    let (doc, pages) = match opened.unwrap_or_else(|| Err(damaged())) {
        Ok(opened) => opened,
        Err(event) => return out.send(event),
    };
    let count = pages.len() as u32;
    out.send(PdfEvent::Opened { pages });

    while let Some(job) = shared.next_job() {
        match job {
            Job::Render(key) => {
                let bitmap = exclusive(|| render(&doc, key)).flatten();
                out.send(match bitmap {
                    Some(bitmap) => PdfEvent::Page { key, bitmap },
                    None => PdfEvent::PageFailed { key },
                });
            }
            Job::Text(page) => {
                let text = exclusive(|| page_text(&doc, page)).flatten();
                let text = text.unwrap_or_default();
                out.send(PdfEvent::PageText { page, text });
            }
            Job::Search(search) => step_search(&doc, search, count, shared, out),
        }
    }
    exclusive(|| drop(doc));
}

/// Searches one page, so that renders can run in between.
fn step_search(doc: &PdfDocument, search: Search, count: u32, shared: &Shared, out: &Output) {
    let room = MAX_HITS - search.found;
    let hits =
        exclusive(|| find(doc, search.page, &search.query, room)).flatten().unwrap_or_default();
    let page = search.page + 1;
    let found = search.found + hits.len();
    let done = page >= count || found >= MAX_HITS;
    {
        let mut state = shared.state();
        match &mut state.search {
            Some(current) if current.id == search.id => {
                current.page = page;
                current.found = found;
            }
            _ => return,
        }
        if done {
            state.search = None;
        }
    }
    if done || !hits.is_empty() {
        let query = search.query;
        out.send_for(search.id, PdfEvent::Hits { query, hits, done });
    }
}

/// PDFium is not thread-safe and reports errors through a global, so every use of it,
/// from any document, goes through this lock. `None` if it panicked.
fn exclusive<T>(f: impl FnOnce() -> T) -> Option<T> {
    static PDFIUM_IN_USE: Mutex<()> = Mutex::new(());
    let _guard = PDFIUM_IN_USE.lock().unwrap_or_else(PoisonError::into_inner);
    catch_unwind(AssertUnwindSafe(f)).ok()
}

fn pdfium() -> Result<&'static Pdfium, String> {
    static PDFIUM: OnceLock<Result<Pdfium, String>> = OnceLock::new();
    PDFIUM
        .get_or_init(|| {
            let dll = library_path().ok_or("pdfium.dll is missing. Please reinstall Glimpsee.")?;
            Pdfium::bind_to_library(dll)
                .map(Pdfium::new)
                .map_err(|e| format!("pdfium.dll could not be loaded: {e}"))
        })
        .as_ref()
        .map_err(Clone::clone)
}

/// Absolute paths only: a DLL planted beside a document must never be loaded.
fn library_path() -> Option<PathBuf> {
    let name = Pdfium::pdfium_platform_library_name();
    let beside_exe = std::env::current_exe().ok()?.with_file_name(&name);
    let in_repo = cfg!(debug_assertions)
        .then(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("pdfium").join(&name));
    [Some(beside_exe), in_repo]
        .into_iter()
        .flatten()
        .find(|path| path.is_absolute() && path.is_file())
}

/// PDFium takes a short read for a complete one, so always fill the buffer.
struct FullReads(File);

impl Read for FullReads {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0.read_exact(buf).map(|()| buf.len())
    }
}

impl Seek for FullReads {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.0.seek(pos)
    }
}

fn damaged() -> PdfEvent {
    PdfEvent::Failed("This PDF is damaged and cannot be opened".into())
}

type Opened = (PdfDocument<'static>, Vec<[f32; 2]>);

fn open(path: &Path, password: Option<&str>) -> Result<Opened, PdfEvent> {
    let failed = |e: io::Error| PdfEvent::Failed(e.to_string());
    let file = File::open(path).map_err(failed)?;
    // PDFium's C interface has 32-bit offsets on Windows.
    if file.metadata().map_err(failed)?.len() > u32::MAX.into() {
        return Err(PdfEvent::Failed("PDFs over 4 GB are not supported".into()));
    }
    let doc = pdfium()
        .map_err(PdfEvent::Failed)?
        .load_pdf_from_reader(FullReads(file), password)
        .map_err(|e| match e {
        PdfiumError::PdfiumLibraryInternalError(PdfiumInternalError::PasswordError) => {
            PdfEvent::NeedsPassword
        }
        PdfiumError::PdfiumLibraryInternalError(PdfiumInternalError::SecurityError) => {
            PdfEvent::Failed("This PDF uses an unsupported kind of encryption".into())
        }
        _ => damaged(),
    })?;
    let pages: Vec<_> = doc
        .pages()
        .as_range()
        .map(|i| {
            doc.pages()
                .page_size(i)
                .map(|size| [size.width().value, size.height().value])
                .ok()
                .filter(|size| size.iter().all(|v| v.is_finite() && *v > 0.0))
                .unwrap_or(DEFAULT_SIZE)
        })
        .collect();
    if pages.is_empty() {
        return Err(damaged());
    }
    Ok((doc, pages))
}

fn load_page<'a>(doc: &'a PdfDocument, page: u32) -> Option<PdfPage<'a>> {
    doc.pages().get(page.try_into().ok()?).ok()
}

fn render(doc: &PdfDocument, key: RenderKey) -> Option<Bitmap> {
    let page = load_page(doc, key.page)?;
    let (width, height) = render_size(key.width, page.width().value, page.height().value)?;
    let config = PdfRenderConfig::new()
        .set_fixed_size(width, height)
        .set_format(PdfBitmapFormat::BGRA)
        .set_reverse_byte_order(true);
    let rgba = page.render_with_config(&config).ok()?.as_rgba_bytes();
    let (width, height) = (width as u32, height as u32);
    (rgba.len() as u64 == u64::from(width) * u64::from(height) * 4).then_some(Bitmap {
        width,
        height,
        rgba,
    })
}

/// Pixel size for a page of `w` x `h` points, keeping its shape within the caps.
fn render_size(wanted: u32, w: f32, h: f32) -> Option<(i32, i32)> {
    let aspect = h / w;
    if !aspect.is_finite() || aspect <= 0.0 {
        return None;
    }
    let width = (wanted.max(1) as f32)
        .min(MAX_SIDE)
        .min(MAX_SIDE / aspect)
        .min((MAX_PIXELS / aspect).sqrt());
    let side = |v: f32| v.round().clamp(1.0, MAX_SIDE) as i32;
    Some((side(width), side(width * aspect)))
}

fn page_text(doc: &PdfDocument, page: u32) -> Option<String> {
    let page = load_page(doc, page)?;
    // `all()` would miss text on rotated pages and pages with an offset crop box.
    let everywhere = PdfRect::new_from_values(-1e6, -1e6, 1e6, 1e6);
    Some(page.text().ok()?.inside_rect(everywhere))
}

fn find(doc: &PdfDocument, index: u32, query: &str, limit: usize) -> Option<Vec<Hit>> {
    let page = load_page(doc, index)?;
    let text = page.text().ok()?;
    let search = text.search(query, &PdfSearchOptions::new()).ok()?;

    // Mapping through a virtual bitmap accounts for page rotation and crop box.
    const GRID: i32 = 1 << 16;
    let grid = PdfRenderConfig::new().set_fixed_size(GRID, GRID);
    let map = |x, y| {
        let (x, y) = page.points_to_pixels(x, y, &grid).ok()?;
        let unit = |v: i32| (v as f32 / GRID as f32).clamp(0.0, 1.0);
        Some((unit(x), unit(y)))
    };
    let to_unit = |rect: PdfRect| {
        let (ax, ay) = map(rect.left(), rect.top())?;
        let (bx, by) = map(rect.right(), rect.bottom())?;
        Some([ax.min(bx), ay.min(by), ax.max(bx), ay.max(by)])
    };

    let mut hits = Vec::new();
    while hits.len() < limit
        && let Some(found) = search.find_next()
    {
        let rects = found.iter().filter_map(|s| to_unit(s.bounds())).collect();
        hits.push(Hit { page: index, rects });
    }
    Some(hits)
}
