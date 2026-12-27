mod common;
use common::TempFile;
use glimpsee::loader::image::{ImageDoc, load};
use glimpsee::loader::{Kind, detect};
use image::codecs::gif::GifEncoder;
use image::{Delay, DynamicImage, Frame, ImageFormat, Rgb, RgbImage, Rgba, RgbaImage};
use std::io::Cursor;

const RED: [u8; 4] = [255, 0, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];

fn encode(image: &DynamicImage, format: ImageFormat) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    image.write_to(&mut out, format).unwrap();
    out.into_inner()
}

fn open(suffix: &str, bytes: &[u8], max_side: u32) -> Result<ImageDoc, String> {
    load(&TempFile::new(suffix, bytes), max_side)
}

fn pixel(doc: &ImageDoc, x: u32, y: u32) -> [u8; 4] {
    let b = &doc.frames[0].bitmap;
    let at = ((y * b.width + x) * 4) as usize;
    b.rgba[at..at + 4].try_into().unwrap()
}

fn size(doc: &ImageDoc) -> [u32; 2] {
    let b = &doc.frames[0].bitmap;
    assert_eq!(b.rgba.len(), (b.width * b.height * 4) as usize);
    [b.width, b.height]
}

#[test]
fn opens_every_still_format() {
    use ImageFormat::*;
    let image = DynamicImage::from(RgbImage::from_pixel(20, 10, Rgb([255, 0, 0])));
    for format in [Png, Jpeg, Gif, WebP, Bmp, Tiff, Ico] {
        // Icons may only hold RGBA pictures.
        let image = match format {
            Ico => image.to_rgba8().into(),
            _ => image.clone(),
        };
        let file = TempFile::new(".dat", &encode(&image, format));
        assert_eq!(detect(&file).unwrap(), Kind::Image, "{format:?}");
        let doc = load(&file, 4096).unwrap();
        assert_eq!((size(&doc), doc.original), ([20, 10], [20, 10]), "{format:?}");
        assert!(!doc.downscaled && doc.frames.len() == 1 && doc.frames[0].delay_ms == 0);
        let [r, g, b, a] = pixel(&doc, 5, 5);
        assert!(r > 250 && g < 5 && b < 5 && a == 255, "{format:?}");
    }
}

#[test]
fn keeps_straight_alpha() {
    let color = [200, 100, 50, 128];
    let image = RgbaImage::from_pixel(4, 4, Rgba(color));
    let doc = open(".png", &encode(&image.into(), ImageFormat::Png), 64).unwrap();
    assert_eq!(pixel(&doc, 1, 1), color);
}

#[test]
fn downscales_to_max_side() {
    let png = |w, h| encode(&DynamicImage::new_rgb8(w, h), ImageFormat::Png);
    let doc = open(".png", &png(400, 100), 100).unwrap();
    assert_eq!((size(&doc), doc.original), ([100, 25], [400, 100]));
    assert!(doc.downscaled);
    let thin = open(".png", &png(1000, 1), 10).unwrap();
    assert_eq!(size(&thin), [10, 1]);
}

#[test]
fn applies_exif_orientation() {
    // Red on the left, blue on the right; orientation 6 turns it clockwise.
    let image =
        RgbImage::from_fn(32, 16, |x, _| Rgb(if x < 16 { [255, 0, 0] } else { [0, 0, 255] }));
    let jpeg = encode(&image.into(), ImageFormat::Jpeg);
    let exif =
        b"\xff\xe1\x00\x22Exif\0\0II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0";
    let bytes = [&jpeg[..2], exif, &jpeg[2..]].concat();
    let doc = open(".jpg", &bytes, 4096).unwrap();
    assert_eq!((size(&doc), doc.original), ([16, 32], [16, 32]));
    assert!(!doc.downscaled);
    assert!(pixel(&doc, 8, 4)[0] > 200 && pixel(&doc, 8, 28)[2] > 200);
}

fn gif(w: u32, h: u32, delays: &[u32]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = GifEncoder::new_with_speed(&mut out, 30);
    for (i, ms) in delays.iter().enumerate() {
        let color = Rgba(if i % 2 == 0 { RED } else { BLUE });
        let image = RgbaImage::from_pixel(w, h, color);
        let delay = Delay::from_numer_denom_ms(*ms, 1);
        encoder.encode_frame(Frame::from_parts(image, 0, 0, delay)).unwrap();
    }
    drop(encoder);
    out
}

#[test]
fn plays_gif_frames() {
    let doc = open(".gif", &gif(8, 8, &[50, 0, 200]), 4096).unwrap();
    let delays: Vec<_> = doc.frames.iter().map(|f| f.delay_ms).collect();
    assert_eq!(delays, [50, 100, 200]);
    assert_eq!(doc.frames[0].bitmap.rgba[..4], RED);
    assert_eq!(doc.frames[1].bitmap.rgba[..4], BLUE);
}

#[test]
fn truncated_gif_keeps_complete_frames() {
    let mut bytes = gif(64, 64, &[50, 50, 50]);
    bytes.truncate(bytes.len() * 2 / 3);
    let doc = open(".gif", &bytes, 4096).unwrap();
    assert!((1..3).contains(&doc.frames.len()));
}

