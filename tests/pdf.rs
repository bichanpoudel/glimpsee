mod common;
use common::TempFile;
use glimpsee::loader::Waker;
use glimpsee::loader::pdf::{Hit, PdfEvent, PdfHandle, RenderKey};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

const PORTRAIT: &str = "/MediaBox [0 0 612 792]";

/// Builds a PDF with one line of 24 pt text at (`x`, `y`) on each page.
fn pdf(pages: &[(&str, &str, i32, i32)], trailer: &str) -> Vec<u8> {
    let kids: String = (0..pages.len()).map(|i| format!("{} 0 R ", 4 + i * 2)).collect();
    let mut objects = vec![
        "<< /Type /Catalog /Pages 2 0 R >>".to_owned(),
        format!("<< /Type /Pages /Count {} /Kids [{kids}] >>", pages.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".to_owned(),
    ];
    for (i, (attributes, text, x, y)) in pages.iter().enumerate() {
        let contents = 5 + i * 2;
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R {attributes} /Contents {contents} 0 R \
             /Resources << /Font << /F1 3 0 R >> >> >>"
        ));
        let stream = format!("BT /F1 24 Tf {x} {y} Td ({text}) Tj ET");
        objects.push(format!("<< /Length {} >>\nstream\n{stream}\nendstream", stream.len()));
    }
    let mut out = "%PDF-1.4\n".to_owned();
    let mut xref = format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1);
    for (i, object) in objects.iter().enumerate() {
        xref += &format!("{:010} 00000 n \n", out.len());
        out += &format!("{} 0 obj\n{object}\nendobj\n", i + 1);
    }
    let start = out.len();
    out += &xref;
    out += &format!(
        "trailer\n<< /Size {} /Root 1 0 R {trailer} >>\nstartxref\n{start}\n%%EOF\n",
        objects.len() + 1
    );
    out.into_bytes()
}

fn no_wake() -> Waker {
    Arc::new(|| {})
}

fn open(path: &Path) -> PdfHandle {
    PdfHandle::open(path.to_owned(), None, no_wake())
}

