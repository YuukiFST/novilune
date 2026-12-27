//! Everything around and on the moon, painted into one opaque texture: stars,
//! the glow of the disc, the corona of a total eclipse and the dust that leaves
//! while cleaning.

use std::ops::Range;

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
/// Smaller tasks cost more to hand out than to paint.
const PIXELS_PER_TASK: usize = 1 << 17;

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

/// What each pixel of sky answers to light with, already faded out towards the
/// edges of the texture. One list per property, so rows go through the vector
/// unit.
#[derive(Default)]
struct Air {
    /// Direction from the center of the disc.
    across: Vec<f32>,
    down: Vec<f32>,
    halo: Vec<f32>,
    /// Half a level of noise hides the banding of the dark gradients.
    dither: Vec<f32>,
}

/// What each pixel of sky adds during an eclipse. Takes longer to compute than
/// the rest of the sky and as much memory, so it only exists around one.
pub struct Corona {
    frame: Frame,
    /// One arrangement of the streamers and the way to the other; the shimmer
    /// blends between them.
    streamers: Vec<f32>,
    shimmer: Vec<f32>,
    flare: Vec<f32>,
}

/// `Air` at one pixel.
#[derive(Clone, Copy)]
struct Breath {
    across: f32,
    down: f32,
    halo: f32,
}

/// `Corona` at one pixel.
#[derive(Clone, Copy)]
struct Plasma {
    streamers: f32,
    shimmer: f32,
    flare: f32,
}

/// Strength of every light in the sky at one instant.
struct Glow {
    light: Vec3,
    moon: f32,
    corona: f32,
    shimmer: f32,
    diamond: f32,
}

/// All that the color of the surface depends on.
#[derive(Clone, Copy, PartialEq)]
struct Daylight {
    light: Vec3,
    sunlight: Vec3,
    /// Dims the night side in front of the corona.
    shade: f32,
    /// No darker than this much of the background.
    floor: f32,
}

/// Columns of one row that the disc touches, and those it fills.
#[derive(Clone)]
struct Chord {
    touched: Range<usize>,
    filled: Range<usize>,
}

struct Star {
    index: usize,
    light: f32,
    pace: f32,
}

pub struct Sky {
    frame: Frame,
    moon: Moon,
    air: Air,
    corona: Option<Corona>,
    chords: Vec<Chord>,
    stars: Vec<Star>,
    /// What the disc was last lit with, while nothing lies over it.
    shown: Option<Daylight>,
}

impl Sky {
    pub fn new(frame: Frame) -> Self {
        Self {
            frame,
            moon: Moon::new(frame.radius * 2),
            air: Air::new(frame),
            corona: None,
            chords: (0..frame.height).map(|y| chord(frame, y)).collect(),
            stars: scatter_stars(frame),
            shown: None,
        }
    }

    pub fn frame(&self) -> Frame {
        self.frame
    }

    /// `None` once the eclipse is over. One made for another frame is ignored.
    pub fn set_corona(&mut self, corona: Option<Corona>) {
        self.corona = corona.filter(|corona| corona.frame == self.frame);
    }

    pub fn has_corona(&self) -> bool {
        self.corona.is_some()
    }