#[test]
fn animation_memory_is_capped() {
    // 18 frames of 16 MB would need 288 MB.
    let doc = open(".gif", &gif(2048, 2048, &[50; 18]), 4096).unwrap();
    let used: usize = doc.frames.iter().map(|f| f.bitmap.rgba.len()).sum();
    assert!(doc.frames.len() > 1 && used <= 256 << 20, "{used}");
}

#[test]
fn plays_webp_frames() {
    let chunk = |id: &[u8], data: &[u8]| {
        let mut out = [id, &(data.len() as u32).to_le_bytes(), data].concat();
        out.resize(out.len().next_multiple_of(2), 0);
        out
    };
    // VP8X flags: animation + alpha; then a 24-bit canvas size, minus one.
    let mut body = b"WEBP".to_vec();
    body.extend(chunk(b"VP8X", &[0x12, 0, 0, 0, 7, 0, 0, 7, 0, 0]));
    body.extend(chunk(b"ANIM", &[0; 6]));
    for color in [RED, BLUE] {
        let still = RgbaImage::from_pixel(8, 8, Rgba(color));
        let still = encode(&still.into(), ImageFormat::WebP);
        let mut frame = vec![0, 0, 0, 0, 0, 0, 7, 0, 0, 7, 0, 0, 70, 0, 0, 0];
        frame.extend(&still[12..]);
        body.extend(chunk(b"ANMF", &frame));
    }
    let doc = open(".webp", &chunk(b"RIFF", &body), 4096).unwrap();
    assert_eq!(doc.frames.len(), 2);
    assert_eq!(doc.frames[0].delay_ms, 70);
    assert_eq!(doc.frames[0].bitmap.rgba[..4], RED);
    assert_eq!(doc.frames[1].bitmap.rgba[..4], BLUE);
}

fn svg(width: u32, height: u32, body: &str) -> Vec<u8> {
    format!("<svg xmlns='http://www.w3.org/2000/svg' xmlns:xlink='http://www.w3.org/1999/xlink' width='{width}' height='{height}'>{body}</svg>").into_bytes()
}

#[test]
fn renders_svg_with_straight_alpha() {
    let half = "<rect width='999' height='999' fill='#ff0000' fill-opacity='0.5'/>";
    let doc = open(".svg", &svg(40, 20, half), 4096).unwrap();
    assert_eq!(size(&doc), [40, 20]);
    let [r, g, b, a] = pixel(&doc, 20, 10);
    assert!(r >= 254 && g == 0 && b == 0 && a.abs_diff(128) <= 1);

    let big = open(".svg", &svg(40_000, 20_000, half), 100).unwrap();
    assert_eq!((size(&big), big.original), ([100, 50], [40_000, 20_000]));
    assert!(big.downscaled);
}

#[test]
fn svg_text_uses_system_fonts() {
    let text = "<text x='5' y='40' font-size='40'>Hi</text>";
    let doc = open(".svg", &svg(100, 50, text), 4096).unwrap();
    assert!(doc.frames[0].bitmap.rgba.chunks(4).any(|p| p[3] > 200));
}

#[test]
fn svg_cannot_read_other_files() {
    let red = DynamicImage::from(RgbImage::from_pixel(8, 8, Rgb([255, 0, 0])));
    let other = TempFile::new(".png", &encode(&red, ImageFormat::Png));
    let body = format!("<image width='8' height='8' xlink:href='{}'/>", other.display());
    let doc = open(".svg", &svg(8, 8, &body), 64).unwrap();
    assert_eq!(pixel(&doc, 4, 4)[3], 0);
}

#[test]
fn hostile_files_fail_cleanly() {
    let nested = "<g opacity='0.5'>".repeat(100_000) + &"</g>".repeat(100_000);
    assert!(open(".svg", &svg(10, 10, &nested), 64).is_err());
    // Just inside the depth limit: must render without a stack overflow.
    let deep =
        "<g opacity='0.99'>".repeat(200) + "<rect width='9' height='9'/>" + &"</g>".repeat(200);
    open(".svg", &svg(10, 10, &deep), 64).unwrap();

    // A tiny BMP and GIF that claim enormous sizes.
    let mut bmp = b"BM\0\0\0\0\0\0\0\0\x36\0\0\0\x28\0\0\0".to_vec();
    bmp.extend(60_000u32.to_le_bytes());
    bmp.extend(60_000u32.to_le_bytes());
    bmp.extend([1, 0, 24, 0]);
    bmp.extend([0; 24]);
    assert!(open(".bmp", &bmp, 4096).is_err());
    let gif = b"GIF89a\xff\xff\xff\xff\0\0\0\x2c\0\0\0\0\x01\0\x01\0\0\x02\x02\x44\x01\0\x3b";
    assert!(open(".gif", gif, 4096).is_err());

    let png = encode(&DynamicImage::new_rgb8(64, 64), ImageFormat::Png);
    assert!(open(".png", &png[..40], 4096).is_err());
    assert!(open(".png", b"", 4096).is_err());
    assert!(open(".svg", b"<svg", 4096).is_err());
    assert!(load("no/such/file.png".as_ref(), 4096).is_err());
}
