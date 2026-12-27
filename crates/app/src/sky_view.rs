//! Stages the sky behind the clean page: the sun circles while looking, the
//! moon wanes and sheds dust while cleaning, and a clean disk ends in a total
//! eclipse.

use std::f32::consts::{PI, TAU};
use std::time::{Duration, Instant};

use gpui::{
    Bounds, Context, DevicePixels, DynamicTexture, MouseMoveEvent, Pixels, Point, Render,
    SpringConfig, SpringState, Window, canvas, div, point, prelude::*, px, size,
};

use crate::sky::{Corona, Frame, Look, Mote, Sky, sun_direction};
use crate::theme;

/// Height the clean page needs besides the moon, title bar included.
const AROUND_MOON: f32 = 366.0;
const LARGEST_RADIUS: f32 = 218.0;
const SMALLEST_RADIUS: f32 = 100.0;
/// Resizing the window redraws the surface once per step, not once per pixel.
const RADIUS_STEP: f32 = 12.0;
const TOP: f32 = 68.0;
/// Sky beyond the disc, in radii. The corona needs the room.
const REACH: f32 = 1.95;

const ORBIT_SPEED: f32 = 2.6;
const PHASE_SPRING: SpringConfig = SpringConfig::new(14.0, 7.5, 1.0);
const TOUCH_SPRING: SpringConfig = SpringConfig::new(70.0, 13.0, 1.0);
const SLOW_SPRING: SpringConfig = SpringConfig::new(9.0, 6.0, 1.0);
const SETTLED: f32 = 0.0006;

const MOST_MOTES: usize = 420;
const MOTE_LIFE: f32 = 2.1;
/// How long the corona keeps moving before it holds still.
const SHIMMER: f32 = 14.0;
const CORONA_AT_REST: f32 = 0.52;
/// Seconds after which the flash is gone and only the slow shimmer is left.
const FLASH: f32 = 4.0;
/// Between two pictures of the shimmer, whose steps are then still about one
/// level of a channel. Just under a frame at 60 Hz.
const SHIMMER_STEP: Duration = Duration::from_millis(15);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Scene {
    /// Looking for files: the sun goes around the moon.
    Orbit,
    /// `lit` is the share of what was found that is selected.
    Phase { lit: f32 },
    /// `lit` is what is left of the selection.
    Shedding { lit: f32 },
    /// Nothing left: a new moon in front of the sun.
    Eclipse,
}

struct Grain {
    mote: Mote,
    velocity: [f32; 2],
    age: f32,
    life: f32,
    strength: f32,
}

#[derive(Clone, Copy, Default)]
struct Spring(SpringState);

impl Spring {
    fn step(&mut self, config: SpringConfig, target: f32, elapsed: f32) -> bool {
        self.0 = config.step(self.0, target, elapsed);
        let settled = config.is_settled(self.0, target, SETTLED);
        if settled {
            self.0 = SpringState { position: target, velocity: 0.0 };
        }
        !settled
    }

    fn value(self) -> f32 {
        self.0.position
    }
}

pub struct SkyView {
    scene: Scene,
    sky: Option<Sky>,
    wanted: Option<Frame>,
    /// One sky or corona at a time: resizing the window asks for many.
    is_building: bool,
    texture: Option<(DynamicTexture, Frame)>,
    pixels: Vec<u8>,
    /// Frame of `pixels`, once painted.
    painted: Option<Frame>,
    /// `pixels` changed since the texture took them.
    fresh: bool,
    phase: Spring,
    lean: [Spring; 2],
    lean_target: [f32; 2],
    red: Spring,
    blood_moon: bool,
    stars: Spring,
    eclipse_age: Option<f32>,
    /// Continues across eclipses, so the streamers never jump.
    time: f32,
    grains: Vec<Grain>,
    /// Dust still to be released, in grains.
    owed: f32,
    seed: u32,
    last_frame: Option<Instant>,
    scheduled: bool,
    moving: bool,
}

impl SkyView {
    pub fn new() -> Self {
        Self {
            scene: Scene::Orbit,
            sky: None,
            wanted: None,
            is_building: false,
            texture: None,
            pixels: Vec::new(),
            painted: None,
            fresh: false,
            phase: Spring(SpringState { position: PI, velocity: 0.0 }),
            lean: [Spring::default(); 2],
            lean_target: [0.0; 2],
            red: Spring::default(),
            blood_moon: false,
            stars: Spring::default(),
            eclipse_age: None,
            time: 0.0,
            grains: Vec::new(),
            owed: 0.0,
            seed: 0x1234_5678,
            last_frame: None,
            scheduled: false,
            moving: false,
        }
    }