    /// Opaque BGRA8 rows over `background`. `out` keeps the last ones: the disc
    /// is only painted again when its light changed.
    pub fn paint(&mut self, look: &Look, motes: &[Mote], background: Vec3, out: &mut Vec<u8>) {
        let light = sun_direction(look);
        let sunlight =
            [0, 1, 2].map(|c| SUNLIGHT[c] + (ECLIPSE_LIGHT[c] - SUNLIGHT[c]) * look.eclipse_red);
        let lit = (light[2] + 1.0) / 2.0;
        // The corona outshines earthshine, so the disc goes black against it. It
        // does so in steps too small to see, which spares lighting it every frame.
        let floor = 1.0 - 0.85 * (look.corona * 128.0).round() / 128.0;
        let day = Daylight { light, sunlight, shade: if lit < 0.02 { floor } else { 1.0 }, floor };
        let glow = Glow {
            light,
            moon: 0.115 * lit.sqrt(),
            corona: look.corona,
            shimmer: look.corona * (0.5 + 0.5 * (look.time * 0.55).sin()),
            diamond: look.diamond,
        };

        let width = self.frame.width;
        let size = width * self.frame.height * 4;
        let stale = self.shown != Some(day) || out.len() != size;
        out.resize(size, 255);
        let rows = out.par_chunks_exact_mut(width * 4).with_min_len(PIXELS_PER_TASK / width);
        rows.enumerate().for_each(|(y, row)| {
            let Chord { touched, filled } = self.chords[y].clone();
            let row = row.as_chunks_mut::<4>().0;
            self.paint_air(y, 0..filled.start, &glow, sunlight, background, row);
            self.paint_air(y, filled.end..width, &glow, sunlight, background, row);
            for x in (touched.start..filled.start).chain(filled.end..touched.end) {
                let index = y * width + x;
                let mut light = glow.through(self.air.at(index));
                if let Some(corona) = &self.corona {
                    light = glow.eclipsed(light, corona.at(index));
                }
                let sky = [0, 1, 2].map(|c| background[c] + light * sunlight[c]);
                self.paint_disc(x..x + 1, y, &day, background, Some(sky), row);
            }
            if stale {
                self.paint_disc(filled, y, &day, background, None, row);
            }
        });
        self.paint_stars(look, out);
        for mote in motes {
            self.paint_mote(mote, sunlight, out);
        }
        self.shown = motes.is_empty().then_some(day);
    }

    fn paint_air(
        &self,
        y: usize,
        columns: Range<usize>,
        glow: &Glow,
        sunlight: Vec3,
        background: Vec3,
        row: &mut [[u8; 4]],
    ) {
        let row = &mut row[columns.clone()];
        let span = y * self.frame.width + columns.start..y * self.frame.width + columns.end;
        let air = &self.air;
        let (across, down) = (&air.across[span.clone()], &air.down[span.clone()]);
        let (halo, dither) = (&air.halo[span.clone()], &air.dither[span.clone()]);
        let moonlight =
            |i: usize| glow.through(Breath { across: across[i], down: down[i], halo: halo[i] });
        let Some(corona) = &self.corona else {
            for (i, pixel) in row.iter_mut().enumerate() {
                let light = moonlight(i);
                let color = [0, 1, 2].map(|c| background[c] + light * sunlight[c]);
                *pixel = bgra(color, dither[i]);
            }
            return;
        };
        let (streamers, shimmer) = (&corona.streamers[span.clone()], &corona.shimmer[span.clone()]);
        let flare = &corona.flare[span];
        for (i, pixel) in row.iter_mut().enumerate() {
            let plasma = Plasma { streamers: streamers[i], shimmer: shimmer[i], flare: flare[i] };
            let light = glow.eclipsed(moonlight(i), plasma);
            let color = [0, 1, 2].map(|c| background[c] + light * sunlight[c]);
            *pixel = bgra(color, dither[i]);
        }
    }

