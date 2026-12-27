//! Still images, animations and SVG, decoded with hard memory limits.
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;
use std::sync::Arc;

use image::codecs::{gif::GifDecoder, webp::WebPDecoder};
use image::metadata::Orientation;
use image::{AnimationDecoder, DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};
use resvg::{tiny_skia, usvg};

use super::{Bitmap, GZIP_MAGIC, SNIFF_BYTES, image_format};

/// Most memory one decode may ask for.
const MAX_DECODE: u64 = 512 << 20;
/// Most memory the finished frames may use together.
const MAX_FRAMES: u64 = 256 << 20;
const MAX_SVG: u64 = 64 << 20;
/// gzip expands at most about 1000 times, so this bounds the unpacked size.
const MAX_SVGZ: u64 = 256 << 10;
const MAX_SVG_DEPTH: u32 = 256;
const STACK: usize = 32 << 20;

#[derive(Debug)]
pub struct Frame {
    pub bitmap: Bitmap,
    /// 0 for still images.
    pub delay_ms: u32,
}

#[derive(Debug)]
pub struct ImageDoc {
    /// Never empty.
    pub frames: Vec<Frame>,
    /// Displayed size before downscaling, with EXIF rotation applied.
    pub original: [u32; 2],
    pub downscaled: bool,
}

/// Decodes an image so that no side is longer than `max_side`.
pub fn load(path: &Path, max_side: u32) -> Result<ImageDoc, String> {
    let path = path.to_owned();
    // A thread of its own contains decoder panics and gives nested SVGs enough stack.
    std::thread::Builder::new()
        .name("image".into())
        .stack_size(STACK)
        .spawn(move || decode(&path, max_side.max(1)))
        .map_err(|e| e.to_string())?
        .join()
        .unwrap_or_else(|_| Err("This image is damaged".into()))
}

fn decode(path: &Path, max_side: u32) -> Result<ImageDoc, String> {
    let mut file = File::open(path).map_err(|e| e.to_string())?;
    let mut head = Vec::new();
    file.by_ref().take(SNIFF_BYTES).read_to_end(&mut head).map_err(|e| e.to_string())?;
    match image_format(&head) {
        Some(format) => raster(path, format, max_side),
        None => svg(path, max_side),
    }
    .map_err(|e| e.to_string())
}

type Error = Box<dyn std::error::Error>;

fn raster(path: &Path, format: ImageFormat, max_side: u32) -> Result<ImageDoc, Error> {
    let open = || File::open(path).map(BufReader::new);

    let mut reader = ImageReader::with_format(open()?, format);
    reader.limits(limits());
    let mut decoder = reader.into_decoder()?;
    let (w, h) = decoder.dimensions();
    // Animations are composed in RGBA whatever the file's own colour type.
    let rgba = u64::from(w) * u64::from(h) * 4;
    let animated = matches!(format, ImageFormat::Gif | ImageFormat::WebP);
    if decoder.total_bytes() > MAX_DECODE || (animated && rgba > MAX_DECODE) {
        return Err(format!("This image is too large to open ({w} × {h})").into());
    }
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);

    match format {
        ImageFormat::Gif => {
            let mut gif = GifDecoder::new(open()?)?;
            gif.set_limits(limits())?;
            animation(gif.into_frames(), orientation, max_side)
        }
        ImageFormat::WebP => {
            let webp = WebPDecoder::new(open()?)?;
            if webp.has_animation() {
                animation(webp.into_frames(), orientation, max_side)
            } else {
                still(decoder, orientation, max_side)
            }
        }
        _ => still(decoder, orientation, max_side),
    }
}

fn limits() -> Limits {
    let mut limits = Limits::default();
    limits.max_alloc = Some(MAX_DECODE);
    limits
}

fn still(
    decoder: impl ImageDecoder,
    orientation: Orientation,
    max_side: u32,
) -> Result<ImageDoc, Error> {
    let image = DynamicImage::from_decoder(decoder)?;
    let (bitmap, original) = finish(image, orientation, max_side);
    Ok(doc(vec![Frame { bitmap, delay_ms: 0 }], original))
}

