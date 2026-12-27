//! The main page: the moon, what the selection frees, and everything found.

use std::ops::Range;
use std::time::Duration;

use gpui::{
    AnimationExt, AnyElement, Context, Entity, EventEmitter, FocusHandle, Rgba, ScrollStrategy,
    SharedString, SpringAnimation, UniformListScrollHandle, Window, accesskit::Role, div,
    prelude::*, px, relative, uniform_list,
};
use novilune_core::format;
use novilune_core::model::{Group, Language};

use crate::figures;
use crate::found_line::{self, Place};
use crate::icons::Icon;
use crate::scrollbar::Scrollbar;
use crate::session::{Session, Stage, share};
use crate::shell::{CleanRequested, Collapse, CursorDown, CursorUp, Expand, ToggleRow};
use crate::sky_view::{Scene, SkyView};
use crate::ui::{self, Button, Tone};
use crate::{system, theme};

/// After a cleaning ends, how long the main button ignores presses.
const SETTLING: Duration = Duration::from_millis(700);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Line {
    Group(Group),
    Item(usize),
}

pub struct CleanView {
    pub session: Entity<Session>,
    collapsed: Vec<Group>,
    scroll: UniformListScrollHandle,
    list_focus: FocusHandle,
    cursor: usize,
}

impl EventEmitter<CleanRequested> for CleanView {}

impl CleanView {
    pub fn new(session: Entity<Session>, sky: Entity<SkyView>, cx: &mut Context<Self>) -> Self {
        cx.observe(&session, move |_, session, cx| {
            let scene = scene(session.read(cx));
            sky.update(cx, |sky, cx| sky.play(scene, cx));
            cx.notify();
        })
        .detach();
        Self {
            session,
            collapsed: vec![Group::Projects],
            scroll: UniformListScrollHandle::new(),
            list_focus: cx.focus_handle().tab_index(0).tab_stop(true),
            cursor: 0,
        }
    }

    pub fn toggle_collapsed(&mut self, group: Group, cx: &mut Context<Self>) {
        self.set_collapsed(group, !self.collapsed.contains(&group), cx);
    }

    fn set_collapsed(&mut self, group: Group, collapsed: bool, cx: &mut Context<Self>) {
        self.collapsed.retain(|other| *other != group);
        if collapsed {
            self.collapsed.push(group);
        }
        cx.notify();
    }

    fn lines(&self, session: &Session) -> Vec<Line> {
        let mut lines = Vec::with_capacity(session.rows.len() + Group::ALL.len());
        for group in Group::ALL {
            let mut members =
                (0..session.rows.len()).filter(|&i| session.rows[i].item.group == group).peekable();
            if members.peek().is_none() {
                continue;
            }
            lines.push(Line::Group(group));
            if !self.collapsed.contains(&group) {
                lines.extend(members.map(Line::Item));
            }
        }
        lines
    }

    fn move_cursor(&mut self, step: isize, cx: &mut Context<Self>) {
        let count = self.lines(self.session.read(cx)).len();
        if count == 0 {
            return;
        }
        self.cursor = self.cursor.saturating_add_signed(step).min(count - 1);
        self.scroll.scroll_to_item(self.cursor, ScrollStrategy::Center);
        cx.notify();
    }

    fn fold_at_cursor(&mut self, collapsed: bool, cx: &mut Context<Self>) {
        let lines = self.lines(self.session.read(cx));
        let above = lines.iter().enumerate().take(self.cursor + 1).rev();
        let owner = above.filter_map(|(position, line)| match line {
            Line::Group(group) => Some((position, *group)),
            Line::Item(_) => None,
        });
        if let Some((position, group)) = owner.take(1).next() {
            self.cursor = position;
            self.set_collapsed(group, collapsed, cx);
        }
    }

    fn toggle_at_cursor(&mut self, cx: &mut Context<Self>) {
        let line = self.lines(self.session.read(cx)).get(self.cursor).copied();
        self.session.update(cx, |session, cx| match line {
            Some(Line::Group(group)) => session.toggle_group(group, cx),
            Some(Line::Item(index)) => session.toggle(index, cx),
            None => {}
        });
    }

