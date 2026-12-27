//! What was freed so far.

use gpui::{
    AnimationExt, Context, Entity, ScrollHandle, SharedString, SpringAnimation, Window,
    accesskit::Role, div, prelude::*, px, relative,
};
use novilune_core::format;
use novilune_core::model::Language;
use novilune_core::store::Run;

use crate::found_line::group_name;
use crate::projects_view::days_ago;
use crate::scrollbar::Scrollbar;
use crate::session::{Session, share, unix_now};
use crate::{theme, ui};

const SHADES: [f32; 4] = [0.9, 0.55, 0.34, 0.2];

pub struct HistoryView {
    session: Entity<Session>,
    scroll: ScrollHandle,
}

impl HistoryView {
    pub fn new(session: Entity<Session>, cx: &mut Context<Self>) -> Self {
        cx.observe(&session, |_, _, cx| cx.notify()).detach();
        Self { session, scroll: ScrollHandle::new() }
    }
}

fn run_row(position: usize, run: &Run, largest: u64, session: &Session) -> impl IntoElement {
    let language = session.language();
    let days = (unix_now().saturating_sub(run.finished_at_unix) / 86_400) as u32;
    let mut parts = run.by_group.clone();
    parts.sort_by_key(|(_, bytes)| std::cmp::Reverse(*bytes));
    let breakdown = parts
        .iter()
        .take(2)
        .map(|(group, bytes)| {
            format!("{} {}", group_name(*group, session), format::size(*bytes, language))
        })
        .collect::<Vec<_>>()
        .join(", ");
    // One light per group, the largest first and brightest.
    let segments = parts.iter().enumerate().map(|(place, (group, bytes))| {
        let ink = gpui::Hsla::from(theme::MOONLIGHT);
        let tone = SHADES[place.min(SHADES.len() - 1)];
        let hint = SharedString::from(format!(
            "{}, {}",
            group_name(*group, session),
            format::size(*bytes, language)
        ));
        div()
            .id(("part", place))
            .h_full()
            .min_w(px(2.0))
            .flex_basis(px(0.0))
            .flex_grow(share(*bytes, run.bytes).max(0.001))
            .bg(ink.opacity(tone))
            .tooltip(move |_, cx| ui::tooltip(hint.clone(), Vec::new(), cx))
    });
    let bar = div()
        .id(("bar", position))
        .h(px(8.0))
        .flex()
        .gap(px(2.0))
        .rounded_full()
        .overflow_hidden()
        .children(segments)
        .with_spring(
            ("grow", position),
            SpringAnimation::new(theme::FLOW).to(share(run.bytes, largest).max(0.02)).from(0.0),
            |this, grown| this.w(relative(grown.max(0.0))),
        );
    div()
        .h(theme::ROW_HEIGHT)
        .flex()
        .items_center()
        .gap(px(16.0))
        .child(ui::lane(px(104.0)).child(days_ago(days, language)))
        .child(div().flex_1().min_w(px(160.0)).max_w(px(520.0)).child(bar))
        .child(ui::size_cell(run.bytes, language, theme::TEXT))
        .child(
            div().flex_1().min_w_0().truncate().text_color(theme::TEXT_SECONDARY).child(breakdown),
        )
}

impl Render for HistoryView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let session = self.session.read(cx);
        let runs = &session.history;
        let page = div().size_full().flex().flex_col().gap(px(14.0)).pt(px(8.0)).px(theme::GUTTER);
        let title = session.tr("History", "Histórico");
        if runs.is_empty() {
            return page.child(ui::page_title(title, "")).child(ui::empty_state(
                session.tr("No cleanings yet", "Nenhuma limpeza ainda"),
                session.tr(
                    "Each cleaning is listed here with what it freed.",
                    "Cada limpeza aparece aqui com o que liberou.",
                ),
            ));
        }
        let total = format::size(runs.iter().map(|run| run.bytes).sum(), session.language());
        let detail = match (session.language(), runs.len()) {
            (Language::English, 1) => format!("{total} freed in one cleaning"),
            (Language::English, count) => format!("{total} freed in {count} cleanings"),
            (Language::Portuguese, 1) => format!("{total} liberados em uma limpeza"),
            (Language::Portuguese, count) => format!("{total} liberados em {count} limpezas"),
        };
        let largest = runs.iter().map(|run| run.bytes).max().unwrap_or(1);
        let rows: Vec<_> = runs
            .iter()
            .enumerate()
            .map(|(position, run)| run_row(position, run, largest, session))
            .collect();
        page.child(ui::page_title(title, detail)).child(
            div()
                .relative()
                .flex_1()
                .min_h_0()
                .child(
                    div()
                        .id("runs")
                        .role(Role::List)
                        .aria_label(title)
                        .size_full()
                        .overflow_y_scroll()
                        .track_scroll(&self.scroll)
                        .children(rows),
                )
                .child(Scrollbar::new("runs-bar", &self.scroll).outset(px(12.0))),
        )
    }
}
