//! One line of the list of findings: a group or an item.

use gpui::{
    AnimationExt, AnyElement, Context, Div, Rgba, SharedString, SpringAnimation, Stateful,
    Transformation, accesskit::Role, div, linear_color_stop, linear_gradient, percentage,
    prelude::*, px, relative,
};
use novilune_core::format;
use novilune_core::model::{Action, Blocker, Cost, Group, Item, Language};

use crate::clean_view::CleanView;
use crate::figures;
use crate::icons::{Icon, icon};
use crate::row::{Mark, Row, RowState};
use crate::session::{Session, Stage, share};
use crate::{system, theme, ui};

pub fn group_name(group: Group, session: &Session) -> &'static str {
    match group {
        Group::System => "Windows",
        Group::Apps => session.tr("Apps and browsers", "Apps e navegadores"),
        Group::Dev => session.tr("Developer tools", "Ferramentas de desenvolvimento"),
        Group::Projects => session.tr("Projects", "Projetos"),
        Group::Deep => session.tr("Deep clean", "Limpeza profunda"),
    }
}

/// Where a line stands on screen.
#[derive(Clone, Copy)]
pub struct Place {
    /// Lines above it in the viewport, for the staggered entrance.
    pub arrival: usize,
    /// The keyboard is on it.
    pub focused: bool,
}