fn animation(
    source: image::Frames<'_>,
    orientation: Orientation,
    max_side: u32,
) -> Result<ImageDoc, Error> {
    let mut frames = Vec::new();
    let mut original = [0; 2];
    let mut used = 0;
    for frame in source {
        let frame = match frame {
            Ok(frame) => frame,
            Err(e) if frames.is_empty() => return Err(e.into()),
            // Keep what played so far when the file is cut short.
            Err(_) => break,
        };
        let (num, den) = frame.delay().numer_denom_ms();
        let delay_ms = match num / den.max(1) {
            // Browsers treat such tiny delays as "unset" too.
            0..=10 => 100,
            ms => ms,
        };
        let bitmap;
        (bitmap, original) = finish(frame.into_buffer().into(), orientation, max_side);
        used += (bitmap.rgba.len() + size_of::<Frame>()) as u64;
        if used > MAX_FRAMES && !frames.is_empty() {
            break;
        }
        frames.push(Frame { bitmap, delay_ms });
    }
    match frames.as_mut_slice() {
        [] => return Err("This image has no frames".into()),
        [only] => only.delay_ms = 0,
        _ => {}
    }
    Ok(doc(frames, original))
}

/// Shrinks before converting to RGBA, so large photos never exist twice at full size.
fn finish(mut image: DynamicImage, orientation: Orientation, max_side: u32) -> (Bitmap, [u32; 2]) {
    let (w, h) = (image.width(), image.height());
    let (fit_w, fit_h) = fit(w, h, max_side);
    if (fit_w, fit_h) != (w, h) {
        image = image.thumbnail_exact(fit_w, fit_h);
    }
    image.apply_orientation(orientation);
    let rgba = image.into_rgba8();
    let bitmap = Bitmap { width: rgba.width(), height: rgba.height(), rgba: rgba.into_raw() };
    use Orientation::*;
    let original = match orientation {
        Rotate90 | Rotate270 | Rotate90FlipH | Rotate270FlipH => [h, w],
        _ => [w, h],
    };
    (bitmap, original)
}

fn doc(frames: Vec<Frame>, original: [u32; 2]) -> ImageDoc {
    let shown = &frames[0].bitmap;
    ImageDoc { downscaled: [shown.width, shown.height] != original, original, frames }
}

/// The largest size with the same shape within `max_side` and the frame budget.
fn fit(w: u32, h: u32, max_side: u32) -> (u32, u32) {
    let (fw, fh) = (f64::from(w), f64::from(h));
    let by_side = f64::from(max_side) / fw.max(fh);
    let by_area = ((MAX_FRAMES / 4) as f64 / (fw * fh)).sqrt();
    let scale = by_side.min(by_area);
    if scale >= 1.0 {
        return (w, h);
    }
    let side = |v: f64| ((v * scale) as u32).clamp(1, max_side);
    (side(fw), side(fh))
}

fn svg(path: &Path, max_side: u32) -> Result<ImageDoc, Error> {
    let mut data = Vec::new();
    File::open(path)?.take(MAX_SVG + 1).read_to_end(&mut data)?;
    let size = data.len() as u64;
    if size > MAX_SVG || (data.starts_with(&GZIP_MAGIC) && size > MAX_SVGZ) {
        return Err("This SVG is too large to open".into());
    }

    let options = usvg::Options { max_depth: MAX_SVG_DEPTH, ..Default::default() };
    let fonts = usvg::FontdbResolver::system();
    let embedded = usvg::ImageHrefResolver::default_data_resolver();
    let resolvers = usvg::Resolvers {
        image_href: usvg::ImageHrefResolver {
            resolve_data: Box::new(move |mime, data, options, resolvers| {
                embedded_is_safe(&data).then(|| embedded(mime, data, options, resolvers))?
            }),
            // Opening a picture must not read other files or network shares.
            resolve_string: Box::new(|_, _, _| None),
        },
        font: &fonts,
    };
    let tree = usvg::Tree::from_data(&data, &options, &resolvers)?;
    drop(data);

    let (tw, th) = (tree.size().width(), tree.size().height());
    let original = [tw.ceil().max(1.0) as u32, th.ceil().max(1.0) as u32];
    let (w, h) = fit(original[0], original[1], max_side);
    let mut pixmap = tiny_skia::Pixmap::new(w, h).ok_or("This SVG has no size")?;
    let scale = tiny_skia::Transform::from_scale(w as f32 / tw, h as f32 / th);
    resvg::render(&tree, scale, &mut pixmap.as_mut());

    let rgba = pixmap.take_demultiplied();
    let bitmap = Bitmap { width: w, height: h, rgba };
    Ok(doc(vec![Frame { bitmap, delay_ms: 0 }], original))
}

/// Rejects pictures inside an SVG that would unpack to an unreasonable size.
fn embedded_is_safe(data: &Arc<Vec<u8>>) -> bool {
    if data.starts_with(&GZIP_MAGIC) {
        return false;
    }
    let Some(format) = image_format(data) else {
        return true;
    };
    ImageReader::with_format(std::io::Cursor::new(data.as_slice()), format)
        .into_dimensions()
        .is_ok_and(|(w, h)| u64::from(w) * u64::from(h) * 4 <= MAX_FRAMES)
}
