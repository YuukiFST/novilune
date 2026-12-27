//! One line of the list of findings: a group or an item.

use gpui::{
    AnimationExt, AnyElement, Context, Div, Rgba, SharedString, SpringAnimation, Stateful,
    Transformation,
    accesskit::{Role, Toggled},
    div, linear_color_stop, linear_gradient, percentage,
    prelude::*,
    px, relative,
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
        _ if totals.items == 0 => session.tr("clean", "limpo").to_string(),
        Language::English => format!("{} of {}", totals.selected_items, totals.items),
        Language::Portuguese => format!("{} de {}", totals.selected_items, totals.items),
    };
    let line = frame(("group", group as usize), place.focused)
        .role(Role::TreeItem)
        .aria_expanded(!collapsed)
        .aria_label(group_name(group, session))
        .on_click(cx.listener(move |this, _, _, cx| this.toggle_collapsed(group, cx)))
        .child(match totals.items {
            0 => done_mark().into_any_element(),
            _ => group_checkbox(group, totals.mark(), totals.selectable_items > 0, cx)
                .into_any_element(),
        })
        .child(div().flex().flex_1().min_w_0().items_center().gap(px(6.0)).child(name).child(caret))
        .child(
            ui::lane(px(102.0))
                .text_right()
                .font_features(ui::tabular())
                .text_color(theme::TEXT_MUTED)
                .child(counted),
        )
        .child(match totals.items {
            0 => ui::lane(px(76.0)),
            _ => ui::size_cell(totals.found, session.language(), theme::TEXT),
        });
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
    let about: SharedString = match &row.state {
        RowState::Failed(error) => error.get(language).to_owned(),
        _ => note(row, session).unwrap_or_else(|| row.item.about.get(language).to_owned()),
    }
    .into();
    let hint = match &row.state {
        RowState::Failed(error) => SharedString::from(error.get(language).to_owned()),
        _ => row.item.about.get(language).to_string().into(),
    };
    let places = places(&row.item);
    let locked = row.item.blocker == Some(Blocker::NeedsAdmin);
    let kept = row.state == RowState::Kept;
    let done = kept || matches!(row.state, RowState::Cleaned(_));
    let (status, status_ink) = status(row, session);
    let hover_group = SharedString::from(format!("line-{index}"));

    let words = div()
        .id("words")
        .flex_1()
        .min_w_0()
        .tooltip(move |_, cx| ui::tooltip(hint.clone(), places.clone(), cx))
        .child(
            div()
                .truncate()
                .when(done, |this| this.text_color(theme::TEXT_SECONDARY))
                .child(name.clone()),
        )
        .child(
            div()
                .truncate()
                .text_size(theme::TEXT_SMALL)
                .line_height(px(16.0))
                .text_color(if done { theme::TEXT_MUTED } else { theme::TEXT_ON_LIGHT })
                .child(about),
        );
    let line = frame(("item", index), place.focused)
        .group(hover_group.clone())
        .role(Role::CheckBox)
        .aria_label(spoken(row, &name, session))
        .aria_toggled(toggled(row))
        .when(session.stage != Stage::Cleaning, |this| {
            this.on_click(cx.listener(move |this, _, _, cx| match () {
                () if kept => {
                    this.session.update(cx, |session, cx| session.toggle_kept(index, cx));
                }
                () if locked => system::reopen_as_admin(&this.session, cx),
                () => this.session.update(cx, |session, cx| session.toggle(index, cx)),
            }))
        })
        .child(light(row, session))
        .child(row_mark(row))
        .child(words)
        .child(row_actions(index, row, hover_group, session, cx))
        .when(!status.is_empty(), |this| {
            this.child(ui::lane(px(102.0)).text_right().text_color(status_ink).child(status))
        })
        .child(match row.tally {
            Some(tally) => {
                let ink = if done { theme::TEXT_MUTED } else { theme::TEXT };
                ui::size_cell(tally.bytes, language, ink)
            }
            None => ui::lane(px(76.0)).text_right().text_color(theme::TEXT_MUTED).child("—"),
        });
    figures::arrive(line, place.arrival, session.listed_at.elapsed())
}

/// The box of a row, or why there is none: a shield when it needs the
/// administrator, a tick once it is clean.
pub fn row_mark(row: &Row) -> AnyElement {
    if matches!(row.state, RowState::Cleaned(_)) {
        return done_mark().into_any_element();
    }
    let reason = match (&row.state, &row.item.blocker) {
        (RowState::Kept, _) => Some(Icon::Prohibit),
        (_, Some(_)) => Some(Icon::Shield),
        _ => None,
    };
    if let Some(reason) = reason {
        let glyph = icon(reason, px(14.0)).text_color(theme::TEXT_MUTED);
        return ui::lane(px(16.0)).flex().justify_center().child(glyph).into_any_element();
    }
    let mark = if row.picked() { Mark::All } else { Mark::Empty };
    ui::checkbox(mark, row.selectable()).into_any_element()
}

fn done_mark() -> Div {
    let glyph = icon(Icon::Check, px(12.0)).text_color(theme::TEXT_SECONDARY);
    ui::lane(px(16.0)).flex().justify_center().child(glyph)
}

pub fn toggled(row: &Row) -> Toggled {
    if row.picked() { Toggled::True } else { Toggled::False }
}

