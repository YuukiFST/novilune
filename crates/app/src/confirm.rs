//! Asks before something that cannot be brought back is removed.

use gpui::{
    Animation, AnimationExt, Context, Entity, EventEmitter, FocusHandle, ScrollHandle, Window,
    accesskit::Role, div, ease_out_quint, linear_color_stop, linear_gradient, prelude::*, px,
};
use novilune_core::model::Group;

use crate::scrollbar::Scrollbar;
use crate::session::Session;
use crate::theme;
use crate::ui::{self, Button, Tone};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Keep,
    Delete,
}

pub struct Confirm {
    session: Entity<Session>,
    group: Option<Group>,
    keep: FocusHandle,
    delete: FocusHandle,
    scroll: ScrollHandle,
}

impl EventEmitter<Answer> for Confirm {}

impl Confirm {
    pub fn new(
        session: Entity<Session>,
        group: Option<Group>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let keep = cx.focus_handle().tab_stop(true);
        window.focus(&keep, cx);
        Self {
            session,
            group,
            keep,
            delete: cx.focus_handle().tab_stop(true),
            scroll: ScrollHandle::new(),
        }
    }

    /// The dialog has two stops, so Tab and Shift+Tab both go to the other one.
    pub fn swap_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = if self.keep.is_focused(window) { &self.delete } else { &self.keep };
        window.focus(next, cx);
    }
}

fn arrival() -> Animation {
    Animation::new(theme::ARRIVAL).with_easing(ease_out_quint())
}

impl Render for Confirm {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let session = self.session.read(cx);
        let language = session.language();
        let title = session.tr("These cannot be brought back", "Isto não tem volta");
        let keep_label = session.tr("Keep them", "Manter");
        let delete_label = session.tr("Delete for good", "Apagar de vez");
        let rows: Vec<_> = session
            .permanent_picks(self.group)
            .into_iter()
            .map(|row| {
                let about = div()
                    .text_size(theme::TEXT_SMALL)
                    .text_color(theme::TEXT_SECONDARY)
                    .child(row.item.about.get(language).to_string());
                let name = row.item.name.get(language).to_string();
                div()
                    .flex()
                    .gap(px(12.0))
                    .py(px(8.0))
                    .child(div().flex_1().min_w_0().child(name).child(about))
                    .child(match row.tally {
                        Some(tally) => ui::size_cell(tally.bytes, language, theme::TEXT),
                        None => ui::lane(px(76.0)).text_right().child("—"),
                    })
            })
            .collect();
        let keep = Button::new("keep", keep_label, Tone::Secondary)
            .focus(&self.keep)
            .on_click(cx.listener(|_, _, _, cx| cx.emit(Answer::Keep)));
        let delete = Button::new("delete", delete_label, Tone::Permanent)
            .focus(&self.delete)
            .on_click(cx.listener(|_, _, _, cx| cx.emit(Answer::Delete)));

        let shade = gpui::Hsla::from(theme::BACKGROUND);
        let panel = div()
            .id("confirm")
            .relative()
            .shadow_lg()
            .role(Role::AlertDialog)
            .aria_label(title)
            .w_full()
            .max_w(px(460.0))
            .p(px(20.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .rounded(px(16.0))
            .bg(theme::SURFACE_RAISED)
            .border_1()
            .border_color(theme::veil(0.08))
            .child(
                div()
                    .text_size(theme::TEXT_TITLE)
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .child(title),
            )
            .child(
                div()
                    .relative()
                    .child(
                        div()
                            .id("confirm-items")
                            .max_h(px(300.0))
                            .overflow_y_scroll()
                            .track_scroll(&self.scroll)
                            .children(rows),
                    )
                    .child(Scrollbar::new("confirm-bar", &self.scroll).outset(px(16.0))),
            )
            .child(div().flex().justify_end().gap(px(8.0)).child(keep).child(delete));

        div()
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            // Over the list, so the moon stays in sight while it turns to copper.
            .pl(theme::SIDEBAR_WIDTH + theme::hero_width(window) + theme::GUTTER)
            .pr(theme::GUTTER)
            .child(panel.with_animation("rise", arrival(), move |this, shown| {
                this.opacity(shown).top(px(18.0 * (1.0 - shown)))
            }))
            .with_animation("dim", arrival(), move |this, shown| {
                this.bg(linear_gradient(
                    90.0,
                    linear_color_stop(shade.opacity(0.1 * shown), 0.25),
                    linear_color_stop(shade.opacity(0.8 * shown), 0.62),
                ))
            })
    }
}
