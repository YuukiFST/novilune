//! A procedural moon that can be lit from any direction.
//!
//! The surface (relief and albedo) is computed once per size; a change of light
//! only re-lights it, which is cheap enough to do every frame.

use std::ops::Range;

use rayon::prelude::*;

const CRATERS: usize = 1500;
const EARTHSHINE: Vec3 = [0.030, 0.033, 0.040];

pub type Vec3 = [f32; 3];

struct Texel {
    /// Position on the unit sphere, which is also its smooth normal.
    sphere: Vec3,
    /// Normal with relief.
    normal: Vec3,
    albedo: f32,
}

/// One list per axis, so whole rows go through the vector unit.
struct Axes([Vec<f32>; 3]);

impl Axes {
    fn of(texels: &[Texel], vector: fn(&Texel) -> Vec3) -> Self {
        Self([0, 1, 2].map(|axis| texels.iter().map(|texel| vector(texel)[axis]).collect()))
    }

    fn span(&self, span: Range<usize>) -> [&[f32]; 3] {
        [0, 1, 2].map(|axis| &self.0[axis][span.clone()])
    }
}

pub struct Moon {
    side: usize,
    sphere: Axes,
    normal: Axes,
    albedo: Vec<f32>,
    /// Film response for 0..1 in 1024 steps; `powf` per pixel is too slow.
    response: Vec<f32>,
}

impl Moon {
    /// `side` is the diameter in pixels.
    pub fn new(side: usize) -> Self {
        let radius = side as f32 / 2.0;
        let center = radius - 0.5;
        let craters = craters();
        let height = relief(side, radius, center, &craters);
        let slope = |x: usize, y: usize, dx: usize, dy: usize| {
            let ahead = height[(y + dy).min(side - 1) * side + (x + dx).min(side - 1)];
            let behind = height[y.saturating_sub(dy) * side + x.saturating_sub(dx)];
            (ahead - behind) * radius / 2.0
        };
        let texel = |index: usize| {
            let (px, py) = (index % side, index / side);
            let x = (px as f32 - center) / radius;
            let y = (py as f32 - center) / radius;
            let distance = (x * x + y * y).sqrt();
            // Corners of the square sample the limb; the caller masks them out.
            let shrink = if distance > 0.999 { 0.999 / distance } else { 1.0 };
            let (x, y) = (x * shrink, y * shrink);
            let sphere = [x, y, (1.0 - x * x - y * y).max(0.0).sqrt()];
            // Relief seen edge-on would alias into bright scratches.
            let relief = smoothstep(0.10, 0.65, sphere[2]);
            let normal = normalize([
                sphere[0] - relief * slope(px, py, 1, 0),
                sphere[1] - relief * slope(px, py, 0, 1),
                sphere[2],
            ]);
            Texel { sphere, normal, albedo: albedo(sphere, &craters) }
        };
        let texels: Vec<Texel> = (0..side * side).into_par_iter().map(texel).collect();
        let response = (0..=1024).map(|step| (step as f32 / 1024.0).powf(0.8)).collect();
        Self {
            side,
            sphere: Axes::of(&texels, |texel| texel.sphere),
            normal: Axes::of(&texels, |texel| texel.normal),
            albedo: texels.iter().map(|texel| texel.albedo).collect(),
            response,
        }
    }

    pub fn side(&self) -> usize {
        self.side
    }

    /// Colors of the surface along a line of the disc's square, from `first`.
    pub fn colors(&self, first: usize, line: usize, light: Vec3, sunlight: Vec3, out: &mut [Vec3]) {
        const RUN: usize = 64;
        let mut start = line * self.side + first;
        for out in out.chunks_mut(RUN) {
            let span = start..start + out.len();
            start = span.end;
            let mut sun = [0.0; RUN];
            let sun = &mut sun[..out.len()];
            sunlight_on(self.sphere.span(span.clone()), self.normal.span(span.clone()), light, sun);
            for ((color, sun), albedo) in out.iter_mut().zip(sun).zip(&self.albedo[span]) {
                *color = [0, 1, 2].map(|c| {
                    let surface = albedo * (*sun * sunlight[c] + EARTHSHINE[c]);
                    self.response[(surface.min(1.0) * 1024.0) as usize]
                });
            }
        }
    }
}

