//! Drives the whole interface without a window.
use super::*;
use eframe::egui::{Event, RawInput, Rect, pos2};
use std::fmt::Write;
use std::time::{Duration, Instant};

struct Driver {
    ctx: Context,
    app: App,
    start: Instant,
}

impl Driver {
    fn open(path: &Path) -> Self {
        let ctx = Context::default();
        let app = App::new(&ctx, Some(path.to_owned()));
        Self { ctx, app, start: Instant::now() }
    }

    fn frame(&mut self, events: Vec<Event>) {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1000.0, 700.0))),
            max_texture_side: Some(4096),
            time: Some(self.start.elapsed().as_secs_f64()),
            focused: true,
            events,
            ..Default::default()
        };
        let app = &mut self.app;
        let mut output = self.ctx.run_ui(input, |ui| app.show(ui));
        // There is no painter here to take the textures.
        output.textures_delta.clear();
    }

    fn until(&mut self, what: &str, done: impl Fn(&App) -> bool) {
        let limit = Instant::now() + Duration::from_secs(20);
        while !done(&self.app) {
            assert!(Instant::now() < limit, "timed out waiting for: {what}");
            self.frame(vec![]);
            std::thread::sleep(Duration::from_millis(5));
        }
        self.frame(vec![]);
    }

    fn key(&mut self, modifiers: Modifiers, key: Key) {
        for pressed in [true, false] {
            let event = Event::Key { key, physical_key: None, pressed, repeat: false, modifiers };
            self.frame(vec![Event::ModifiersChanged(modifiers), event]);
        }
        self.frame(vec![Event::ModifiersChanged(Modifiers::NONE)]);
    }

    fn pdf(&self) -> &pdf::PdfView {
        match &self.app.doc {
            Doc::Pdf(view) => view,
            _ => panic!("no PDF is open"),
        }
    }
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("glimpsee-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A PDF whose pages each say "Chapter N".
fn chapters(count: usize) -> Vec<u8> {
    let kids: String = (0..count).map(|i| format!("{} 0 R ", 4 + i * 2)).collect();
    let mut objects = vec![
        "<</Type/Catalog/Pages 2 0 R>>".to_owned(),
        format!("<</Type/Pages/Count {count}/Kids[{kids}]>>"),
        "<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>".to_owned(),
    ];
    for i in 0..count {
        let text = format!("BT /F 24 Tf 72 700 Td (Chapter {}) Tj ET", i + 1);
        objects.push(format!(
            "<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]\
             /Resources<</Font<</F 3 0 R>>>>/Contents {} 0 R>>",
            5 + i * 2
        ));
        objects.push(format!("<</Length {}>>stream\n{text}\nendstream", text.len()));
    }
    let mut out = String::from("%PDF-1.4\n");
    let mut offsets = Vec::new();
    for (i, object) in objects.iter().enumerate() {
        offsets.push(out.len());
        writeln!(out, "{} 0 obj{object}endobj", i + 1).unwrap();
    }
    let xref = out.len();
    write!(out, "xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).unwrap();
    for offset in offsets {
        writeln!(out, "{offset:010} 00000 n ").unwrap();
    }
    let size = objects.len() + 1;
    write!(out, "trailer<</Size {size}/Root 1 0 R>>\nstartxref\n{xref}\n%%EOF").unwrap();
    out.into_bytes()
}

#[test]
fn pdf_paging_search_and_zoom() {
    let path = folder("pdf").join("book.pdf");
    std::fs::write(&path, chapters(12)).unwrap();
    let mut d = Driver::open(&path);
    d.until("the PDF to open", |a| matches!(&a.doc, Doc::Pdf(v) if v.pages.len() == 12));

    d.key(Modifiers::NONE, Key::ArrowRight);
    d.key(Modifiers::NONE, Key::ArrowRight);
    assert_eq!(d.pdf().current, 2);

    // Changing the zoom or rotation must not lose the page.
    for key in [Key::F, Key::R, Key::R, Key::F] {
        d.key(Modifiers::NONE, key);
        assert_eq!(d.pdf().current, 2, "after {key:?}");
    }
    d.key(Modifiers::NONE, Key::ArrowLeft);
    assert_eq!(d.pdf().current, 1);
    d.key(Modifiers::NONE, Key::End);
    assert_eq!(d.pdf().current, 11);
    d.key(Modifiers::NONE, Key::Home);
    for _ in 0..4 {
        d.key(Modifiers::NONE, Key::ArrowRight);
    }

    // "Chapter" is on every page: the search starts from the page being read.
    d.key(Modifiers::COMMAND, Key::F);
    d.frame(vec![Event::Text("chapter".into())]);
    d.key(Modifiers::NONE, Key::Enter);
    d.until("the search", |a| matches!(&a.doc, Doc::Pdf(v) if !v.searching));
    assert_eq!((d.pdf().hits.len(), d.pdf().hit, d.pdf().current), (12, 4, 4));
    d.key(Modifiers::NONE, Key::Enter);
    assert_eq!(d.pdf().current, 5);
    d.key(Modifiers::SHIFT, Key::Enter);
    assert_eq!(d.pdf().current, 4);

    // Escape closes the find bar first.
    d.key(Modifiers::NONE, Key::Escape);
    assert!(!d.app.finding && d.pdf().hits.is_empty());
}

#[test]
fn moves_between_files_of_every_kind() {
    let dir = folder("mixed");
    let icon = include_bytes!("../../assets/icon.png");
    std::fs::write(dir.join("1.txt"), "first\nsecond\n").unwrap();
    std::fs::write(dir.join("2.png"), icon).unwrap();
    std::fs::write(dir.join("3.bin"), [0u8, 159, 146, 150, 0, 1, 2]).unwrap();
    std::fs::write(dir.join("4.png"), &icon[..60]).unwrap();
    std::fs::write(dir.join("5.txt"), "").unwrap();

    let mut d = Driver::open(&dir.join("1.txt"));
    d.until("text", |a| matches!(a.doc, Doc::Text(_)) && a.files.len() == 5);
    d.key(Modifiers::NONE, Key::ArrowRight);
    d.until("an image", |a| matches!(a.doc, Doc::Image(_)));
    d.key(Modifiers::NONE, Key::R);
    d.key(Modifiers::NONE, Key::ArrowRight);
    d.until("bytes", |a| matches!(a.doc, Doc::Bytes(_)));
    d.key(Modifiers::NONE, Key::ArrowRight);
    d.until("a damaged image to be reported", |a| matches!(a.doc, Doc::Failed(_)));
    d.key(Modifiers::NONE, Key::ArrowRight);
    d.until("an empty file", |a| matches!(a.doc, Doc::Text(_)));
    d.key(Modifiers::NONE, Key::ArrowRight);
    assert_eq!(d.app.index, 4, "stays on the last file");
}
