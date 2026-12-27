//! Memory-mapped text and byte views; only the visible rows are ever decoded.
use std::borrow::Cow;
use std::fs::File;
use std::path::Path;

use memmap2::Mmap;

const MAX_LINE_CHARS: usize = 4000;
const MAX_LINES: usize = 50_000_000;
const MAX_FOUND: usize = 10_000;
const ROW: usize = 16;

/// A mapped file. `None` when empty, because a zero-length map is an error.
struct Map(Option<Mmap>);

impl Map {
    fn open(path: &Path) -> Result<Self, String> {
        let file = File::open(path).map_err(|e| e.to_string())?;
        let len = file.metadata().map_err(|e| e.to_string())?.len();
        if len == 0 {
            return Ok(Self(None));
        }
        // SAFETY: read-only map. Windows refuses to truncate a mapped file, and
        // we never assume the bytes stay the same between reads.
        let map = unsafe { Mmap::map(&file) }.map_err(|e| e.to_string())?;
        Ok(Self(Some(map)))
    }

    fn bytes(&self) -> &[u8] {
        self.0.as_deref().unwrap_or_default()
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Encoding {
    Utf8,
    Utf16Le,
    Utf16Be,
}

pub struct TextDoc {
    map: Map,
    encoding: Encoding,
    /// Byte offset of each line start, plus the end of the last line.
    starts: Vec<usize>,
}

impl TextDoc {
    pub fn open(path: &Path) -> Result<Self, String> {
        let map = Map::open(path)?;
        let bytes = map.bytes();
        let (encoding, bom) = match bytes {
            [0xef, 0xbb, 0xbf, ..] => (Encoding::Utf8, 3),
            [0xff, 0xfe, ..] => (Encoding::Utf16Le, 2),
            [0xfe, 0xff, ..] => (Encoding::Utf16Be, 2),
            _ => (Encoding::Utf8, 0),
        };
        let starts = index_lines(bytes, bom, encoding)?;
        Ok(Self { map, encoding, starts })
    }

    pub fn line_count(&self) -> usize {
        self.starts.len() - 1
    }

    /// Line `i` without its newline, cut at 4000 characters.
    pub fn line(&self, i: usize) -> Cow<'_, str> {
        let raw = self.raw_line(i);
        // No encoding here needs more than 4 bytes per character.
        let text = self.decode(&raw[..raw.len().min(MAX_LINE_CHARS * 4)]);
        match text.char_indices().nth(MAX_LINE_CHARS) {
            None => text,
            Some((end, _)) => match text {
                Cow::Borrowed(s) => Cow::Borrowed(&s[..end]),
                Cow::Owned(mut s) => {
                    s.truncate(end);
                    Cow::Owned(s)
                }
            },
        }
    }

    /// Lines containing `query`, ignoring case; at most 10 000.
    pub fn find(&self, query: &str) -> Vec<usize> {
        if query.is_empty() {
            return Vec::new();
        }
        let ascii = query.is_ascii() && self.encoding == Encoding::Utf8;
        let lower = query.to_lowercase();
        (0..self.line_count())
            .filter(|&i| {
                let raw = self.raw_line(i);
                if ascii {
                    contains_ascii(raw, lower.as_bytes())
                } else {
                    self.decode(raw).to_lowercase().contains(&lower)
                }
            })
            .take(MAX_FOUND)
            .collect()
    }

    fn raw_line(&self, i: usize) -> &[u8] {
        let Some(&[start, end]) = self.starts.get(i..).and_then(|s| s.first_chunk()) else {
            return &[];
        };
        let mut line = &self.map.bytes()[start..end];
        let (lf, cr): (&[u8], &[u8]) = match self.encoding {
            Encoding::Utf8 => (b"\n", b"\r"),
            Encoding::Utf16Le => (b"\n\0", b"\r\0"),
            Encoding::Utf16Be => (b"\0\n", b"\0\r"),
        };
        if let Some(rest) = line.strip_suffix(lf) {
            line = rest.strip_suffix(cr).unwrap_or(rest);
        }
        line
    }

    fn decode<'a>(&self, raw: &'a [u8]) -> Cow<'a, str> {
        let unit = match self.encoding {
            Encoding::Utf8 => return String::from_utf8_lossy(raw),
            Encoding::Utf16Le => u16::from_le_bytes,
            Encoding::Utf16Be => u16::from_be_bytes,
        };
        let units = raw.as_chunks().0.iter().map(|c| unit(*c));
        char::decode_utf16(units)
            .map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
            .collect::<String>()
            .into()
    }
}

fn index_lines(bytes: &[u8], bom: usize, encoding: Encoding) -> Result<Vec<usize>, String> {
    let mut starts = vec![bom];
    let mut push = |end: usize| {
        if starts.len() > MAX_LINES {
            return Err("This file has too many lines to show".to_owned());
        }
        starts.push(end);
        Ok(())
    };
    if encoding == Encoding::Utf8 {
        for (i, _) in bytes.iter().enumerate().filter(|(_, b)| **b == b'\n') {
            push(i + 1)?;
        }
    } else {
        let newline = if encoding == Encoding::Utf16Le { *b"\n\0" } else { *b"\0\n" };
        for (i, &unit) in bytes.as_chunks().0.iter().enumerate() {
            if unit == newline {
                push((i + 1) * 2)?;
            }
        }
    }
    if starts.last() != Some(&bytes.len()) {
        starts.push(bytes.len());
    }
    starts.shrink_to_fit();
    Ok(starts)
}

fn contains_ascii(line: &[u8], lower: &[u8]) -> bool {
    line.windows(lower.len())
        .any(|w| w[0].to_ascii_lowercase() == lower[0] && w.eq_ignore_ascii_case(lower))
}

pub struct BinDoc {
    map: Map,
}

impl BinDoc {
    pub fn open(path: &Path) -> Result<Self, String> {
        Map::open(path).map(|map| Self { map })
    }

    /// Size in bytes.
    pub fn len(&self) -> usize {
        self.map.bytes().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The 16 bytes of row `i`; shorter at the end of the file, empty past it.
    pub fn row(&self, i: usize) -> &[u8] {
        self.map.bytes().chunks(ROW).nth(i).unwrap_or_default()
    }
}