/// What a screen reader says for the row: name, size, and what is special.
fn spoken(row: &Row, name: &str, session: &Session) -> String {
    let size = format::size(row.bytes(), session.language());
    let note = note(row, session).unwrap_or_else(|| status(row, session).0);
    match note.is_empty() {
        true => format!("{name}, {size}"),
        false => format!("{name}, {size}, {note}"),
    }
}

/// Moonlight lying on the row. It fades towards its end, so it never cuts a
/// word; the thread under it measures the item within its group. Both drain
/// while the item is cleaned.
pub fn light(row: &Row, session: &Session) -> impl IntoElement {
    let (beam, thread) = match (&row.state, row.picked()) {
        (RowState::Cleaning, _) => (0.085, 0.9),
        (_, true) => (0.075, 0.42),
        _ => (0.022, 0.13),
    };
    let beam = linear_gradient(
        90.0,
        linear_color_stop(theme::veil(beam), 0.0),
        linear_color_stop(theme::veil(0.0), 1.0),
    );
    let ink = gpui::Hsla::from(theme::MOONLIGHT);
    let thread = linear_gradient(
        90.0,
        linear_color_stop(ink.opacity(0.0), 0.0),
        linear_color_stop(ink.opacity(thread), 1.0),
    );
    let width = share(row.left(), session.largest_in(row.item.group));
    div()
        .absolute()
        .left_0()
        .top(px(2.0))
        .bottom(px(1.0))
        .rounded(theme::RADIUS_CONTROL)
        .bg(beam)
        .child(div().absolute().left(px(8.0)).right_0().bottom_0().h(px(1.5)).bg(thread))
        .with_spring(
            "light",
            SpringAnimation::new(theme::FLOW).to(width).from(0.0),
            |this, width| this.w(relative(width.clamp(0.0, 1.0))),
        )
}

/// What can be done with a row besides ticking it; shown under the pointer.
fn row_actions(
    index: usize,
    row: &Row,
    hover_group: SharedString,
    session: &Session,
    cx: &Context<CleanView>,
) -> impl IntoElement {
    let path = match &row.item.action {
        Action::Sweep(sweeps) => sweeps.first().map(|sweep| sweep.path().to_path_buf()),
        Action::Run(_) => None,
    };
    let show = session.tr("Show in Explorer", "Mostrar no Explorer");
    let keep = match row.state {
        RowState::Kept => session.tr("Allow cleaning", "Permitir limpeza"),
        _ => session.tr("Never clean this", "Nunca limpar isto"),
    };
    let still = matches!(session.stage, Stage::Ready | Stage::Done)
        && !matches!(row.state, RowState::Cleaned(_));
    // Lies over the end of the words, so it takes no width from them.
    let buttons = div()
        .absolute()
        .right(px(-8.0))
        .top(px(-15.0))
        .flex()
        .rounded(theme::RADIUS_CONTROL)
        .bg(theme::SURFACE_RAISED)
        .when(still, |this| {
            this.child(
                ui::icon_button("keep", Icon::Prohibit, keep.into()).tab_stop(false).on_click(
                    cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.session.update(cx, |session, cx| session.toggle_kept(index, cx));
                    }),
                ),
            )
        })
        .when_some(path, |this, path| {
            this.child(
                ui::icon_button("reveal", Icon::FolderOpen, show.into()).tab_stop(false).on_click(
                    cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        system::show_in_explorer(&this.session, &path, cx);
                    }),
                ),
            )
        });
    // The empty box would add a second gap beside it.
    div()
        .relative()
        .ml(px(-12.0))
        .invisible()
        .group_hover(hover_group, |style| style.visible())
        .child(buttons)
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

/// Why the row is not ticked, when that was not the user's choice.
fn note(row: &Row, session: &Session) -> Option<String> {
    if row.item.in_use && row.selectable() {
        let text = session
            .tr("Open now. Close it to clean everything", "Aberto agora. Feche para limpar tudo");
        return Some(text.to_owned());
    }
    let process = match row.item.blocker.as_ref()? {
        Blocker::NeedsAdmin => {
            return Some(session.tr("Needs administrator", "Precisa de administrador").to_string());
        }
        Blocker::RestartPending => {
            let text =
                session.tr("Restart Windows to clean this", "Reinicie o Windows para limpar isto");
            return Some(text.to_owned());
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
        RowState::Stopped => (session.tr("stopped", "parou"), theme::TEXT_SECONDARY),
        RowState::Cleaned(tally) if tally.skipped > 0 => {
            let kept = format::count(tally.skipped, session.language());
            let in_use = session.tr("in use", "em uso");
            return (format!("{kept} {in_use}"), theme::TEXT_SECONDARY);
        }
        RowState::Cleaned(_) => (session.tr("clean", "limpo"), theme::TEXT_SECONDARY),
        RowState::Kept => (session.tr("never cleaned", "nunca limpar"), theme::TEXT_MUTED),
        RowState::Waiting => cost_label(row.item.cost, session),
    };
    (text.to_string(), ink)
}

pub fn cost_label(cost: Cost, session: &Session) -> (&'static str, Rgba) {
    match cost {
        Cost::None => ("", theme::TEXT_MUTED),
        Cost::Rebuild => (session.tr("rebuilds itself", "se refaz sozinho"), theme::TEXT_MUTED),
        Cost::Download => (session.tr("downloads again", "baixa de novo"), theme::TEXT_MUTED),
        Cost::Permanent => (session.tr("permanent", "permanente"), theme::COPPER),
    }
}