fn frame(id: (&'static str, usize), focused: bool) -> Stateful<Div> {
    div()
        .id(id)
        .relative()
        .h(theme::ROW_HEIGHT)
        .w_full()
        .px(px(12.0))
        .flex()
        .items_center()
        .gap(px(12.0))
        .rounded(theme::RADIUS_CONTROL)
        .cursor_pointer()
        .hover(|style| style.bg(theme::veil(0.045)))
        .when(focused, |this| this.border_1().border_color(theme::MOONLIGHT).px(px(11.0)))
}

pub fn group_line(
    place: Place,
    group: Group,
    collapsed: bool,
    session: &Session,
    cx: &Context<CleanView>,
) -> AnyElement {
    let totals = session.totals(Some(group));
    let caret = icon(Icon::CaretRight, px(12.0)).text_color(theme::TEXT_MUTED).with_spring(
        "caret",
        SpringAnimation::new(theme::SNAP).to(!collapsed),
        |this, turn| {
            let turn = (turn.0 * 0.25).clamp(0.0, 1.0);
            this.with_transformation(Transformation::rotate(percentage(turn)))
        },
    );
    let name = div()
        .truncate()
        .text_size(px(14.0))
        .font_weight(gpui::FontWeight::MEDIUM)
        .child(group_name(group, session));
    let counted = match session.language() {
        Language::English => format!("{} of {}", totals.selected_items, totals.items),
        Language::Portuguese => format!("{} de {}", totals.selected_items, totals.items),
    };
    let line = frame(("group", group as usize), place.focused)
        .role(Role::TreeItem)
        .aria_expanded(!collapsed)
        .aria_label(group_name(group, session))
        .on_click(cx.listener(move |this, _, _, cx| this.toggle_collapsed(group, cx)))
        .child(group_checkbox(group, totals.mark(), totals.selectable_items > 0, cx))
        .child(div().flex().flex_1().min_w_0().items_center().gap(px(6.0)).child(name).child(caret))
        .child(
            ui::lane(px(102.0))
                .text_right()
                .font_features(ui::tabular())
                .text_color(theme::TEXT_MUTED)
                .child(counted),
        )
        .child(ui::size_cell(totals.found, session.language(), theme::TEXT));
    figures::arrive(line, place.arrival, session.listed_at.elapsed())
}

fn group_checkbox(
    group: Group,
    mark: Mark,
    enabled: bool,
    cx: &Context<CleanView>,
) -> impl IntoElement {
    // Padding widens the target; the negative margin keeps the box on its line.
    div()
        .id("group-check")
        .p(px(10.0))
        .m(px(-10.0))
        .on_click(cx.listener(move |this, _, _, cx| {
            cx.stop_propagation();
            this.session.update(cx, |session, cx| session.toggle_group(group, cx));
        }))
        .child(ui::checkbox(mark, enabled))
}

pub fn item_line(
    place: Place,
    index: usize,
    session: &Session,
    cx: &Context<CleanView>,
) -> AnyElement {
    let row = &session.rows[index];
    let language = session.language();
    let name: SharedString = row.item.name.get(language).to_string().into();
    let about: SharedString = blocker_text(row, session)
        .unwrap_or_else(|| row.item.about.get(language).to_string())
        .into();
    let hint = match &row.state {
        RowState::Failed(error) => SharedString::from(error.clone()),
        _ => row.item.about.get(language).to_string().into(),
    };
    let places = places(&row.item);
    let mark = if row.picked() { Mark::All } else { Mark::Empty };
    let (status, status_ink) = status(row, session);
    let hover_group = SharedString::from(format!("line-{index}"));

    let words = div()
        .id("words")
        .flex_1()
        .min_w_0()
        .tooltip(move |_, cx| ui::tooltip(hint.clone(), places.clone(), cx))
        .child(div().truncate().child(name.clone()))
        .child(
            div()
                .truncate()
                .text_size(theme::TEXT_SMALL)
                .line_height(px(16.0))
                .text_color(theme::TEXT_MUTED)
                .child(about),
        );
    let line = frame(("item", index), place.focused)
        .group(hover_group.clone())
        .role(Role::CheckBox)
        .aria_label(name)
        .aria_selected(row.picked())
        .when(matches!(row.state, RowState::Cleaned(_)), |this| this.opacity(0.55))
        .when(session.stage != Stage::Cleaning, |this| {
            this.on_click(cx.listener(move |this, _, _, cx| {
                this.session.update(cx, |session, cx| session.toggle(index, cx));
            }))
        })
        .child(light(row, session))
        .child(ui::checkbox(mark, row.selectable()))
        .child(words)
        .children(open_folder_button(&row.item, hover_group, session, cx))
        .child(ui::lane(px(102.0)).text_right().text_color(status_ink).child(status))
        .child(match row.tally {
            Some(tally) => ui::size_cell(tally.bytes, language, theme::TEXT),
            None => ui::lane(px(76.0)).text_right().text_color(theme::TEXT_MUTED).child("—"),
        });
    figures::arrive(line, place.arrival, session.listed_at.elapsed())
}

/// Moonlight lying on the row, as wide as the item is large within its group.
/// It drains while the item is cleaned.
pub fn light(row: &Row, session: &Session) -> impl IntoElement {
    let width = share(row.bytes(), session.largest_in(row.item.group));
    let left = match row.state {
        RowState::Cleaned(_) => 0.0,
        RowState::Cleaning => 1.0 - share(row.freed, row.bytes()).min(1.0),
        RowState::Waiting | RowState::Failed(_) => 1.0,
    };
    let strength = match (&row.state, row.picked()) {
        (RowState::Cleaning, _) => 0.20,
        (_, true) => 0.085,
        _ => 0.028,
    };
    let beam = linear_gradient(
        90.0,
        linear_color_stop(theme::veil(strength * 0.12), 0.0),
        linear_color_stop(theme::veil(strength), 1.0),
    );
    div()
        .absolute()
        .left_0()
        .top(px(2.0))
        .bottom(px(2.0))
        .rounded(theme::RADIUS_CONTROL)
        .bg(beam)
        .with_spring(
            "light",
            SpringAnimation::new(theme::FLOW).to(width * left).from(0.0),
            |this, width| this.w(relative(width.clamp(0.0, 1.0))),
        )
}

fn open_folder_button(
    item: &Item,
    hover_group: SharedString,
    session: &Session,
    cx: &Context<CleanView>,
) -> Option<impl IntoElement> {
    let Action::Sweep(sweeps) = &item.action else { return None };
    let path = sweeps.first()?.path().to_path_buf();
    let label: SharedString = session.tr("Show in Explorer", "Mostrar no Explorer").into();
    let button = ui::icon_button("reveal", Icon::FolderOpen, label).tab_stop(false).on_click(
        cx.listener(move |this, _, _, cx| {
            cx.stop_propagation();
            system::show_in_explorer(&this.session, &path, cx);
        }),
    );
    // Lies over the end of the words, so it takes no width from them.
    let button = button.absolute().right_0().top(px(-15.0)).bg(theme::SURFACE_RAISED);
    let shown = div().relative().invisible().group_hover(hover_group, |style| style.visible());
    Some(shown.child(button))
}

fn places(item: &Item) -> Vec<SharedString> {
    const SHOWN: usize = 5;
    let Action::Sweep(sweeps) = &item.action else { return Vec::new() };
    let mut lines: Vec<SharedString> = sweeps
        .iter()
        .take(SHOWN)
        .map(|sweep| ui::shorten_path(&sweep.path().display().to_string(), 68).into())
        .collect();
    if sweeps.len() > SHOWN {
        lines.push(format!("+{}", sweeps.len() - SHOWN).into());
    }
    lines
}

fn blocker_text(row: &Row, session: &Session) -> Option<String> {
    let process = match row.item.blocker.as_ref()? {
        Blocker::NeedsAdmin => {
            return Some(session.tr("Needs administrator", "Precisa de administrador").to_string());
        }
        Blocker::Running(process) => process,
    };
    Some(match session.language() {
        Language::English => format!("Close {process} to clean this"),
        Language::Portuguese => format!("Feche {process} para limpar isto"),
    })
}

fn status(row: &Row, session: &Session) -> (String, Rgba) {
    let (text, ink) = match &row.state {
        RowState::Cleaning => (session.tr("cleaning…", "limpando…"), theme::TEXT),
        RowState::Failed(_) => (session.tr("failed", "falhou"), theme::DANGER),
        RowState::Cleaned(tally) if tally.skipped > 0 => {
            let kept = format::count(tally.skipped, session.language());
            let in_use = session.tr("in use", "em uso");
            return (format!("{kept} {in_use}"), theme::TEXT_SECONDARY);
        }
        RowState::Cleaned(_) => (session.tr("clean", "limpo"), theme::TEXT_SECONDARY),
        RowState::Waiting => cost_label(row.item.cost, session),
    };
    (text.to_string(), ink)
}

pub fn cost_label(cost: Cost, session: &Session) -> (&'static str, Rgba) {
    match cost {
        Cost::None => ("", theme::TEXT_MUTED),
        Cost::Rebuild => (session.tr("rebuilds itself", "recria sozinho"), theme::TEXT_MUTED),
        Cost::Download => (session.tr("downloads again", "baixa de novo"), theme::TEXT_MUTED),
        Cost::Permanent => (session.tr("permanent", "permanente"), theme::COPPER),
    }
}