    fn hero(&self, window: &Window, cx: &Context<Self>) -> impl IntoElement {
        let session = self.session.read(cx);
        let (bytes, caption) = headline(session);
        let number = figures::display_size(bytes, session.language(), "");

        div()
            .w(theme::hero_width(window))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .items_center()
            .px(theme::GUTTER)
            .pb(theme::GUTTER)
            .child(div().h(SkyView::clearance(window) + px(18.0)).flex_none())
            .child(number)
            .child(div().text_center().text_color(theme::TEXT_SECONDARY).child(caption))
            // Keeps its height without words, so the button never moves.
            .child(
                div()
                    .h(px(18.0))
                    .text_size(theme::TEXT_SMALL)
                    .text_color(theme::TEXT_MUTED)
                    .children(split_by_drive(session)),
            )
            .child(div().mt(px(14.0)).w_full().child(self.primary_action(session, cx)))
            .children(drive_bar(session).map(|bar| div().mt(px(26.0)).w_full().child(bar)))
    }

    fn primary_action(&self, session: &Session, cx: &Context<Self>) -> Button {
        let selected = session.totals(None);
        let more = session.stage == Stage::Done && selected.selected_items > 0;
        let size = format::size(selected.selected, session.language());
        let label = match (session.stage, session.language()) {
            (Stage::Scanning, _) => session.tr("Looking…", "Procurando…").to_owned(),
            (Stage::Ready, _) => session.tr("Clean", "Limpar").to_owned(),
            (Stage::Cleaning, _) => session.tr("Stop", "Parar").to_owned(),
            (Stage::Done, _) if more && session.was_stopped => {
                session.tr("Continue", "Continuar").to_owned()
            }
            (Stage::Done, Language::English) if more => format!("Clean {size} more"),
            (Stage::Done, Language::Portuguese) if more => format!("Limpar mais {size}"),
            (Stage::Done, _) => session.tr("Look again", "Procurar de novo").to_owned(),
        };
        let nothing = session.stage == Stage::Ready && selected.selected_items == 0;
        let calm = session.stage == Stage::Cleaning || (session.stage == Stage::Done && !more);
        let tone = if calm { Tone::Secondary } else { Tone::Primary };
        Button::new("primary", label, tone)
            .wide()
            .progress(
                (session.stage == Stage::Cleaning)
                    .then(|| share(session.freed.bytes, session.planned)),
            )
            .disabled(nothing || session.stage == Stage::Scanning)
            .on_click(cx.listener(|this, _, _, cx| {
                let session = this.session.read(cx);
                match session.stage {
                    Stage::Ready => cx.emit(CleanRequested(None)),
                    Stage::Cleaning => this.session.update(cx, |session, _| session.stop()),
                    // The button changed under the pointer of someone pressing Stop.
                    Stage::Done if session.finished_at.elapsed() < SETTLING => {}
                    Stage::Done if session.totals(None).selected_items > 0 => {
                        cx.emit(CleanRequested(None));
                    }
                    Stage::Done => this.session.update(cx, |session, cx| session.scan(cx)),
                    Stage::Scanning => {}
                }
            }))
    }

