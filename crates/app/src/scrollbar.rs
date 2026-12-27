//! The bar beside anything that scrolls: drag the thumb, or press the track to
//! go there. It shows only when there is more than fits.

use gpui::{
    App, Bounds, DispatchPhase, ElementId, HitboxBehavior, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, ScrollHandle, Window, canvas, fill, point, prelude::*,
    px, size,
};

use crate::theme;

/// Width that answers to the pointer; the thumb drawn in it is thinner.
const LANE: Pixels = px(14.0);
const THUMB: Pixels = px(4.0);
const THUMB_HELD: Pixels = px(6.0);
const SHORTEST: Pixels = px(28.0);

/// Goes last in a `relative` parent, over what scrolls.
#[derive(IntoElement)]
pub struct Scrollbar {
    id: ElementId,
    handle: ScrollHandle,
    outset: Pixels,
}

impl Scrollbar {
    pub fn new(id: impl Into<ElementId>, handle: &ScrollHandle) -> Self {
        Self { id: id.into(), handle: handle.clone(), outset: px(0.0) }
    }

    /// Moves the bar into the margin at the right of its parent.
    pub fn outset(mut self, outset: Pixels) -> Self {
        self.outset = outset;
        self
    }
}

#[derive(Clone, Copy)]
struct Track {
    lane: Bounds<Pixels>,
    length: Pixels,
    /// Height of the content that does not fit.
    hidden: Pixels,
}

impl Track {
    fn new(lane: Bounds<Pixels>, handle: &ScrollHandle) -> Option<Self> {
        let hidden = handle.max_offset().y;
        let view = lane.size.height;
        let length = (view * (view / (view + hidden))).max(SHORTEST);
        (hidden > px(0.5) && view > length).then_some(Self { lane, length, hidden })
    }

    fn top(&self, handle: &ScrollHandle) -> Pixels {
        let progress = (-handle.offset().y / self.hidden).clamp(0.0, 1.0);
        self.lane.top() + (self.lane.size.height - self.length) * progress
    }

    fn move_thumb(&self, top: Pixels, handle: &ScrollHandle) {
        let room = self.lane.size.height - self.length;
        let progress = ((top - self.lane.top()) / room).clamp(0.0, 1.0);
        handle.set_offset(point(handle.offset().x, -self.hidden * progress));
    }
}

impl RenderOnce for Scrollbar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        // Where on the thumb the pointer holds it, while it is dragged.
        let grip = window.use_keyed_state(self.id, cx, |_, _| None::<Pixels>);
        let handle = self.handle;
        canvas(
            |lane, window, _| window.insert_hitbox(lane, HitboxBehavior::Normal),
            move |lane, hitbox, window, cx| {
                let Some(track) = Track::new(lane, &handle) else { return };
                let view = window.current_view();
                let held = grip.read(cx).is_some();
                let hovered = hitbox.is_hovered(window);
                let (width, light) = match (held, hovered) {
                    (true, _) => (THUMB_HELD, 0.42),
                    (_, true) => (THUMB_HELD, 0.30),
                    _ => (THUMB, 0.18),
                };
                let corner = point(lane.center().x - width / 2.0, track.top(&handle));
                let thumb = Bounds::new(corner, size(width, track.length));
                window.paint_quad(fill(thumb, theme::veil(light)).corner_radii(width / 2.0));

                window.on_mouse_event({
                    let (grip, handle, hitbox) = (grip.clone(), handle.clone(), hitbox.clone());
                    move |event: &MouseDownEvent, phase, window, cx| {
                        if phase != DispatchPhase::Capture
                            || event.button != MouseButton::Left
                            || !hitbox.is_hovered(window)
                        {
                            return;
                        }
                        let top = track.top(&handle);
                        let inside = event.position.y - top;
                        let on_thumb = inside >= px(0.0) && inside <= track.length;
                        let inside = if on_thumb { inside } else { track.length / 2.0 };
                        track.move_thumb(event.position.y - inside, &handle);
                        grip.write(cx, Some(inside));
                        cx.stop_propagation();
                        cx.notify(view);
                    }
                });
                window.on_mouse_event({
                    let (grip, handle) = (grip.clone(), handle.clone());
                    move |event: &MouseMoveEvent, phase, window, cx| {
                        if phase != DispatchPhase::Capture {
                            return;
                        }
                        match *grip.read(cx) {
                            Some(inside) if event.dragging() => {
                                track.move_thumb(event.position.y - inside, &handle);
                                cx.stop_propagation();
                                cx.notify(view);
                            }
                            // The button went up outside the window.
                            Some(_) => {
                                grip.write(cx, None);
                                cx.notify(view);
                            }
                            None if hitbox.is_hovered(window) != hovered => cx.notify(view),
                            None => {}
                        }
                    }
                });
                window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture && grip.read(cx).is_some() {
                        grip.write(cx, None);
                        cx.stop_propagation();
                        cx.notify(view);
                    }
                });
            },
        )
        .absolute()
        .top_0()
        .bottom_0()
        .right(-self.outset)
        .w(LANE)
    }
}