    pub fn play(&mut self, scene: Scene, cx: &mut Context<Self>) {
        if self.scene == scene {
            return;
        }
        if let (Scene::Shedding { lit: before }, Scene::Shedding { lit }) = (self.scene, scene) {
            self.owed += (before - lit).max(0.0) * 900.0;
        }
        self.eclipse_age = match scene {
            Scene::Eclipse => Some(self.eclipse_age.unwrap_or(-0.9)),
            _ => None,
        };
        self.scene = scene;
        cx.notify();
    }

    /// Turns the moon copper while something permanent waits for an answer.
    pub fn set_blood_moon(&mut self, blood_moon: bool, cx: &mut Context<Self>) {
        self.blood_moon = blood_moon;
        cx.notify();
    }

    fn frame(window: &Window) -> Frame {
        let room = (f32::from(window.viewport_size().height) - AROUND_MOON) / 2.0;
        let beside = f32::from(theme::hero_width(window)) / 2.0 - f32::from(theme::GUTTER);
        let steps = ((LARGEST_RADIUS - room.min(beside)) / RADIUS_STEP).ceil().max(0.0);
        let radius = (LARGEST_RADIUS - steps * RADIUS_STEP).max(SMALLEST_RADIUS);
        // In a tall window the moon moves down, towards the middle of its column.
        let spare = (room - radius).max(0.0) * 2.0;
        let top = TOP + (spare * 0.46 / RADIUS_STEP).floor() * RADIUS_STEP;
        let pixels = |value: f32| (value * window.scale_factor()).round() as usize;
        Frame {
            width: pixels(radius * REACH) * 2,
            height: pixels(top + radius * (1.0 + REACH)),
            center_x: pixels(radius * REACH),
            center_y: pixels(top + radius),
            radius: pixels(radius),
        }
    }

    /// Room the page leaves for the moon above its number.
    pub fn clearance(window: &Window) -> Pixels {
        let frame = Self::frame(window);
        px((frame.center_y + frame.radius) as f32 / window.scale_factor()) - theme::TITLEBAR_HEIGHT
    }

