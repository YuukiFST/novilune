//! Everything around and on the moon, painted into one opaque texture: stars,
//! the glow of the disc, the corona of a total eclipse and the dust that leaves
//! while cleaning.

use rayon::prelude::*;

use crate::moon::{Moon, Vec3, fbm, lattice, normalize, smoothstep};

const SUNLIGHT: Vec3 = [1.0, 0.965, 0.9];
/// Sunlight that crossed an atmosphere, as on the moon during an eclipse.
const ECLIPSE_LIGHT: Vec3 = [0.92, 0.36, 0.19];
/// Turns the light off the horizontal, the way the moon hangs in the sky.
const LIGHT_TILT: f32 = -0.42;
/// Where the last ray of sun slips past the limb.
const DIAMOND_ANGLE: f32 = -0.62;
const STARS: usize = 190;

/// Geometry in pixels of the texture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frame {
    pub width: usize,
    pub height: usize,
    pub center_x: usize,
    pub center_y: usize,
    pub radius: usize,
}

/// What the sky looks like in one instant. Shares and strengths run from 0 to 1.
#[derive(Clone, Copy, Debug, Default)]
pub struct Look {
    /// Turn of the sun around the moon: 0 is full, half a turn is new.
    pub phase: f32,
    /// Pushes the sun around by hand, in disc radii.
    pub lean: [f32; 2],
    pub eclipse_red: f32,
    pub corona: f32,
    pub diamond: f32,
    pub stars: f32,
    /// Seconds, moves the streamers of the corona.
    pub time: f32,
}

/// A grain of lit dust, in disc radii from the center.
#[derive(Clone, Copy, Debug)]
pub struct Mote {
    pub x: f32,
    pub y: f32,
    pub light: f32,
}

#[derive(Clone, Copy)]
struct Air {
    /// Two arrangements of the streamers; the shimmer blends between them.
    streamers: [f32; 2],
    halo: f32,
    /// Direction from the center of the disc.
    direction: [f32; 2],
    distance: f32,
    /// Fades the sky out before the edges of the texture.
    fade: f32,
}

struct Star {
    index: usize,
    light: f32,
    pace: f32,
}

pub struct Sky {
    frame: Frame,
    moon: Moon,
    air: Vec<Air>,
    stars: Vec<Star>,
}

impl Sky {
    pub fn new(frame: Frame) -> Self {
        let air: Vec<Air> =
            (0..frame.width * frame.height).into_par_iter().map(|i| air_at(frame, i)).collect();
        let stars = scatter_stars(&air);
        Self { frame, moon: Moon::new(frame.radius * 2), air, stars }
    }

    pub fn frame(&self) -> Frame {
        self.frame
    }