/// Lommel-Seeliger with some Lambert: dust scatters light back, so a full moon
/// looks like a flat disc and not like a ball.
fn sunlight_on(sphere: [&[f32]; 3], normal: [&[f32]; 3], light: Vec3, out: &mut [f32]) {
    let count = out.len();
    let [sx, sy, sz] = sphere.map(|axis| &axis[..count]);
    let [nx, ny, nz] = normal.map(|axis| &axis[..count]);
    for i in 0..count {
        let day = smoothstep(-0.03, 0.10, dot([sx[i], sy[i], sz[i]], light));
        let incidence = dot([nx[i], ny[i], nz[i]], light).max(0.0);
        let emission = sz[i].max(0.05);
        let dusty = 1.5 * incidence / (incidence + emission);
        out[i] = day * (0.62 * dusty + 0.38 * incidence);
    }
}

struct Crater {
    center: Vec3,
    radius: f32,
    depth: f32,
    /// Young craters throw bright rays over the surface.
    rays: bool,
}

fn craters() -> Vec<Crater> {
    let mut seed = 0x9E37_79B9_u32;
    let mut random = move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed as f32 / u32::MAX as f32
    };
    let mut craters = vec![
        Crater { center: normalize([-0.10, 0.70, 0.70]), radius: 0.055, depth: 1.0, rays: true },
        Crater { center: normalize([-0.42, -0.14, 0.88]), radius: 0.045, depth: 0.9, rays: true },
        Crater { center: normalize([0.62, 0.28, 0.72]), radius: 0.03, depth: 0.9, rays: true },
    ];
    while craters.len() < CRATERS {
        let z = random();
        let turn = random() * std::f32::consts::TAU;
        let ring = (1.0 - z * z).sqrt();
        let center = [ring * turn.cos(), ring * turn.sin(), z];
        let radius = 0.0065 / (random() + 0.045).powf(0.86);
        let depth = 0.45 + 0.55 * random();
        // Lava flooded the seas after most large impacts.
        if radius > 0.016 && mare(center) > 0.35 && random() < 0.9 {
            continue;
        }
        craters.push(Crater { center, radius, depth, rays: false });
    }
    craters
}

fn relief(size: usize, radius: f32, center: f32, craters: &[Crater]) -> Vec<f32> {
    let mut height = vec![0.0; size * size];
    height.par_iter_mut().enumerate().for_each(|(index, value)| {
        let x = ((index % size) as f32 - center) / radius;
        let y = ((index / size) as f32 - center) / radius;
        let flat = x * x + y * y;
        if flat < 1.0 {
            let point = [x, y, (1.0 - flat).sqrt()];
            let rough = 1.0 - 0.75 * mare(point);
            *value = rough * (0.020 * fbm(point, 7.0, 4) + 0.006 * fbm(point, 34.0, 3));
        }
    });
    for crater in craters {
        let reach = crater.radius * 1.7 * radius;
        let column = crater.center[0] * radius + center;
        let row = crater.center[1] * radius + center;
        let span = |middle: f32| {
            let low = (middle - reach).floor().max(0.0) as usize;
            let high = ((middle + reach).ceil().max(0.0) as usize).min(size - 1);
            low..=high
        };
        for py in span(row) {
            for px in span(column) {
                let x = (px as f32 - center) / radius;
                let y = (py as f32 - center) / radius;
                let flat = x * x + y * y;
                if flat >= 1.0 {
                    continue;
                }
                let point = [x, y, (1.0 - flat).sqrt()];
                let offset = distance(point, crater.center) / crater.radius;
                height[py * size + px] += crater.radius * crater.depth * crater_profile(offset);
            }
        }
    }
    height
}

/// Bowl with a flat floor, a raised rim at 1 and a skirt that ends at 1.7.
fn crater_profile(offset: f32) -> f32 {
    if offset >= 1.7 {
        return 0.0;
    }
    let rim = 0.075;
    if offset > 1.0 {
        let skirt = (1.7 - offset) / 0.7;
        return rim * skirt * skirt;
    }
    let wall = smoothstep(0.35, 1.0, offset);
    -0.20 + (0.20 + rim) * wall
}

