mod common;
use common::TempFile;
use glimpsee::loader::text::{BinDoc, TextDoc};
use glimpsee::loader::{Kind, detect};

fn lines(bytes: &[u8]) -> Vec<String> {
    let file = TempFile::new(".txt", bytes);
    let doc = TextDoc::open(&file).unwrap();
    (0..doc.line_count()).map(|i| doc.line(i).into_owned()).collect()
}

fn utf16(text: &str, unit: fn(u16) -> [u8; 2]) -> Vec<u8> {
    format!("\u{feff}{text}").encode_utf16().flat_map(unit).collect()
}

#[test]
fn splits_lines() {
    assert_eq!(lines(b"a\r\nb\n\nc"), ["a", "b", "", "c"]);
    assert_eq!(lines(b"a\n"), ["a"]);
    assert_eq!(lines(b"\n"), [""]);
    assert_eq!(lines("\u{feff}h\u{e9}\n".as_bytes()), ["h\u{e9}"]);
}

#[test]
fn decodes_utf16() {
    // U+0A0A holds the newline byte twice without being a newline.
    let text = "one\r\n\u{0a0a}\u{1f600}\nlast";
    let expected = ["one", "\u{0a0a}\u{1f600}", "last"];
    assert_eq!(lines(&utf16(text, u16::to_le_bytes)), expected);
    assert_eq!(lines(&utf16(text, u16::to_be_bytes)), expected);
    assert_eq!(lines(&[0xff, 0xfe, b'a', 0, b'b']), ["a"]);
}

#[test]
fn invalid_utf8_is_replaced() {
    assert_eq!(lines(b"caf\xe9!"), ["caf\u{fffd}!"]);
}

#[test]
fn empty_and_bom_only_files() {
    assert!(lines(b"").is_empty());
    assert!(lines(b"\xef\xbb\xbf").is_empty());
    let file = TempFile::new(".txt", b"");
    let doc = TextDoc::open(&file).unwrap();
    assert_eq!(doc.line(0), "");
    assert_eq!(doc.line(usize::MAX), "");
    assert!(doc.find("a").is_empty());
}

#[test]
fn long_lines_are_cut_at_a_character() {
    for c in ["x", "\u{20ac}", "\u{1f600}"] {
        let line = &lines(c.repeat(5000).as_bytes())[0];
        assert_eq!(*line, c.repeat(4000));
    }
}

#[test]
fn find_ignores_case() {
    let file = TempFile::new(".txt", "Hello\nnope\nsay HELLO\n\u{c9}T\u{c9}\n".as_bytes());
    let doc = TextDoc::open(&file).unwrap();
    assert_eq!(doc.find("hello"), [0, 2]);
    assert_eq!(doc.find("\u{e9}t\u{e9}"), [3]);
    assert!(doc.find("").is_empty());
    assert!(doc.find("nope\nsay").is_empty());

    let file = TempFile::new(".txt", &utf16("a\nHello", u16::to_le_bytes));
    assert_eq!(TextDoc::open(&file).unwrap().find("hELLO"), [1]);
}

#[test]
fn find_is_capped() {
    let file = TempFile::new(".txt", &b"a\n".repeat(10_500));
    let doc = TextDoc::open(&file).unwrap();
    assert_eq!(doc.line_count(), 10_500);
    assert_eq!(doc.find("a").len(), 10_000);
}

#[test]
fn binary_rows() {
    let bytes: Vec<u8> = (0..40).collect();
    let file = TempFile::new(".bin", &bytes);
    let doc = BinDoc::open(&file).unwrap();
    assert_eq!(doc.len(), 40);
    assert_eq!(doc.row(1), &bytes[16..32]);
    assert_eq!(doc.row(2), &bytes[32..]);
    assert!(doc.row(3).is_empty());
    assert!(doc.row(usize::MAX).is_empty());

    let empty = TempFile::new(".bin", b"");
    let doc = BinDoc::open(&empty).unwrap();
    assert!(doc.is_empty() && doc.row(0).is_empty());
}

#[test]
fn detects_kinds() {
    let kind = |suffix, bytes: &[u8]| detect(&TempFile::new(suffix, bytes)).unwrap();
    // Content wins over a misleading extension.
    assert_eq!(kind(".txt", b"%PDF-1.7\n"), Kind::Pdf);
    assert_eq!(kind(".txt", b"\x89PNG\r\n\x1a\n"), Kind::Image);
    assert_eq!(kind(".png", b"not a picture"), Kind::Text);
    assert_eq!(kind(".pdf", b"junk first\n%PDF-1.4"), Kind::Pdf);
    assert_eq!(kind("", b"<?xml version='1.0'?><svg/>"), Kind::Image);
    assert_eq!(kind(".xml", b"<?xml version='1.0'?><a/>"), Kind::Text);
    assert_eq!(kind(".txt", b"BMW is a car maker from Munich"), Kind::Text);
    assert_eq!(kind(".log", b"caf\xe9 au lait, s'il vous plait"), Kind::Text);
    assert_eq!(kind(".txt", b"\xff\xfea\0"), Kind::Text);
    assert_eq!(kind(".rs", b""), Kind::Text);
    assert_eq!(kind(".dat", b"MZ\x90\0\x03\0"), Kind::Binary);
    // A character split by the end of the sniff window is still text.
    assert_eq!(kind(".txt", "x\u{20ac}".repeat(4096).as_bytes()), Kind::Text);
    assert!(detect("no/such/file".as_ref()).is_err());
}