    /// Starts what `wanted` and the scene still lack, off the main thread.
    fn prepare(&mut self, cx: &mut Context<Self>) {
        let Some(frame) = self.wanted.filter(|_| !self.is_building) else { return };
        let sky = self.sky.as_ref().filter(|sky| sky.frame() == frame);
        let needs_sky = sky.is_none();
        let needs_corona = self.eclipse_age.is_some() && !sky.is_some_and(|sky| sky.has_corona());
        if !needs_sky && !needs_corona {
            return;
        }
        self.is_building = true;
        let built = cx.background_executor().spawn(async move {
            let sky = needs_sky.then(|| Sky::new(frame));
            (sky, needs_corona.then(|| Corona::new(frame)))
        });
        cx.spawn(async move |this, cx| {
            let (sky, corona) = built.await;
            this.update(cx, |this, cx| {
                this.is_building = false;
                if this.wanted == Some(frame) {
                    this.sky = sky.or(this.sky.take());
                    if let Some(sky) = this.sky.as_mut().filter(|_| this.eclipse_age.is_some()) {
                        sky.set_corona(corona);
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn has_corona(&self) -> bool {
        self.sky.as_ref().is_some_and(Sky::has_corona)
    }

    fn touch(&mut self, position: Point<Pixels>, window: &Window, cx: &mut Context<Self>) {
        let Some(frame) = self.wanted else { return };
        let scale = window.scale_factor();
        let radius = frame.radius as f32 / scale;
        let center = point(theme::hero_center(window), px(frame.center_y as f32 / scale));
        let x = f32::from(position.x - center.x) / radius;
        let y = f32::from(position.y - center.y) / radius;
        let over = x * x + y * y < 1.0;
        let target = if over { [x * 0.75, y * 0.75] } else { [0.0; 2] };
        if target != self.lean_target {
            self.lean_target = target;
            cx.notify();
        }
    }

    /// Moves everything by one frame; true while something still moves.
    fn advance(&mut self, elapsed: f32, still: bool) -> bool {
        let elapsed = if still { 60.0 } else { elapsed };
        let mut moving = false;
        match self.scene {
            Scene::Orbit if still => self.phase.0.position = PI * 0.5,
            Scene::Orbit => {
                // Speeds up from rest instead of starting at full pace.
                let velocity = &mut self.phase.0.velocity;
                *velocity += (ORBIT_SPEED - *velocity) * (1.0 - (-2.5 * elapsed).exp());
                self.phase.0.position += self.phase.0.velocity * elapsed;
                moving = true;
            }
            Scene::Phase { lit } | Scene::Shedding { lit } => {
                moving |= self.settle_phase(lit, elapsed);
            }
            Scene::Eclipse => moving |= self.settle_phase(0.0, elapsed),
        }
        for axis in 0..2 {
            moving |= self.lean[axis].step(TOUCH_SPRING, self.lean_target[axis], elapsed);
        }
        moving |= self.red.step(SLOW_SPRING, self.blood_moon as u8 as f32, elapsed);
        let stars = match self.scene {
            Scene::Orbit => 0.25,
            Scene::Phase { lit } | Scene::Shedding { lit } => 0.45 * (1.0 - lit),
            Scene::Eclipse => 1.0,
        };
        moving |= self.stars.step(SLOW_SPRING, stars, elapsed);
        let has_corona = self.has_corona();
        if let Some(age) = &mut self.eclipse_age {
            *age += elapsed;
            // Nothing of it shows before zero, so there it waits.
            if !has_corona {
                *age = age.min(0.0);
            }
            moving |= *age < SHIMMER;
        }
        if moving && !still {
            // The shimmer slows to a stop instead of freezing.
            let calm = self.eclipse_age.map_or(1.0, |age| (1.0 - age / SHIMMER).clamp(0.0, 1.0));
            self.time += elapsed * calm;
        }
        moving |= !still && self.shed(elapsed);
        moving
    }

    /// Heads for the next time the sun stands where `lit` asks, without ever
    /// unwinding the turns made while looking.
    fn settle_phase(&mut self, lit: f32, elapsed: f32) -> bool {
        let turn = (2.0 * lit.clamp(0.0, 1.0) - 1.0).acos();
        let now = self.phase.value();
        let mut target = turn + TAU * ((now - turn) / TAU).round();
        if self.phase.0.velocity > 1.0 && target < now {
            target += TAU;
        }
        self.phase.step(PHASE_SPRING, target, elapsed)
    }

    fn shed(&mut self, elapsed: f32) -> bool {
        let light = sun_direction(&self.look());
        while self.owed >= 1.0 && self.grains.len() < MOST_MOTES {
            self.owed -= 1.0;
            let turn = self.random() * TAU;
            let reach = self.random().sqrt() * 0.98;
            let (x, y) = (turn.cos() * reach, turn.sin() * reach);
            let depth = (1.0 - x * x - y * y).max(0.0).sqrt();
            let day = x * light[0] + y * light[1] + depth * light[2];
            if day < 0.06 {
                continue;
            }
            let pace = 0.10 + 0.34 * self.random();
            let velocity = [x * pace + 0.10 + 0.16 * self.random(), y * pace - 0.14];
            let life = MOTE_LIFE * (0.55 + 0.45 * self.random());
            let strength = 0.35 + 0.65 * self.random();
            self.grains.push(Grain {
                mote: Mote { x, y, light: 0.0 },
                velocity,
                age: 0.0,
                life,
                strength,
            });
        }
        self.owed = self.owed.min(MOST_MOTES as f32);
        for (index, grain) in self.grains.iter_mut().enumerate() {
            grain.age += elapsed;
            let sway = (grain.age * 2.4 + index as f32).sin() * 0.05;
            grain.velocity[1] -= 0.10 * elapsed;
            grain.mote.x += (grain.velocity[0] + sway) * elapsed;
            grain.mote.y += grain.velocity[1] * elapsed;
            let share = grain.age / grain.life;
            grain.mote.light = grain.strength * (share * 8.0).min(1.0) * (1.0 - share).max(0.0);
        }
        self.grains.retain(|grain| grain.age < grain.life);
        !self.grains.is_empty() || self.owed >= 1.0
    }

    fn random(&mut self) -> f32 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 17;
        self.seed ^= self.seed << 5;
        self.seed as f32 / u32::MAX as f32
    }

    fn look(&self) -> Look {
        let (corona, diamond) = match self.eclipse_age {
            Some(age) if age > 0.0 => {
                let rise = 1.0 - (-age * 2.2).exp();
                let calm = CORONA_AT_REST + (1.0 - CORONA_AT_REST) * (-age * 0.35).exp();
                let flash = (age * 7.0).min(1.0) * (-(age - 0.15).max(0.0) * 1.7).exp();
                (rise * calm, flash)
            }
            _ => (0.0, 0.0),
        };
        Look {
            phase: self.phase.value(),
            lean: self.lean.map(Spring::value),
            eclipse_red: self.red.value(),
            corona,
            diamond,
            stars: self.stars.value(),
            time: self.time,
        }
    }

    fn draw_frame(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.scheduled = false;
        if self.sky.is_none() {
            return;
        }
        let now = Instant::now();
        if self.only_shimmers() && self.last_frame.is_some_and(|last| now - last < SHIMMER_STEP) {
            self.schedule(window, cx);
            return;
        }
        let elapsed = self.last_frame.map_or(0.0, |last| (now - last).as_secs_f32().min(0.05));
        let moving = self.advance(elapsed, cx.reduce_motion());
        self.last_frame = moving.then_some(now);

        let look = self.look();
        let motes: Vec<Mote> = self.grains.iter().map(|grain| grain.mote).collect();
        let is_eclipse = self.eclipse_age.is_some();
        let Some(sky) = &mut self.sky else { return };
        if !is_eclipse {
            sky.set_corona(None);
        }
        let night = [theme::BACKGROUND.r, theme::BACKGROUND.g, theme::BACKGROUND.b];
        sky.paint(&look, &motes, night, &mut self.pixels);
        self.painted = Some(sky.frame());
        self.fresh = true;
        // Drawing the page asks for the next frame, so the sky rests while
        // another page is open.
        self.moving = moving;
        cx.notify();
    }

    /// The texture with the latest pixels. Called while the window paints: at any
    /// other time an upload makes the window build every view again.
    fn texture(&mut self, window: &mut Window) -> Option<DynamicTexture> {
        let frame = self.painted?;
        if std::mem::take(&mut self.fresh) {
            self.upload(frame, window);
            // At rest the texture is enough, and the next move paints it whole.
            if !self.moving {
                self.pixels = Vec::new();
            }
        }
        self.texture.map(|(texture, _)| texture)
    }

    fn upload(&mut self, frame: Frame, window: &mut Window) {
        let extent = size(DevicePixels(frame.width as i32), DevicePixels(frame.height as i32));
        let stride = frame.width as u32 * 4;
        if let Some((texture, shown)) = self.texture {
            let whole = Bounds::new(point(DevicePixels(0), DevicePixels(0)), extent);
            let same = shown == frame;
            if same && window.update_dynamic_texture(texture, whole, &self.pixels, stride).is_ok() {
                return;
            }
            window.remove_dynamic_texture(texture);
        }
        self.texture = window
            .create_dynamic_texture(extent, &self.pixels, stride)
            .ok()
            .map(|texture| (texture, frame));
    }

    fn schedule(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.scheduled {
            self.scheduled = true;
            cx.on_next_frame(window, Self::draw_frame);
        }
    }

    fn only_shimmers(&self) -> bool {
        self.eclipse_age.is_some_and(|age| age > FLASH)
            && self.lean.map(Spring::value) == self.lean_target
            && self.red.value() == self.blood_moon as u8 as f32
            && self.grains.is_empty()
    }

    fn at_rest(&self, still: bool) -> bool {
        let phase = match self.scene {
            // Without motion the sun stays where `advance` puts it.
            Scene::Orbit if still => 0.5,
            Scene::Orbit => return false,
            Scene::Phase { lit } | Scene::Shedding { lit } => lit,
            Scene::Eclipse => 0.0,
        };
        self.painted == self.sky.as_ref().map(Sky::frame)
            && ((self.phase.value().cos() + 1.0) / 2.0 - phase).abs() < 0.001
            && self.lean.map(Spring::value) == self.lean_target
            && self.red.value() == self.blood_moon as u8 as f32
            && self.eclipse_age.is_none_or(|age| age >= SHIMMER)
            && self.owed < 1.0
            && self.grains.is_empty()
    }
}

impl Render for SkyView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let frame = Self::frame(window);
        self.wanted = Some(frame);
        self.prepare(cx);
        if self.sky.is_some() && (self.moving || !self.at_rest(cx.reduce_motion())) {
            self.schedule(window, cx);
        }
        let scale = window.scale_factor();
        let shown = self.painted.unwrap_or(frame);
        let this = cx.entity();
        let logical = |pixels: usize| px(pixels as f32 / scale);
        div()
            .absolute()
            .top_0()
            .left(theme::hero_center(window) - logical(shown.center_x))
            .w(logical(shown.width))
            .h(logical(shown.height))
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds: Bounds<Pixels>, _, window, cx| {
                        let texture = this.update(cx, |this, _| this.texture(window));
                        if let Some(texture) = texture {
                            window.paint_dynamic_texture(bounds, texture).ok();
                        }
                        window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                            if phase.capture() {
                                this.update(cx, |this, cx| this.touch(event.position, window, cx));
                            }
                        });
                    },
                )
                .size_full(),
            )
    }
}