    fn toolbar(&self, cx: &Context<Self>) -> impl IntoElement {
        let session = self.session.read(cx);
        let locked = session.locked_bytes();
        let settings = &session.settings;
        let customized = !settings.opted_in.is_empty() || !settings.opted_out.is_empty();
        let idle = !session.busy();
        let title = div()
            .flex_1()
            .min_w_0()
            .truncate()
            .text_size(theme::TEXT_TITLE)
            .font_weight(gpui::FontWeight::MEDIUM)
            .child(session.tr("What was found", "O que foi encontrado"));
        div()
            .h(px(46.0))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(8.0))
            .pl(px(12.0))
            .child(title)
            .when(customized && idle, |this| {
                let label = session.tr("Use recommended", "Usar o recomendado");
                this.child(Button::new("recommended", label, Tone::Secondary).on_click(
                    cx.listener(|this, _, _, cx| {
                        this.session.update(cx, |session, cx| session.select_recommended(cx));
                    }),
                ))
            })
            .when(locked > 0 && idle, |this| this.child(unlock_button(locked, session, cx)))
            .child(match session.stage {
                Stage::Scanning => {
                    let label = session.tr("Stop looking", "Parar de procurar");
                    ui::icon_button("stop-scan", Icon::Close, label.into()).on_click(cx.listener(
                        |this, _, _, cx| this.session.update(cx, |session, _| session.stop()),
                    ))
                }
                _ => {
                    let label = session.tr("Look again (F5)", "Procurar de novo (F5)");
                    ui::icon_button("rescan", Icon::Refresh, label.into()).on_click(cx.listener(
                        |this, _, _, cx| this.session.update(cx, |session, cx| session.scan(cx)),
                    ))
                }
            })
    }

    fn render_lines(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let session = self.session.read(cx);
        let lines = self.lines(session);
        let keyboard = self.list_focus.is_focused(window) && window.last_input_was_keyboard();
        let first = range.start;
        range
            .filter_map(|position| lines.get(position).map(|line| (position, *line)))
            .map(|(position, line)| {
                let place = Place {
                    arrival: position - first,
                    focused: keyboard && position == self.cursor,
                };
                match line {
                    Line::Group(group) => {
                        let collapsed = self.collapsed.contains(&group);
                        found_line::group_line(place, group, collapsed, session, cx)
                    }
                    Line::Item(index) => found_line::item_line(place, index, session, cx),
                }
            })
            .collect()
    }

    fn list(&self, count: usize, label: &'static str, cx: &Context<Self>) -> impl IntoElement {
        div()
            .id("found")
            .key_context("List")
            .role(Role::Tree)
            .aria_label(label)
            .track_focus(&self.list_focus)
            .on_action(cx.listener(|this, _: &CursorUp, _, cx| this.move_cursor(-1, cx)))
            .on_action(cx.listener(|this, _: &CursorDown, _, cx| this.move_cursor(1, cx)))
            .on_action(cx.listener(|this, _: &Collapse, _, cx| this.fold_at_cursor(true, cx)))
            .on_action(cx.listener(|this, _: &Expand, _, cx| this.fold_at_cursor(false, cx)))
            .on_action(cx.listener(|this, _: &ToggleRow, _, cx| this.toggle_at_cursor(cx)))
            .relative()
            .flex_1()
            .min_h_0()
            .child(
                uniform_list("lines", count, cx.processor(Self::render_lines))
                    .track_scroll(&self.scroll)
                    .size_full(),
            )
            .child(
                Scrollbar::new("lines-bar", &self.scroll.0.borrow().base_handle).outset(px(12.0)),
            )
    }
}

fn scene(session: &Session) -> Scene {
    if session.spotless() {
        return Scene::Eclipse;
    }
    let lit = session.lit_share();
    match session.stage {
        Stage::Scanning => Scene::Orbit,
        Stage::Cleaning => Scene::Shedding { lit },
        Stage::Ready | Stage::Done => Scene::Phase { lit },
    }
}

/// The big number and the sentence under it.
fn headline(session: &Session) -> (u64, String) {
    let totals = session.totals(None);
    match session.stage {
        Stage::Scanning => {
            (totals.found, session.tr("found so far", "encontrados até agora").to_string())
        }
        Stage::Ready if totals.found == 0 => {
            (0, session.tr("Nothing to clean", "Nada para limpar").to_string())
        }
        Stage::Ready => {
            let found = format::size(totals.found, session.language());
            let caption = match session.language() {
                Language::English => format!("selected of {found} found"),
                Language::Portuguese => format!("selecionados de {found} encontrados"),
            };
            (totals.selected, caption)
        }
        Stage::Cleaning => {
            (session.freed.bytes, session.tr("freed so far", "liberados até agora").to_string())
        }
        Stage::Done => (session.freed.bytes, done_caption(session)),
    }
}

fn done_caption(session: &Session) -> String {
    let seconds = session.took.as_secs().max(1);
    let freed = match session.was_stopped {
        true => session.tr("freed before it stopped", "liberados antes de parar").to_owned(),
        false => format!("{} {seconds} s", session.tr("freed in", "liberados em")),
    };
    let mut parts = vec![freed];
    if session.failures > 0 {
        parts.push(match (session.failures, session.language()) {
            (1, Language::English) => "1 item failed".to_owned(),
            (count, Language::English) => format!("{count} items failed"),
            (1, Language::Portuguese) => "1 item falhou".to_owned(),
            (count, Language::Portuguese) => format!("{count} itens falharam"),
        });
    }
    if session.freed.skipped > 0 {
        let kept = format::count(session.freed.skipped, session.language());
        let stayed = session.tr("files in use stayed", "arquivos em uso ficaram");
        parts.push(format!("{kept} {stayed}"));
    }
    parts.join(". ")
}