fn albedo(point: Vec3, craters: &[Crater]) -> f32 {
    let mut value = 0.86 + 0.16 * fbm(point, 9.0, 4) + 0.08 * fbm(point, 42.0, 2);
    value *= 1.0 - (0.52 + 0.14 * fbm(point, 5.0, 3)) * mare(point);
    for crater in craters.iter().filter(|crater| crater.rays) {
        let offset = distance(point, crater.center) / crater.radius;
        let reach = 13.0;
        if offset > reach {
            continue;
        }
        let away = [0, 1, 2].map(|axis| point[axis] - crater.center[axis]);
        let direction = normalize(away);
        let streak = smoothstep(0.05, 0.55, fbm(direction, 5.5, 2));
        let fade = (1.0 - offset / reach).powi(2);
        let halo = (-(offset - 1.0).max(0.0) * 1.1).exp();
        value += 0.34 * fade * streak + 0.20 * halo;
    }
    value.clamp(0.1, 1.15)
}

/// 0 on the highlands, 1 inside a lava sea.
fn mare(point: Vec3) -> f32 {
    const SEAS: [(Vec3, f32); 9] = [
        ([-0.32, -0.50, 0.78], 0.40),
        ([0.20, -0.46, 0.86], 0.27),
        ([0.42, -0.18, 0.87], 0.30),
        ([0.80, -0.30, 0.53], 0.15),
        ([0.68, 0.08, 0.71], 0.23),
        ([-0.68, -0.12, 0.70], 0.46),
        ([-0.58, 0.36, 0.75], 0.20),
        ([-0.20, 0.30, 0.92], 0.29),
        ([0.47, 0.24, 0.84], 0.15),
    ];
    let warp = 0.26 * fbm(point, 3.4, 5) + 0.07 * fbm(point, 13.0, 4);
    let depth = SEAS
        .iter()
        .map(|(center, radius)| 1.0 - (distance(point, normalize(*center)) + warp * 0.8) / radius)
        .fold(f32::MIN, f32::max);
    smoothstep(-0.18, 0.55, depth)
}

/// Fractal value noise, roughly -1 to 1.
pub fn fbm(point: Vec3, frequency: f32, octaves: u32) -> f32 {
    let (mut sum, mut weight, mut total, mut scale) = (0.0, 1.0, 0.0, frequency);
    for octave in 0..octaves {
        sum += weight * noise(point.map(|axis| axis * scale), octave);
        total += weight;
        weight *= 0.5;
        scale *= 2.03;
    }
    sum / total
}

fn noise(point: Vec3, seed: u32) -> f32 {
    let cell = point.map(f32::floor);
    let blend = [0, 1, 2].map(|axis| {
        let t = point[axis] - cell[axis];
        t * t * (3.0 - 2.0 * t)
    });
    let corner = |x: i32, y: i32, z: i32| {
        lattice(cell[0] as i32 + x, cell[1] as i32 + y, seed as i32 * 131 + cell[2] as i32 + z)
    };
    let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let plane = |z: i32| {
        let near = mix(corner(0, 0, z), corner(1, 0, z), blend[0]);
        let far = mix(corner(0, 1, z), corner(1, 1, z), blend[0]);
        mix(near, far, blend[1])
    };
    mix(plane(0), plane(1), blend[2]) * 2.0 - 1.0
}

pub fn lattice(x: i32, y: i32, z: i32) -> f32 {
    let mut hash = (x as u32).wrapping_mul(0x8DA6_B343)
        ^ (y as u32).wrapping_mul(0xD816_3841)
        ^ (z as u32).wrapping_mul(0xCB1A_B31F);
    hash = (hash ^ (hash >> 15)).wrapping_mul(0x2C1B_3C6D);
    hash = (hash ^ (hash >> 12)).wrapping_mul(0x297A_2D39);
    (hash ^ (hash >> 15)) as f32 / u32::MAX as f32
}

fn dot(a: Vec3, b: Vec3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn distance(a: Vec3, b: Vec3) -> f32 {
    let away = [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    dot(away, away).sqrt()
}

pub fn normalize(v: Vec3) -> Vec3 {
    let length = dot(v, v).sqrt().max(1e-6);
    v.map(|axis| axis / length)
}

pub fn smoothstep(from: f32, to: f32, value: f32) -> f32 {
    let t = ((value - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
