//! Shared components. Every control has hover, pressed, keyboard-focus and
//! disabled states.

use gpui::{
    AnimationExt, AnyView, App, Background, Bounds, BoxShadow, ClickEvent, Div, ElementId,
    FocusHandle, FontFeatureTag, FontFeatures, Hsla, Pixels, Rgba, SharedString, SpringAnimation,
    Stateful, StyleRefinement, UniformListScrollHandle, Window, accesskit::Role, canvas, div, fill,
    linear_color_stop, linear_gradient, point, prelude::*, px, relative, size,
};
use novilune_core::format;
use novilune_core::model::Language;

use crate::icons::{Icon, icon};
use crate::row::Mark;
use crate::theme;

/// Keyboard focus on a translucent surface: a line of light inside the edge.
pub fn focus_ring(style: StyleRefinement) -> StyleRefinement {
    style.shadow(vec![ring(theme::MOONLIGHT, 1.5, true)])
}

/// Keyboard focus on a bright button: a line of light outside, past a gap.
fn focus_halo(style: StyleRefinement) -> StyleRefinement {
    style.shadow(vec![ring(theme::MOONLIGHT, 4.0, false), ring(theme::BACKGROUND, 2.0, false)])
}

fn ring(color: Rgba, spread: f32, inset: bool) -> BoxShadow {
    glow(color.into(), 0.0, spread, inset)
}

fn glow(color: Hsla, blur: f32, spread: f32, inset: bool) -> BoxShadow {
    BoxShadow {
        color,
        offset: point(px(0.0), px(0.0)),
        blur_radius: px(blur),
        spread_radius: px(spread),
        inset,
    }
}

/// Digits of equal width, for anything that changes or lines up in a column.
pub fn tabular() -> FontFeatures {
    FontFeatures::new([(FontFeatureTag::expect_valid(*b"tnum"), 1)])
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Primary,
    Secondary,
    /// For what cannot be undone.
    Permanent,
}

type ClickHandler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

#[derive(IntoElement)]
pub struct Button {
    id: ElementId,
    label: SharedString,
    icon: Option<Icon>,
    tone: Tone,
    disabled: bool,
    wide: bool,
    focus: Option<FocusHandle>,
    progress: Option<f32>,
    on_click: Option<ClickHandler>,
}

impl Button {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>, tone: Tone) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            icon: None,
            tone,
            disabled: false,
            wide: false,
            focus: None,
            progress: None,
            on_click: None,
        }
    }

    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn wide(mut self) -> Self {
        self.wide = true;
        self
    }

    /// Fills the button from the left, from 0 to 1.
    pub fn progress(mut self, progress: Option<f32>) -> Self {
        self.progress = progress;
        self
    }

    pub fn focus(mut self, focus: &FocusHandle) -> Self {
        self.focus = Some(focus.clone());
        self
    }

    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Box::new(f));
        self
    }
}

impl RenderOnce for Button {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let bright = self.tone != Tone::Secondary;
        let (fill, hover, pressed, ink): (Background, Background, Background, Rgba) =
            match self.tone {
                Tone::Primary => (
                    sheen(theme::MOONLIGHT_HOVER, theme::MOONLIGHT_PRESSED),
                    sheen(theme::MOONLIGHT_HOVER, theme::MOONLIGHT),
                    theme::MOONLIGHT_PRESSED.into(),
                    theme::ON_MOONLIGHT,
                ),
                Tone::Permanent => (
                    sheen(theme::COPPER_HOVER, theme::COPPER),
                    theme::COPPER_HOVER.into(),
                    theme::COPPER.into(),
                    theme::ON_MOONLIGHT,
                ),
                Tone::Secondary => (
                    theme::veil(0.07).into(),
                    theme::veil(0.12).into(),
                    theme::veil(0.05).into(),
                    theme::TEXT,
                ),
            };
        let halo = match self.tone {
            Tone::Permanent => theme::COPPER,
            _ => theme::MOONLIGHT,
        };
        let halo = glow(Hsla::from(halo).opacity(0.28), 26.0, 0.0, false);
        let tall = self.wide;
        div()
            .id(self.id)
            .role(Role::Button)
            .aria_label(self.label.clone())
            .aria_disabled(self.disabled)
            .map(|this| match &self.focus {
                Some(focus) => this.track_focus(focus),
                None => this.tab_index(0),
            })
            .h(if tall { px(42.0) } else { px(30.0) })
            .when(self.wide, |this| this.w_full())
            .flex_none()
            .px(if tall { px(18.0) } else { px(12.0) })
            .flex()
            .items_center()
            .justify_center()
            .gap(px(6.0))
            .relative()
            .overflow_hidden()
            .rounded(if tall { px(12.0) } else { theme::RADIUS_CONTROL })
            .bg(fill)
            .text_color(ink)
            .text_size(if tall { px(14.0) } else { theme::TEXT_BODY })
            .font_weight(gpui::FontWeight::MEDIUM)
            .whitespace_nowrap()
            .map(|this| match self.disabled {
                true => this.opacity(0.38),
                false => this
                    .cursor_pointer()
                    .hover(|style| match bright {
                        true => style.bg(hover).shadow(vec![halo]),
                        false => style.bg(hover),
                    })
                    .active(|style| style.bg(pressed))
                    .focus_visible(if bright { focus_halo } else { focus_ring })
                    .when_some(self.on_click, |this, f| this.on_click(f)),
            })
            .when_some(self.progress, |this, share| {
                this.child(
                    div().absolute().left_0().top_0().h_full().bg(theme::veil(0.14)).with_spring(
                        "progress",
                        SpringAnimation::new(theme::FLOW).to(share).from(0.0),
                        |this, share| this.w(relative(share.clamp(0.0, 1.0))),
                    ),
                )
            })
            .when_some(self.icon, |this, glyph| this.child(icon(glyph, px(15.0)).text_color(ink)))
            .child(self.label)
    }
}

