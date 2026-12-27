//! Draws the app icon with the same moon the app shows:
//! `cargo run -p novilune --example make_icon`

#[path = "../src/moon.rs"]
mod moon;

use image::codecs::ico::{IcoEncoder, IcoFrame};
use image::imageops::{FilterType, resize};
use image::{ExtendedColorType, Rgba, RgbaImage};

const MASTER: usize = 1024;
const LIT: f32 = 0.40;
const SIZES: [u32; 7] = [16, 24, 32, 48, 64, 128, 256];

fn main() -> anyhow::Result<()> {
    let assets = concat!(env!("CARGO_MANIFEST_DIR"), "/assets");
    let icon = master();
    resize(&icon, 512, 512, FilterType::Lanczos3).save(format!("{assets}/novilune.png"))?;
    let frames = SIZES
        .iter()
        .map(|&size| {
            let frame = resize(&icon, size, size, FilterType::Lanczos3);
            IcoFrame::as_png(&frame, size, size, ExtendedColorType::Rgba8)
        })
        .collect::<Result<Vec<_>, _>>()?;
    IcoEncoder::new(std::fs::File::create(format!("{assets}/novilune.ico"))?)
        .encode_images(&frames)?;
    Ok(())
}

/// The disc alone, filling the canvas.
fn master() -> RgbaImage {
    /// Earthshine is too dark for a taskbar; the night side stays visible at 16 px.
    const NIGHT: f32 = 0.075;
    let moon = moon::Moon::new(MASTER);
    let phase = (2.0 * LIT - 1.0).acos();
    let tilt = -0.42_f32;
    let light = [phase.sin() * tilt.cos(), phase.sin() * tilt.sin(), phase.cos()];
    let center = moon.side() as f32 / 2.0 - 0.5;
    let radius = center - 1.0;
    RgbaImage::from_fn(MASTER as u32, MASTER as u32, |x, y| {
        let mut color = [[0.0; 3]];
        moon.colors(x as usize, y as usize, light, [1.0, 0.98, 0.94], &mut color);
        let [red, green, blue] = color[0].map(|c| (c.max(NIGHT) * 255.0) as u8);
        let distance = ((x as f32 - center).powi(2) + (y as f32 - center).powi(2)).sqrt();
        let alpha = ((radius - distance + 0.5).clamp(0.0, 1.0) * 255.0) as u8;
        Rgba([red, green, blue, alpha])
    })
}