fn next(pdf: &PdfHandle) -> PdfEvent {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(event) = pdf.poll() {
            return event;
        }
        assert!(Instant::now() < deadline, "no event");
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn opened(pdf: &PdfHandle) -> Vec<[f32; 2]> {
    match next(pdf) {
        PdfEvent::Opened { pages } => pages,
        other => panic!("{other:?}"),
    }
}

fn search(pdf: &PdfHandle, text: &str) -> Vec<Hit> {
    pdf.search(text.into());
    let mut all = Vec::new();
    loop {
        match next(pdf) {
            PdfEvent::Hits { query, hits, done } => {
                assert_eq!(query, text);
                all.extend(hits);
                if done {
                    return all;
                }
            }
            other => panic!("{other:?}"),
        }
    }
}

/// Bounds of all non-white pixels, as fractions of the page.
fn ink(pdf: &PdfHandle, page: u32) -> [f32; 4] {
    let key = RenderKey { page, width: 800 };
    pdf.set_wanted(vec![key]);
    let PdfEvent::Page { key: got, bitmap } = next(pdf) else {
        panic!("page did not render");
    };
    assert_eq!((got, bitmap.width), (key, 800));
    assert_eq!(bitmap.rgba.len(), (bitmap.width * bitmap.height * 4) as usize);
    let (w, h) = (bitmap.width as f32, bitmap.height as f32);
    let mut bounds = [1.0f32, 1.0, 0.0, 0.0];
    for (i, px) in bitmap.rgba.chunks(4).enumerate() {
        assert_eq!(px[3], 255);
        if px[0] < 128 {
            let x = (i as u32 % bitmap.width) as f32 / w;
            let y = (i as u32 / bitmap.width) as f32 / h;
            bounds = [bounds[0].min(x), bounds[1].min(y), bounds[2].max(x), bounds[3].max(y)];
        }
    }
    assert!(bounds[2] > bounds[0], "page is blank");
    bounds
}

#[test]
fn opens_renders_and_reads_text() {
    let file = TempFile::new(".pdf", &pdf(&[(PORTRAIT, "Hello", 72, 700)], ""));
    let pdf = open(&file);
    assert_eq!(opened(&pdf), [[612.0, 792.0]]);
    let [x0, y0, x1, y1] = ink(&pdf, 0);
    assert!(x0 > 0.1 && x1 < 0.3 && y0 > 0.05 && y1 < 0.15);
    pdf.page_text(0);
    assert!(matches!(next(&pdf), PdfEvent::PageText { page: 0, text } if text.trim() == "Hello"));
}

/// The rects must cover the ink however the page is rotated or cropped.
#[test]
fn search_rects_cover_the_word() {
    let pages = [
        (PORTRAIT, "Needle", 72, 700),
        ("/MediaBox [0 0 612 792] /Rotate 90", "Needle", 72, 700),
        ("/MediaBox [0 0 612 792] /CropBox [50 400 350 750]", "Needle", 72, 700),
        ("/MediaBox [-500 -500 -100 -100] /Rotate 180", "Needle", -400, -300),
        (PORTRAIT, "other", 72, 700),
    ];
    let file = TempFile::new(".pdf", &pdf(&pages, ""));
    let pdf = open(&file);
    assert_eq!(opened(&pdf)[1], [792.0, 612.0]);
    let hits = search(&pdf, "nEEdle");
    assert_eq!(hits.iter().map(|h| h.page).collect::<Vec<_>>(), [0, 1, 2, 3]);
    for hit in hits {
        let &[[x0, y0, x1, y1]] = hit.rects.as_slice() else {
            panic!("{hit:?}");
        };
        let [ix0, iy0, ix1, iy1] = ink(&pdf, hit.page);
        let slack = 0.01;
        assert!(x0 <= ix0 + slack && y0 <= iy0 + slack, "{hit:?}");
        assert!(x1 >= ix1 - slack && y1 >= iy1 - slack, "{hit:?}");
        let area = (x1 - x0) * (y1 - y0);
        assert!(area < 3.0 * (ix1 - ix0) * (iy1 - iy0), "too large: {hit:?}");
        pdf.page_text(hit.page);
        assert!(matches!(next(&pdf), PdfEvent::PageText { text, .. } if text.trim() == "Needle"));
    }
    assert!(search(&pdf, "missing").is_empty());
}

#[test]
fn newest_requests_win() {
    let page = (PORTRAIT, "aaaa", 72, 700);
    let file = TempFile::new(".pdf", &pdf(&vec![page; 200], ""));
    let pdf = open(&file);
    pdf.search("old".into());
    pdf.search("a".into());
    let old: Vec<_> = (0..200).map(|page| RenderKey { page, width: 900 }).collect();
    pdf.set_wanted(old);
    let wanted = [7, 3].map(|page| RenderKey { page, width: 50 });
    pdf.set_wanted(wanted.to_vec());
    opened(&pdf);
    let (mut rendered, mut hits) = (Vec::new(), 0);
    loop {
        match next(&pdf) {
            PdfEvent::Page { key, .. } => rendered.push(key),
            PdfEvent::Hits { query, hits: new, done } => {
                assert_eq!(query, "a");
                hits += new.len();
                if done {
                    break;
                }
            }
            other => panic!("{other:?}"),
        }
    }
    assert!(rendered.ends_with(&wanted) && rendered.len() <= 4, "{rendered:?}");
    assert_eq!(hits, 800);

    pdf.search("a".into());
    pdf.search(String::new());
    std::thread::sleep(Duration::from_millis(100));
    assert!(pdf.poll().is_none());
}

#[test]
fn asking_again_does_not_render_twice() {
    let file = TempFile::new(".pdf", &pdf(&[(PORTRAIT, "Hi", 72, 700)], ""));
    let pdf = open(&file);
    opened(&pdf);
    let key = RenderKey { page: 0, width: 100 };
    for _ in 0..50 {
        pdf.set_wanted(vec![key]);
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(matches!(next(&pdf), PdfEvent::Page { .. }));
    std::thread::sleep(Duration::from_millis(50));
    assert!(pdf.poll().is_none());
    pdf.set_wanted(vec![key]);
    assert!(matches!(next(&pdf), PdfEvent::Page { .. }));
}

#[test]
fn bad_pages_and_huge_sizes() {
    let tall = "/MediaBox [0 0 10 14400]";
    let file = TempFile::new(".pdf", &pdf(&[(PORTRAIT, "Hi", 72, 700), (tall, "x", 0, 0)], ""));
    let pdf = open(&file);
    opened(&pdf);
    let missing = RenderKey { page: 99, width: 100 };
    pdf.set_wanted(vec![missing]);
    assert!(matches!(next(&pdf), PdfEvent::PageFailed { key } if key == missing));
    pdf.page_text(u32::MAX);
    assert!(matches!(next(&pdf), PdfEvent::PageText { text, .. } if text.is_empty()));
    for page in [0, 1] {
        let width = u32::MAX;
        pdf.set_wanted(vec![RenderKey { page, width }]);
        let PdfEvent::Page { bitmap, .. } = next(&pdf) else {
            panic!("page {page}");
        };
        assert!(bitmap.width.max(bitmap.height) <= 8192);
        assert!(bitmap.rgba.len() <= 130 << 20);
    }
}

#[test]
fn password_and_damaged_files() {
    // A well-formed Standard handler whose user key matches no password we try.
    let key = "00".repeat(32);
    let locked = format!(
        "/Encrypt << /Filter /Standard /V 1 /R 2 /P -4 /O <{key}> /U <{key}> >> /ID [<00> <00>]"
    );
    let file = TempFile::new(".pdf", &pdf(&[(PORTRAIT, "Hi", 72, 700)], &locked));
    for password in [None, Some("wrong"), Some("nul\0nul")] {
        let pdf = PdfHandle::open(file.to_path_buf(), password.map(Into::into), no_wake());
        assert!(matches!(next(&pdf), PdfEvent::NeedsPassword));
    }

    let good = pdf(&[(PORTRAIT, "Hi", 72, 700)], "");
    for bytes in [&b""[..], b"%PDF-1.7\n", b"garbage", &good[..60]] {
        let file = TempFile::new(".pdf", bytes);
        assert!(matches!(next(&open(&file)), PdfEvent::Failed(_)));
    }
    assert!(matches!(next(&open("no/such.pdf".as_ref())), PdfEvent::Failed(_)));
}

/// Flips bytes everywhere: any outcome is fine except a crash or a missing answer.
#[test]
fn survives_corruption() {
    let good = pdf(&[(PORTRAIT, "Hello", 72, 700); 2], "");
    for i in (0..good.len()).step_by(7) {
        let mut bytes = good.clone();
        bytes[i] = bytes[i].wrapping_add(13);
        let file = TempFile::new(".pdf", &bytes);
        let pdf = open(&file);
        if let PdfEvent::Opened { .. } = next(&pdf) {
            pdf.set_wanted(vec![RenderKey { page: 0, width: 60 }]);
            next(&pdf);
            search(&pdf, "l");
        }
    }
}

#[test]
fn many_documents_at_once() {
    let file = TempFile::new(".pdf", &pdf(&[(PORTRAIT, "Hello", 72, 700); 20], ""));
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| {
                for _ in 0..10 {
                    let wakes = Arc::new(AtomicU32::new(0));
                    let count = wakes.clone();
                    let waker: Waker = Arc::new(move || {
                        count.fetch_add(1, Ordering::Relaxed);
                    });
                    let pdf = PdfHandle::open(file.to_path_buf(), None, waker);
                    let keys = (0..20).map(|page| RenderKey { page, width: 80 }).collect();
                    pdf.set_wanted(keys);
                    pdf.search("hello".into());
                    // Dropped with most of the work still queued.
                    opened(&pdf);
                    next(&pdf);
                    std::thread::sleep(Duration::from_millis(1));
                    assert!(wakes.load(Ordering::Relaxed) >= 2);
                }
            });
        }
    });
}

#[test]
fn drop_returns_at_once() {
    let file = TempFile::new(".pdf", &pdf(&[(PORTRAIT, "Hello", 72, 700); 5], ""));
    let pdf = open(&file);
    opened(&pdf);
    let keys = (0..5).map(|page| RenderKey { page, width: 8000 }).collect();
    pdf.set_wanted(keys);
    let start = Instant::now();
    drop(pdf);
    assert!(start.elapsed() < Duration::from_millis(100));
}
