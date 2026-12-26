//! Quantities that move: rolling digits, the small moon, rows arriving.

use std::time::Duration;

use gpui::{
    Animation, AnimationExt, Bounds, Div, PathBuilder, Pixels, Rgba, SpringAnimation, Stateful,
    Window, canvas, div, ease_out_quint, fill, point, prelude::*, px,
};
use novilune_core::format;
use novilune_core::model::Language;

use crate::theme;
use crate::ui::tabular;

/// A size as large as the page allows, its unit on the same baseline.
pub fn display_size(bytes: u64, language: Language, note: &str) -> Div {
    let (value, unit) = format::size_parts(bytes, language);
    // The digits are placed one by one, so the row has no baseline to share.
    let lift = theme::TEXT_DISPLAY * 0.155;
    div()
        .flex()
        .items_end()
        .gap(px(8.0))
        .child(rolling_number(&value, theme::TEXT_DISPLAY, theme::TEXT))
        .child(
            div()
                .pb(px(lift))
                .text_size(px(24.0))
                .line_height(px(28.0))
                .text_color(theme::TEXT_SECONDARY)
                .child(format!("{unit}{note}")),
        )
}

/// Digits roll to their new value; the ones that did not change stay still.
fn rolling_number(text: &str, size: f32, ink: Rgba) -> Div {
    let line = size * 1.14;
    let last = text.chars().count();
    let glyphs = text.chars().enumerate().map(|(position, character)| {
        let Some(digit) = character.to_digit(10) else {
            return div().h(px(line)).child(character.to_string()).into_any_element();
        };
        let digit = digit as f32;
        // Counted from the right, so the units keep their column.
        let column = ("digit", last - position);
        div()
            .relative()
            .w(px(size * 0.6))
            .overflow_hidden()
            .h(px(line))
            .with_spring(column, SpringAnimation::new(theme::FLOW).to(digit), move |this, value| {
                let below = value.floor();
                let turned = value - below;
                let face = |digit: f32, offset: f32| {
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .top(px(offset * line * 0.7))
                        .text_center()
                        .opacity((1.0 - offset.abs()).powi(2))
                        .child((digit.rem_euclid(10.0) as u32).to_string())
                };
                this.child(face(below, -turned))
                    .when(turned > 0.001, |this| this.child(face(below + 1.0, 1.0 - turned)))
            })
            .into_any_element()
    });
    div()
        .flex()
        .flex_none()
        .text_size(px(size))
        .line_height(px(line))
        .font_weight(gpui::FontWeight::LIGHT)
        .font_features(tabular())
        .text_color(ink)
        .children(glyphs.collect::<Vec<_>>())
}

/// Rows arrive one after the other, only while `fresh` says the list is new.
pub fn arrive(mut row: Stateful<Div>, position: usize, list_age: Duration) -> gpui::AnyElement {
    let delay = 28 * position.min(18) as u64;
    let whole = theme::ARRIVAL + Duration::from_millis(delay);
    // The wrapper stays once the entrance is over: without it the springs inside
    // the row would lose their state and start again.
    let left = if list_age > whole { Duration::from_millis(1) } else { whole };
    let begins = delay as f32 / whole.as_millis() as f32;
    let settle = ease_out_quint();
    let opacity = row.style().opacity.unwrap_or(1.0);
    row.with_animation("arrive", Animation::new(left), move |row, time| {
        let shown = settle(((time - begins) / (1.0 - begins)).clamp(0.0, 1.0));
        row.opacity(opacity * shown).top(px(14.0 * (1.0 - shown)))
    })
    .into_any_element()
}

/// The moon as a mark: the lit share of a small disc.
pub fn phase_glyph(lit: f32, side: f32) -> impl IntoElement {
    div().size(px(side)).flex_none().with_spring(
        "phase",
        SpringAnimation::new(theme::FLOW).to(lit),
        move |this, lit| {
            this.child(
                canvas(
                    |_, _, _| {},
                    move |bounds: Bounds<Pixels>, _, window, _| paint_phase(bounds, lit, window),
                )
                .size_full(),
            )
        },
    )
}

fn paint_phase(bounds: Bounds<Pixels>, lit: f32, window: &mut Window) {
    const STEPS: usize = 28;
    let radius = bounds.size.width / 2.0;
    window.paint_quad(fill(bounds, theme::veil(0.16)).corner_radii(radius));
    let lit = lit.clamp(0.0, 1.0);
    if lit < 0.02 {
        return;
    }
    let center = bounds.center();
    let tilt = (-0.42_f32).sin_cos();
    let spot = |x: f32, y: f32| {
        let (sin, cos) = tilt;
        point(center.x + radius * (x * cos - y * sin), center.y + radius * (x * sin + y * cos))
    };
    let turn = |step: usize| std::f32::consts::PI * (step as f32 / STEPS as f32 - 0.5);
    let mut path = PathBuilder::fill();
    path.move_to(spot(0.0, -1.0));
    for step in 1..=STEPS {
        path.line_to(spot(turn(step).cos(), turn(step).sin()));
    }
    for step in (0..STEPS).rev() {
        path.line_to(spot(turn(step).cos() * (1.0 - 2.0 * lit), turn(step).sin()));
    }
    path.close();
    if let Ok(path) = path.build() {
        window.paint_path(path, theme::MOONLIGHT);
    }
}