    /// Opaque BGRA8 rows over `background`.
    pub fn paint(&self, look: &Look, motes: &[Mote], background: Vec3, out: &mut Vec<u8>) {
        let light = sun_direction(look);
        let sunlight =
            [0, 1, 2].map(|c| SUNLIGHT[c] + (ECLIPSE_LIGHT[c] - SUNLIGHT[c]) * look.eclipse_red);
        let lit = (light[2] + 1.0) / 2.0;
        let width = self.frame.width;
        out.resize(width * self.frame.height * 4, 255);
        out.par_chunks_exact_mut(width * 4).enumerate().for_each(|(y, row)| {
            for (x, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let color = self.pixel(x, y, look, light, sunlight, lit, background);
                write_pixel(pixel, color, x, y);
            }
        });
        self.paint_stars(look, out);
        for mote in motes {
            self.paint_mote(mote, sunlight, out);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn pixel(
        &self,
        x: usize,
        y: usize,
        look: &Look,
        light: Vec3,
        sunlight: Vec3,
        lit: f32,
        background: Vec3,
    ) -> Vec3 {
        let air = &self.air[y * self.frame.width + x];
        let radius = self.frame.radius as f32;
        let coverage = ((1.0 - air.distance) * radius + 0.5).clamp(0.0, 1.0);
        let mut color = background;
        if coverage < 1.0 {
            let glow = air.fade * air_light(air, look, light, lit);
            for c in 0..3 {
                color[c] += glow * sunlight[c];
            }
        }
        if coverage > 0.0 {
            let column = x + self.frame.radius - self.frame.center_x;
            let line = y + self.frame.radius - self.frame.center_y;
            let last = self.moon.side() - 1;
            let surface = self.moon.color(column.min(last), line.min(last), light, sunlight);
            // The corona outshines earthshine, so the disc goes black against it.
            let shade = 1.0 - 0.85 * look.corona;
            for c in 0..3 {
                let surface =
                    (surface[c] * if lit < 0.02 { shade } else { 1.0 }).max(background[c] * shade);
                color[c] += (surface - color[c]) * coverage;
            }
        }
        color
    }

    fn paint_stars(&self, look: &Look, out: &mut [u8]) {
        if look.stars < 0.01 {
            return;
        }
        for star in &self.stars {
            let twinkle = 0.82 + 0.18 * (look.time * star.pace + star.light * 40.0).sin();
            let light = star.light * look.stars * twinkle * 255.0;
            add_light(out, star.index * 4, light, [0.95, 0.97, 1.0]);
            if star.light > 0.55 {
                let width = self.frame.width;
                for near in [star.index - 1, star.index + 1, star.index - width, star.index + width]
                {
                    add_light(out, near * 4, light * 0.28, [0.95, 0.97, 1.0]);
                }
            }
        }
    }

    fn paint_mote(&self, mote: &Mote, tint: Vec3, out: &mut [u8]) {
        let radius = self.frame.radius as f32;
        let x = self.frame.center_x as f32 + mote.x * radius;
        let y = self.frame.center_y as f32 + mote.y * radius;
        let reach = (radius / 110.0).max(1.0);
        let inside = |value: f32, limit: usize| value >= 4.0 && value < limit as f32 - 4.0;
        if !inside(x, self.frame.width) || !inside(y, self.frame.height) {
            return;
        }
        let span = reach.ceil() as i32;
        for dy in -span..=span {
            for dx in -span..=span {
                let (px, py) = (x.round() + dx as f32, y.round() + dy as f32);
                let away = ((px - x).powi(2) + (py - y).powi(2)).sqrt() / reach;
                let light = mote.light * (1.0 - away).max(0.0);
                let index = py as usize * self.frame.width + px as usize;
                add_light(out, index * 4, light * self.air[index].fade * 235.0, tint);
            }
        }
    }
}

/// Unit vector towards the sun: x right, y down, z to the viewer.
pub fn sun_direction(look: &Look) -> Vec3 {
    let (side, front) = (look.phase.sin(), look.phase.cos());
    normalize([
        side * LIGHT_TILT.cos() + look.lean[0],
        side * LIGHT_TILT.sin() + look.lean[1],
        front,
    ])
}

fn air_light(air: &Air, look: &Look, light: Vec3, lit: f32) -> f32 {
    let towards = air.direction[0] * light[0] + air.direction[1] * light[1];
    let facing = (towards * 0.5 + 0.5).powi(2);
    let side = facing + (1.0 - facing) * light[2].max(0.0);
    let moonglow = 0.115 * lit.sqrt() * side * air.halo;
    if look.corona < 0.004 && look.diamond < 0.004 {
        return moonglow;
    }
    let blend = 0.5 + 0.5 * (look.time * 0.55).sin();
    let streamers = air.streamers[0] + (air.streamers[1] - air.streamers[0]) * blend;
    let flare = diamond_light(air) * look.diamond;
    moonglow + look.corona * streamers + flare
}

/// The bead of sun on the limb, with a soft bloom and a thin cross of light.
fn diamond_light(air: &Air) -> f32 {
    let x = air.direction[0] * air.distance - DIAMOND_ANGLE.cos();
    let y = air.direction[1] * air.distance - DIAMOND_ANGLE.sin();
    let away = (x * x + y * y).sqrt();
    let bead = (-away * 17.0).exp() * 2.8;
    let bloom = (-away * 3.6).exp() * 0.42;
    let ray = (-x.abs() * 95.0).exp() * (-y.abs() * 5.0).exp()
        + (-y.abs() * 95.0).exp() * (-x.abs() * 5.0).exp();
    let ring = (-(air.distance - 1.0).abs() * 60.0).exp() * 0.5;
    bead + bloom + ray * 0.5 + ring
}

fn air_at(frame: Frame, index: usize) -> Air {
    let (px, py) = (index % frame.width, index / frame.width);
    let radius = frame.radius as f32;
    let x = (px as f32 - frame.center_x as f32 + 0.5) / radius;
    let y = (py as f32 - frame.center_y as f32 + 0.5) / radius;
    let distance = (x * x + y * y).sqrt();
    let direction = [x / distance.max(1e-3), y / distance.max(1e-3)];

    let edge = |near: f32, far: f32, reach: f32| {
        smoothstep(0.0, reach, near) * smoothstep(0.0, reach, far)
    };
    let across = edge(px as f32, (frame.width - px) as f32, frame.width as f32 * 0.24);
    let down = smoothstep(0.0, radius * 0.9, (frame.height - py) as f32);
    let fade = across * down;

    let away = (distance - 1.0).max(0.0);
    let halo = (-away * 5.5).exp() * 0.75 + (-away * 1.7).exp() * 0.25;
    let streamers = match distance < 0.97 || fade == 0.0 {
        true => [0.0; 2],
        false => [streamer(direction, distance, 0.0), streamer(direction, distance, 9.0)],
    };
    Air { streamers, halo, direction, distance, fade }
}

/// Plasma drawn out along the magnetic field: long at the equator, short and
/// brushed at the poles.
fn streamer(direction: [f32; 2], distance: f32, seed: f32) -> f32 {
    let away = (distance - 1.0).max(0.0);
    // The field lines lean as they leave, more with distance.
    let bend = 0.10 * away * fbm([direction[0] * 2.0, direction[1] * 2.0, seed + 40.0], 1.0, 2);
    let (sin, cos) = bend.sin_cos();
    let angle = [direction[0] * cos - direction[1] * sin, direction[0] * sin + direction[1] * cos];
    let broad = fbm([angle[0] * 1.7, angle[1] * 1.7, seed], 1.0, 3);
    let fine = fbm([angle[0] * 9.0, angle[1] * 9.0, seed + 17.0 + away * 0.5], 1.0, 3);
    let hair = fbm([angle[0] * 34.0, angle[1] * 34.0, seed + 31.0], 1.0, 2);
    let equator = (angle[0] * 0.92 + angle[1] * 0.39).abs().powi(3);
    let length = (0.16 + 0.34 * equator + 0.30 * broad.max(-0.3)).max(0.07);
    let inner = 0.95 * (-away * 13.0).exp();
    let plume = 0.62 * (-away / length).exp();
    inner + plume * (0.72 + 0.55 * fine + 0.30 * hair).max(0.0)
}

fn scatter_stars(air: &[Air]) -> Vec<Star> {
    let mut stars = Vec::with_capacity(STARS);
    let mut attempt = 0;
    while stars.len() < STARS && attempt < STARS as i32 * 30 {
        attempt += 1;
        let index = (lattice(attempt, 3, 11) * (air.len() - 1) as f32) as usize;
        let spot = &air[index];
        if spot.distance < 1.05 || spot.fade < 0.06 {
            continue;
        }
        let light = (0.10 + 0.9 * lattice(attempt, 5, 23).powi(6)) * spot.fade.sqrt();
        stars.push(Star { index, light, pace: 0.8 + 2.4 * lattice(attempt, 7, 31) });
    }
    stars
}

fn write_pixel(pixel: &mut [u8], color: Vec3, x: usize, y: usize) {
    // Half a level of noise hides the banding of the dark gradients.
    let dither = lattice(x as i32, y as i32, 7) - 0.5;
    let byte = |value: f32| (value * 255.0 + dither + 0.5).clamp(0.0, 255.0) as u8;
    pixel[0] = byte(color[2]);
    pixel[1] = byte(color[1]);
    pixel[2] = byte(color[0]);
}

fn add_light(out: &mut [u8], at: usize, light: f32, tint: Vec3) {
    let Some(pixel) = out.get_mut(at..at + 3) else { return };
    for (channel, share) in pixel.iter_mut().zip([tint[2], tint[1], tint[0]]) {
        *channel = channel.saturating_add((light * share).clamp(0.0, 255.0) as u8);
    }
}