/// Where the selection is, when not all of it is on the Windows drive.
fn split_by_drive(session: &Session) -> Option<String> {
    if session.stage != Stage::Ready {
        return None;
    }
    let selected = session.totals(None).selected;
    let here = session.selected_on_system_drive();
    let elsewhere = selected.saturating_sub(here);
    if share(elsewhere, selected) < 0.02 {
        return None;
    }
    if share(here, selected) < 0.02 {
        return Some(session.tr("on other drives", "em outros discos").to_owned());
    }
    let language = session.language();
    let drive = system::drive_label(&session.paths.system_drive);
    let (here, elsewhere) = (format::size(here, language), format::size(elsewhere, language));
    Some(match language {
        Language::English => format!("{here} on {drive}, {elsewhere} on other drives"),
        Language::Portuguese => format!("{here} em {drive}, {elsewhere} em outros discos"),
    })
}

fn unlock_button(locked: u64, session: &Session, cx: &Context<CleanView>) -> impl IntoElement {
    let size = format::size(locked, session.language());
    let label = format!("{} {size}", session.tr("Unlock", "Desbloquear"));
    let hint: SharedString = session
        .tr(
            "Reopens Novilune as administrator to reach system files",
            "Reabre o Novilune como administrador para alcançar arquivos do sistema",
        )
        .into();
    div().id("unlock-hint").tooltip(move |_, cx| ui::tooltip(hint.clone(), Vec::new(), cx)).child(
        Button::new("unlock", label, Tone::Secondary)
            .icon(Icon::Shield)
            .on_click(cx.listener(|this, _, _, cx| system::reopen_as_admin(&this.session, cx))),
    )
}

fn drive_bar(session: &Session) -> Option<impl IntoElement> {
    let space = session.space?;
    let language = session.language();
    let used = space.total.saturating_sub(space.free);
    let planned = match session.stage {
        Stage::Ready => session.selected_on_system_drive().min(used),
        _ => 0,
    };
    let gained = match session.stage {
        Stage::Done => space.free.saturating_sub(session.free_before),
        _ => 0,
    };
    let labels = div()
        .flex()
        .gap(px(8.0))
        .font_features(ui::tabular())
        .child(
            div()
                .text_color(theme::TEXT_SECONDARY)
                .child(system::drive_label(&session.paths.system_drive)),
        )
        .child(div().flex_1().child(format!(
            "{} {}",
            format::size(space.free, language),
            session.tr("free", "livres")
        )))
        // Less than this is other programs at work.
        .when(gained >= 1024 * 1024, |this| {
            let gained = format::size(gained, language);
            this.child(div().text_color(theme::MOONLIGHT).child(format!("+{gained}")))
        })
        .when(planned > 0, |this| {
            let after = format::size(space.free + planned, language);
            this.child(
                div()
                    .text_color(theme::TEXT_SECONDARY)
                    .child(format!("{after} {}", session.tr("after", "depois"))),
            )
        });
    let segment = |id: &'static str, bytes: u64, ink: Rgba| {
        div().h_full().flex_none().bg(ink).with_spring(
            id,
            SpringAnimation::new(theme::FLOW).to(share(bytes, space.total)),
            |this, width| this.w(relative(width.max(0.0))),
        )
    };
    let bar = div()
        .h(px(6.0))
        .w_full()
        .flex()
        .gap(px(2.0))
        .rounded_full()
        .overflow_hidden()
        .bg(theme::veil(0.06))
        .child(segment("used", used - planned, theme::CONTROL_EDGE))
        .child(segment("planned", planned + gained, theme::MOONLIGHT));
    Some(div().w_full().flex().flex_col().gap(px(8.0)).child(labels).child(bar))
}

impl Render for CleanView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let session = self.session.read(cx);
        let count = self.lines(session).len();
        let body = if count == 0 && session.stage == Stage::Ready {
            ui::empty_state(
                session.tr("Nothing to clean", "Nada para limpar"),
                session.tr(
                    "No temporary or regenerable files were found on this computer.",
                    "Nenhum arquivo temporário ou regenerável foi encontrado neste computador.",
                ),
            )
            .into_any_element()
        } else {
            let label = session.tr("What was found", "O que foi encontrado");
            self.list(count, label, cx).into_any_element()
        };
        div().size_full().flex().child(self.hero(window, cx)).child(
            div()
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .flex_col()
                .pr(px(12.0))
                .child(self.toolbar(cx))
                .child(body),
        )
    }
}