fn sheen(top: Rgba, bottom: Rgba) -> Background {
    linear_gradient(180.0, linear_color_stop(top, 0.0), linear_color_stop(bottom, 1.0))
}

pub fn icon_button(id: impl Into<ElementId>, glyph: Icon, label: SharedString) -> Stateful<Div> {
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(label.clone())
        .tab_index(0)
        .size(px(30.0))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded(theme::RADIUS_CONTROL)
        .cursor_pointer()
        .hover(|style| style.bg(theme::veil(0.08)))
        .active(|style| style.bg(theme::veil(0.04)))
        .focus_visible(focus_ring)
        .tooltip(move |_, cx| tooltip(label.clone(), Vec::new(), cx))
        .child(icon(glyph, px(16.0)).text_color(theme::TEXT_SECONDARY))
}

/// The mark grows in and shrinks out. One per id scope.
pub fn checkbox(mark: Mark, enabled: bool) -> Div {
    let filled = mark != Mark::Empty;
    let glyph = if mark == Mark::Some { Icon::Minus } else { Icon::Check };
    div()
        .size(px(16.0))
        .flex_none()
        .relative()
        .rounded(px(5.0))
        .border_1()
        .border_color(theme::CONTROL_EDGE)
        .when(!enabled, |this| this.opacity(0.35))
        .child(
            div()
                .absolute()
                .flex()
                .items_center()
                .justify_center()
                .bg(theme::MOONLIGHT)
                .with_spring(
                    "mark",
                    SpringAnimation::new(theme::SNAP).to(filled),
                    move |this, grown| {
                        let grown = grown.0.clamp(0.0, 1.1);
                        let side = 16.0 * grown;
                        let inset = (14.0 - side) / 2.0;
                        this.size(px(side))
                            .left(px(inset))
                            .top(px(inset))
                            .rounded(px(5.0 * grown))
                            .opacity((grown * 1.6).min(1.0))
                            .child(icon(glyph, px(11.0 * grown)).text_color(theme::ON_MOONLIGHT))
                    },
                ),
        )
}

/// A size in a fixed lane, the unit a step quieter than the number.
pub fn size_cell(bytes: u64, language: Language, ink: Rgba) -> Div {
    let (value, unit) = format::size_parts(bytes, language);
    div()
        .w(px(76.0))
        .flex_none()
        .flex()
        .justify_end()
        .items_baseline()
        .gap(px(4.0))
        .font_features(tabular())
        .text_color(ink)
        .child(value)
        .child(
            div()
                .w(px(20.0))
                .text_size(theme::TEXT_SMALL)
                .text_color(theme::TEXT_MUTED)
                .child(unit),
        )
}

pub struct Segment<T> {
    pub value: T,
    pub label: SharedString,
    pub count: Option<usize>,
}

