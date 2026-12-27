//! Renders assets/icon.svg to assets/icon.ico and assets/icon.png.
//! Run with: cargo run --locked --example make_icon

use std::{error::Error, fs, path::Path};

use image::{
    ExtendedColorType, ImageEncoder,
    codecs::{
        ico::{IcoEncoder, IcoFrame},
        png::PngEncoder,
    },
};
use resvg::{tiny_skia, usvg};

fn render(tree: &usvg::Tree, side: u32) -> Result<Vec<u8>, Box<dyn Error>> {
    let mut pixmap = tiny_skia::Pixmap::new(side, side).ok_or("invalid icon size")?;
    let scale = side as f32 / tree.size().width();
    resvg::render(tree, tiny_skia::Transform::from_scale(scale, scale), &mut pixmap.as_mut());
    // tiny-skia stores premultiplied alpha; icons use straight alpha.
    Ok(pixmap
        .pixels()
        .iter()
        .flat_map(|p| {
            let c = p.demultiply();
            [c.red(), c.green(), c.blue(), c.alpha()]
        })
        .collect())
}

fn main() -> Result<(), Box<dyn Error>> {
    let assets = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets");
    let svg = fs::read(assets.join("icon.svg"))?;
    let tree = usvg::Tree::from_data(&svg, &usvg::Options::default(), &usvg::Resolvers::default())?;

    let mut frames = Vec::new();
    for side in [16, 32, 48, 256] {
        let rgba = render(&tree, side)?;
        frames.push(IcoFrame::as_png(&rgba, side, side, ExtendedColorType::Rgba8)?);
        if side == 256 {
            let png = fs::File::create(assets.join("icon.png"))?;
            PngEncoder::new(png).write_image(&rgba, side, side, ExtendedColorType::Rgba8)?;
        }
    }
    IcoEncoder::new(fs::File::create(assets.join("icon.ico"))?).encode_images(&frames)?;
    Ok(())
}