    /// Pixels of the disc, over `sky` along the limb, which covers only
    /// part of each.
    fn paint_disc(
        &self,
        columns: Range<usize>,
        y: usize,
        day: &Daylight,
        background: Vec3,
        sky: Option<Vec3>,
        row: &mut [[u8; 4]],
    ) {
        let frame = self.frame;
        let last = self.moon.side() - 1;
        let line = (y + frame.radius).saturating_sub(frame.center_y).min(last);
        let dither = &self.air.dither[y * frame.width..][..frame.width];
        let mut surface = [[0.0; 3]; 128];
        let mut start = columns.start;
        while start < columns.end {
            let end = columns.end.min(start + surface.len());
            let first = (start + frame.radius).saturating_sub(frame.center_x).min(last);
            let surface = &mut surface[..end - start];
            self.moon.colors(first, line, day.light, day.sunlight, surface);
            for (x, surface) in (start..end).zip(surface) {
                let cover = sky.map_or(1.0, |_| coverage(frame, x, y));
                let color = [0, 1, 2].map(|c| {
                    let surface = (surface[c] * day.shade).max(background[c] * day.floor);
                    let behind = sky.map_or(0.0, |sky| sky[c]);
                    behind + (surface - behind) * cover
                });
                row[x] = bgra(color, dither[x]);
            }
            start = end;
        }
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
                let fade = fade_at(self.frame, px as usize, py as usize);
                add_light(out, index * 4, light * fade * 235.0, tint);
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

impl Glow {
    /// Light that reaches the viewer through a pixel of sky.
    #[inline(always)]
    fn through(&self, air: Breath) -> f32 {
        let towards = air.across * self.light[0] + air.down * self.light[1];
        let facing = (towards * 0.5 + 0.5).powi(2);
        let side = facing + (1.0 - facing) * self.light[2].max(0.0);
        self.moon * side * air.halo
    }

    /// `light` with what an eclipse adds to it.
    #[inline(always)]
    fn eclipsed(&self, light: f32, plasma: Plasma) -> f32 {
        light
            + self.corona * plasma.streamers
            + self.shimmer * plasma.shimmer
            + self.diamond * plasma.flare
    }
}

impl Air {
    fn new(frame: Frame) -> Self {
        let size = frame.width * frame.height;
        let breaths: Vec<Breath> =
            (0..size).into_par_iter().map(|index| breath_at(frame, index)).collect();
        let list = |of: fn(&Breath) -> f32| breaths.iter().map(of).collect();
        let noise = |i: usize| lattice((i % frame.width) as i32, (i / frame.width) as i32, 7);
        Self {
            across: list(|air| air.across),
            down: list(|air| air.down),
            halo: list(|air| air.halo),
            dither: (0..size).map(|i| noise(i) - 0.5).collect(),
        }
    }

    fn at(&self, index: usize) -> Breath {
        Breath { across: self.across[index], down: self.down[index], halo: self.halo[index] }
    }
}

impl Corona {
    pub fn new(frame: Frame) -> Self {
        let size = frame.width * frame.height;
        let plasma: Vec<Plasma> =
            (0..size).into_par_iter().map(|index| plasma_at(frame, index)).collect();
        let list = |of: fn(&Plasma) -> f32| plasma.iter().map(of).collect();
        Self {
            frame,
            streamers: list(|plasma| plasma.streamers),
            shimmer: list(|plasma| plasma.shimmer),
            flare: list(|plasma| plasma.flare),
        }
    }

    fn at(&self, index: usize) -> Plasma {
        Plasma {
            streamers: self.streamers[index],
            shimmer: self.shimmer[index],
            flare: self.flare[index],
        }
    }
}

/// The bead of sun on the limb, with a soft bloom and a thin cross of light.
fn diamond_light(direction: [f32; 2], distance: f32) -> f32 {
    let x = direction[0] * distance - DIAMOND_ANGLE.cos();
    let y = direction[1] * distance - DIAMOND_ANGLE.sin();
    let away = (x * x + y * y).sqrt();
    let bead = (-away * 17.0).exp() * 2.8;
    let bloom = (-away * 3.6).exp() * 0.42;
    let ray = (-x.abs() * 95.0).exp() * (-y.abs() * 5.0).exp()
        + (-y.abs() * 95.0).exp() * (-x.abs() * 5.0).exp();
    let ring = (-(distance - 1.0).abs() * 60.0).exp() * 0.5;
    bead + bloom + ray * 0.5 + ring
}

/// Where a pixel stands, in disc radii from the center.
fn position(frame: Frame, x: usize, y: usize) -> [f32; 2] {
    let radius = frame.radius as f32;
    [
        (x as f32 - frame.center_x as f32 + 0.5) / radius,
        (y as f32 - frame.center_y as f32 + 0.5) / radius,
    ]
}

/// Part of a pixel that the disc covers.
fn coverage(frame: Frame, x: usize, y: usize) -> f32 {
    let [across, down] = position(frame, x, y);
    let distance = (across * across + down * down).sqrt();
    ((1.0 - distance) * frame.radius as f32 + 0.5).clamp(0.0, 1.0)
}

fn chord(frame: Frame, y: usize) -> Chord {
    let columns = |least: f32| {
        let covers = |x: &usize| coverage(frame, *x, y) >= least;
        let start = (0..frame.width).find(covers).unwrap_or(frame.center_x);
        start..(start..frame.width).rfind(covers).map_or(start, |last| last + 1)
    };
    let filled = columns(1.0);
    Chord { touched: columns(f32::MIN_POSITIVE), filled }
}

/// Fades the sky out before the edges of the texture.
fn fade_at(frame: Frame, x: usize, y: usize) -> f32 {
    let reach = frame.width as f32 * 0.24;
    let across =
        smoothstep(0.0, reach, x as f32) * smoothstep(0.0, reach, (frame.width - x) as f32);
    across * smoothstep(0.0, frame.radius as f32 * 0.9, (frame.height - y) as f32)
}

/// Direction and distance of a pixel from the center, and how much the edges
/// of the texture leave of its light.
fn place_of(frame: Frame, index: usize) -> ([f32; 2], f32, f32) {
    let (px, py) = (index % frame.width, index / frame.width);
    let [x, y] = position(frame, px, py);
    let distance = (x * x + y * y).sqrt();
    let direction = [x / distance.max(1e-3), y / distance.max(1e-3)];
    (direction, distance, fade_at(frame, px, py))
}

fn breath_at(frame: Frame, index: usize) -> Breath {
    let (direction, distance, fade) = place_of(frame, index);
    let away = (distance - 1.0).max(0.0);
    let halo = (-away * 5.5).exp() * 0.75 + (-away * 1.7).exp() * 0.25;
    Breath { across: direction[0], down: direction[1], halo: fade * halo }
}

fn plasma_at(frame: Frame, index: usize) -> Plasma {
    let (direction, distance, fade) = place_of(frame, index);
    let streamers = match distance < 0.97 || fade == 0.0 {
        true => [0.0; 2],
        false => [streamer(direction, distance, 0.0), streamer(direction, distance, 9.0)],
    };
    Plasma {
        streamers: fade * streamers[0],
        shimmer: fade * (streamers[1] - streamers[0]),
        flare: fade * diamond_light(direction, distance),
    }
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

fn scatter_stars(frame: Frame) -> Vec<Star> {
    let mut stars = Vec::with_capacity(STARS);
    let mut attempt = 0;
    while stars.len() < STARS && attempt < STARS as i32 * 30 {
        attempt += 1;
        let index = (lattice(attempt, 3, 11) * (frame.width * frame.height - 1) as f32) as usize;
        let (px, py) = (index % frame.width, index / frame.width);
        let [x, y] = position(frame, px, py);
        let fade = fade_at(frame, px, py);
        if (x * x + y * y).sqrt() < 1.05 || fade < 0.06 {
            continue;
        }
        let light = (0.10 + 0.9 * lattice(attempt, 5, 23).powi(6)) * fade.sqrt();
        stars.push(Star { index, light, pace: 0.8 + 2.4 * lattice(attempt, 7, 31) });
    }
    stars
}

fn bgra(color: Vec3, dither: f32) -> [u8; 4] {
    // Adding this leaves the rounded level in the low bits of the float, which
    // the vector unit does for whole rows.
    const LEVELS: f32 = 12_582_912.0;
    let level = |value: f32| ((value * 255.0 + dither).clamp(0.0, 255.0) + LEVELS).to_bits() & 0xff;
    (0xff00_0000 | level(color[0]) << 16 | level(color[1]) << 8 | level(color[2])).to_le_bytes()
}

fn add_light(out: &mut [u8], at: usize, light: f32, tint: Vec3) {
    let Some(pixel) = out.get_mut(at..at + 3) else { return };
    for (channel, share) in pixel.iter_mut().zip([tint[2], tint[1], tint[0]]) {
        *channel = channel.saturating_add((light * share).clamp(0.0, 255.0) as u8);
    }
}