/// One choice out of a few, side by side.
pub fn segments<T: Copy + PartialEq + 'static>(
    id: &'static str,
    options: Vec<Segment<T>>,
    chosen: T,
    on_choose: impl Fn(T, &mut Window, &mut App) + Clone + 'static,
) -> Div {
    div().flex().flex_none().gap(px(2.0)).p(px(2.0)).rounded(px(10.0)).bg(theme::SURFACE).children(
        options.into_iter().enumerate().map(move |(index, option)| {
            let on_choose = on_choose.clone();
            let selected = option.value == chosen;
            div()
                .id((id, index))
                .role(Role::RadioButton)
                .aria_label(option.label.clone())
                .aria_selected(selected)
                .tab_index(0)
                .h(px(28.0))
                .px(px(10.0))
                .flex()
                .items_center()
                .gap(px(6.0))
                .rounded(theme::RADIUS_CONTROL)
                .cursor_pointer()
                .whitespace_nowrap()
                .text_color(if selected { theme::TEXT } else { theme::TEXT_SECONDARY })
                .when(selected, |this| this.bg(theme::veil(0.10)))
                .when(!selected, |this| this.hover(|style| style.bg(theme::veil(0.05))))
                .focus_visible(focus_ring)
                .on_click(move |_, window, cx| on_choose(option.value, window, cx))
                .child(option.label)
                .when_some(option.count, |this, count| {
                    this.child(
                        div()
                            .font_features(tabular())
                            .text_color(theme::TEXT_MUTED)
                            .child(count.to_string()),
                    )
                })
        }),
    )
}

pub fn page_title(title: impl Into<SharedString>, detail: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(2.0))
        .min_w_0()
        .child(
            div()
                .text_size(theme::TEXT_TITLE)
                .font_weight(gpui::FontWeight::MEDIUM)
                .child(title.into()),
        )
        .child(div().text_color(theme::TEXT_SECONDARY).child(detail.into()))
}

/// Says why a list is empty and what would fill it.
pub fn empty_state(title: impl Into<SharedString>, detail: impl Into<SharedString>) -> Div {
    div()
        .flex_1()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(4.0))
        .child(div().text_size(px(15.0)).child(title.into()))
        .child(
            div()
                .max_w(px(380.0))
                .text_center()
                .text_color(theme::TEXT_SECONDARY)
                .child(detail.into()),
        )
}

struct Tooltip {
    text: SharedString,
    lines: Vec<SharedString>,
}

impl Render for Tooltip {
    fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        div().pt(px(6.0)).pl(px(6.0)).child(
            div()
                .max_w(px(440.0))
                .px(px(10.0))
                .py(px(7.0))
                .flex()
                .flex_col()
                .gap(px(4.0))
                .rounded(theme::RADIUS_CONTROL)
                .bg(theme::SURFACE_RAISED)
                .border_1()
                .border_color(theme::veil(0.08))
                .font_family(theme::FONT)
                .text_size(theme::TEXT_SMALL)
                .text_color(theme::TEXT)
                .child(self.text.clone())
                .children(
                    self.lines
                        .iter()
                        .map(|line| div().text_color(theme::TEXT_SECONDARY).child(line.clone())),
                ),
        )
    }
}

pub fn tooltip(text: SharedString, lines: Vec<SharedString>, cx: &mut App) -> AnyView {
    cx.new(|_| Tooltip { text, lines }).into()
}

/// Keeps both ends of a path; the middle is what repeats.
pub fn shorten_path(path: &str, limit: usize) -> String {
    let length = path.chars().count();
    if length <= limit {
        return path.to_string();
    }
    let head = (limit - 1) / 3;
    let tail = limit - 1 - head;
    let start: String = path.chars().take(head).collect();
    let end: String = path.chars().skip(length - tail).collect();
    format!("{start}…{end}")
}

/// Shows how far a list is scrolled, only when it overflows.
pub fn scroll_thumb(list: &UniformListScrollHandle) -> impl IntoElement {
    let handle = list.0.borrow().base_handle.clone();
    canvas(
        |_, _, _| {},
        move |lane: Bounds<Pixels>, _, window, _| {
            let hidden = handle.max_offset().y;
            if hidden <= px(0.5) {
                return;
            }
            let view = lane.size.height;
            let length = (view * (view / (view + hidden))).max(px(28.0));
            let progress = (-handle.offset().y / hidden).clamp(0.0, 1.0);
            let top = lane.top() + (view - length) * progress;
            let thumb = Bounds::new(point(lane.left(), top), size(lane.size.width, length));
            window.paint_quad(fill(thumb, theme::veil(0.18)).corner_radii(px(2.0)));
        },
    )
    .absolute()
    .top_0()
    .bottom_0()
    .right(px(-8.0))
    .w(px(4.0))
}

pub fn lane(width: Pixels) -> Div {
    div().w(width).flex_none()
}
