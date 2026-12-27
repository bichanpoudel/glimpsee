//! Turns files into plain data the UI can draw.
pub mod image;
pub mod pdf;
pub mod text;

use std::fs::File;
use std::io::{self, Read};
use std::path::Path;
use std::sync::Arc;

use ::image::ImageFormat;

const SNIFF_BYTES: u64 = 8 * 1024;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Pdf,
    Image,
    Text,
    Binary,
}

/// Straight-alpha RGBA8, rows packed without padding.
#[derive(Clone, PartialEq, Eq)]
pub struct Bitmap {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl std::fmt::Debug for Bitmap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Bitmap({}x{})", self.width, self.height)
    }
}

/// Called after each event so the UI repaints.
pub type Waker = Arc<dyn Fn() + Send + Sync>;

/// Decides how to show a file from its first bytes, then its extension.
pub fn detect(path: &Path) -> io::Result<Kind> {
    let mut head = Vec::new();
    File::open(path)?.take(SNIFF_BYTES).read_to_end(&mut head)?;

    let is = |ext: &str| path.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext));
    if head.starts_with(b"%PDF-") {
        return Ok(Kind::Pdf);
    }
    if image_format(&head).is_some() || is_svg(&head) {
        return Ok(Kind::Image);
    }
    if is("pdf") {
        return Ok(Kind::Pdf);
    }
    if is("svg") || (is("svgz") && head.starts_with(&GZIP_MAGIC)) {
        return Ok(Kind::Image);
    }
    Ok(if looks_like_text(&head) { Kind::Text } else { Kind::Binary })
}

const GZIP_MAGIC: [u8; 2] = [0x1f, 0x8b];

/// The raster format of `head`, if it is one we can decode.
fn image_format(head: &[u8]) -> Option<ImageFormat> {
    use ImageFormat::*;
    match ::image::guess_format(head).ok()? {
        // "BM" alone would claim ordinary text, so check the header size too.
        Bmp => matches!(head.get(14..18), Some([12..=124, 0, 0, 0])).then_some(Bmp),
        format @ (Png | Jpeg | Gif | WebP | Tiff | Ico) => Some(format),
        _ => None,
    }
}

fn is_svg(head: &[u8]) -> bool {
    let text = String::from_utf8_lossy(head);
    let text = text.trim_start_matches('\u{feff}').trim_start();
    text.starts_with("<svg")
        || text.starts_with("<!DOCTYPE svg")
        || ((text.starts_with("<?xml") || text.starts_with("<!--")) && text.contains("<svg"))
}

fn looks_like_text(head: &[u8]) -> bool {
    if head.starts_with(&[0xff, 0xfe]) || head.starts_with(&[0xfe, 0xff]) {
        return true;
    }
    if head.contains(&0) {
        return false;
    }
    match std::str::from_utf8(head) {
        Ok(_) => true,
        // The sniff window may end inside a character.
        Err(e) if e.error_len().is_none() => true,
        // Probably a legacy 8-bit encoding if it is mostly printable ASCII.
        Err(_) => {
            let control = |b: &u8| *b < 32 && !matches!(b, b'\t' | b'\n' | b'\r' | 0x0c | 0x1b);
            let high = head.iter().filter(|b| **b >= 128).count();
            !head.iter().any(control) && high * 3 < head.len()
        }
    }
}
