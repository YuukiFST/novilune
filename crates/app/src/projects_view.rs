//! Build output found inside projects, by project.

use std::ops::Range;

use gpui::{
    AnyElement, Context, Entity, EventEmitter, FocusHandle, ScrollStrategy, SharedString,
    UniformListScrollHandle, Window, accesskit::Role, div, prelude::*, px, uniform_list,
};
use novilune_core::format;
use novilune_core::model::{Artifact, Blocker, Group, Language};

use crate::figures;
use crate::found_line::{Place, light, row_mark, toggled};
use crate::icons::{Icon, icon};
use crate::row::RowState;
use crate::scrollbar::Scrollbar;
use crate::session::{Session, Stage};
use crate::shell::{CleanRequested, CursorDown, CursorUp, ToggleRow};
use crate::ui::{self, Button, Segment, Tone};
use crate::{system, theme};

const ECOSYSTEM_LANE: f32 = 84.0;
const IDLE_LANE: f32 = 112.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sort {
    Name,
    Idle,
    Size,
}

pub struct ProjectsView {
    session: Entity<Session>,
    ecosystem: Option<&'static str>,
    sort: Sort,
    scroll: UniformListScrollHandle,
    list_focus: FocusHandle,
    cursor: usize,
}

impl EventEmitter<CleanRequested> for ProjectsView {}

impl ProjectsView {
    pub fn new(session: Entity<Session>, cx: &mut Context<Self>) -> Self {
        cx.observe(&session, |this, session, cx| {
            let gone = |name| session.read(cx).ecosystems().iter().all(|(other, _)| *other != name);
            if this.ecosystem.is_some_and(gone) {
                this.ecosystem = None;
            }
            cx.notify();
        })
        .detach();
        Self {
            session,
            ecosystem: None,
            sort: Sort::Size,
            scroll: UniformListScrollHandle::new(),
            list_focus: cx.focus_handle().tab_index(0).tab_stop(true),
            cursor: 0,
        }
    }

    fn visible(&self, session: &Session) -> Vec<usize> {
        let mut rows: Vec<(usize, &Artifact)> = session
            .rows
            .iter()
            .enumerate()
            .filter_map(|(index, row)| Some((index, row.item.artifact.as_ref()?)))
            .filter(|(_, artifact)| self.ecosystem.is_none_or(|name| name == artifact.ecosystem))
            .collect();
        match self.sort {
            // The session keeps the largest first.
            Sort::Size => {}
            Sort::Name => {
                rows.sort_by_cached_key(|(_, artifact)| project_name(artifact).to_lowercase());
            }
            Sort::Idle => rows.sort_by_key(|(_, artifact)| std::cmp::Reverse(artifact.idle_days)),
        }
        rows.into_iter().map(|(index, _)| index).collect()
    }

    fn move_cursor(&mut self, step: isize, cx: &mut Context<Self>) {
        let count = self.visible(self.session.read(cx)).len();
        if count == 0 {
            return;
        }
        self.cursor = self.cursor.saturating_add_signed(step).min(count - 1);
        self.scroll.scroll_to_item(self.cursor, ScrollStrategy::Center);
        cx.notify();
    }

    fn toggle_at_cursor(&mut self, cx: &mut Context<Self>) {
        let index = self.visible(self.session.read(cx)).get(self.cursor).copied();
        if let Some(index) = index {
            self.session.update(cx, |session, cx| session.toggle(index, cx));
        }
    }

    fn header(&self, cx: &Context<Self>) -> impl IntoElement {
        let session = self.session.read(cx);
        let totals = session.totals(Some(Group::Projects));
        let selected = format::size(totals.selected, session.language());
        let found = format::size(totals.found, session.language());
        let detail = match session.language() {
            Language::English => format!("{selected} selected of {found} in build output"),
            Language::Portuguese => {
                format!("{selected} selecionados de {found} em builds e pacotes")
            }
        };
        let ready = session.stage == Stage::Ready && totals.selected_items > 0;
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(16.0))
            .child(ui::page_title(session.tr("Projects", "Projetos"), detail).flex_1())
            .child(
                Button::new("clean-projects", session.tr("Clean", "Limpar"), Tone::Primary)
                    .disabled(!ready)
                    .on_click(cx.listener(|_, _, _, cx| {
                        cx.emit(CleanRequested(Some(Group::Projects)));
                    })),
            )
    }

    fn filters(&self, cx: &Context<Self>) -> impl IntoElement {
        let session = self.session.read(cx);
        let ecosystems = session.ecosystems();
        let all = ecosystems.iter().map(|(_, count)| count).sum();
        let everything =
            Segment { value: None, label: session.tr("All", "Todos").into(), count: Some(all) };
        let options = std::iter::once(everything)
            .chain(ecosystems.into_iter().take(6).map(|(name, count)| Segment {
                value: Some(name),
                label: name.into(),
                count: Some(count),
            }))
            .collect();
        let this = cx.entity();
        div().flex().child(ui::segments(
            "ecosystem",
            options,
            self.ecosystem,
            move |name, _, cx| {
                this.update(cx, |this, cx| {
                    this.ecosystem = name;
                    this.cursor = 0;
                    cx.notify();
                });
            },
        ))
    }

    fn column(
        &self,
        sort: Sort,
        label: &'static str,
        cx: &Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let active = self.sort == sort;
        div()
            .id(("sort", sort as usize))
            .role(Role::ColumnHeader)
            .tab_index(0)
            .flex()
            .items_center()
            .gap(px(4.0))
            .cursor_pointer()
            .rounded(px(4.0))
            .text_color(if active { theme::TEXT } else { theme::TEXT_MUTED })
            .hover(|style| style.text_color(theme::TEXT))
            .focus_visible(ui::focus_ring)
            .on_click(cx.listener(move |this, _, _, cx| {
                this.sort = sort;
                cx.notify();
            }))
            .child(label)
            .when(active, |this| {
                let turn = if sort == Sort::Name { 0.75 } else { 0.25 };
                this.child(
                    icon(Icon::CaretRight, px(10.0))
                        .text_color(theme::TEXT)
                        .with_transformation(gpui::Transformation::rotate(gpui::percentage(turn))),
                )
            })
    }

    fn columns(&self, cx: &Context<Self>) -> impl IntoElement {
        let session = self.session.read(cx);
        let idle = self.column(Sort::Idle, session.tr("Last touched", "Última edição"), cx);
        let size = self.column(Sort::Size, session.tr("Size", "Tamanho"), cx);
        div()
            .h(px(30.0))
            .flex_none()
            .px(px(12.0))
            .flex()
            .items_center()
            .gap(px(12.0))
            .text_size(theme::TEXT_SMALL)
            .child(ui::lane(px(16.0)))
            .child(div().flex_1().flex().child(self.column(
                Sort::Name,
                session.tr("Project", "Projeto"),
                cx,
            )))
            .child(
                ui::lane(px(ECOSYSTEM_LANE))
                    .text_color(theme::TEXT_MUTED)
                    .child(session.tr("Type", "Tipo")),
            )
            .child(ui::lane(px(IDLE_LANE)).flex().justify_end().child(idle))
            .child(ui::lane(px(76.0)).flex().justify_end().child(size))
    }

    fn render_rows(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let visible = self.visible(self.session.read(cx));
        let keyboard = self.list_focus.is_focused(window) && window.last_input_was_keyboard();
        let first = range.start;
        range
            .filter_map(|position| Some((position, *visible.get(position)?)))
            .map(|(position, index)| {
                let place = Place {
                    arrival: position - first,
                    focused: keyboard && position == self.cursor,
                };
                self.project_row(place, index, cx)
            })
            .collect()
    }

    fn project_row(&self, place: Place, index: usize, cx: &Context<Self>) -> AnyElement {
        let session = self.session.read(cx);
        let row = &session.rows[index];
        let Some(artifact) = &row.item.artifact else { return div().into_any_element() };
        let path = artifact.project.clone();
        let name: SharedString = project_name(artifact).into();
        let blocked = match &row.item.blocker {
            Some(Blocker::Running(process)) => Some(match session.language() {
                Language::English => format!("Close {process} to clean this"),
                Language::Portuguese => format!("Feche {process} para limpar isto"),
            }),
            _ => None,
        };
        let detail = blocked.unwrap_or_else(|| ui::shorten_path(&path.display().to_string(), 72));
        let done = matches!(row.state, RowState::Cleaned(_));
        let idle = match (&row.state, artifact.idle_days) {
            (RowState::Cleaned(_), _) => session.tr("clean", "limpo").to_string(),
            (_, Some(days)) => days_ago(days, session.language()),
            (_, None) => "—".to_string(),
        };
        let hover_group = SharedString::from(format!("project-{index}"));
        let label: SharedString = session.tr("Show in Explorer", "Mostrar no Explorer").into();
        let reveal = ui::icon_button("reveal", Icon::FolderOpen, label).tab_stop(false).on_click(
            cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                system::show_in_explorer(&this.session, &path, cx);
            }),
        );
        let words = div()
            .flex_1()
            .min_w_0()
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
                    .child(detail),
            );

        let line = div()
            .id(("project", index))
            .relative()
            .group(hover_group.clone())
            .role(Role::CheckBox)
            .aria_label(name)
            .aria_toggled(toggled(row))
            .h(theme::ROW_HEIGHT)
            .w_full()
            .px(px(12.0))
            .flex()
            .items_center()
            .gap(px(12.0))
            .rounded(theme::RADIUS_CONTROL)
            .cursor_pointer()
            .hover(|style| style.bg(theme::veil(0.045)))
            .when(place.focused, |this| this.border_1().border_color(theme::MOONLIGHT).px(px(11.0)))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.session.update(cx, |session, cx| session.toggle(index, cx));
            }))
            .child(light(row, session))
            .child(row_mark(row))
            .child(words)
            .child(
                div().invisible().group_hover(hover_group, |style| style.visible()).child(reveal),
            )
            .child(
                ui::lane(px(ECOSYSTEM_LANE))
                    .text_color(theme::TEXT_SECONDARY)
                    .child(artifact.ecosystem),
            )
            .child(
                ui::lane(px(IDLE_LANE))
                    .text_right()
                    .font_features(ui::tabular())
                    .text_color(theme::TEXT_SECONDARY)
                    .child(idle),
            )
            .child(ui::size_cell(
                row.bytes(),
                session.language(),
                if done { theme::TEXT_MUTED } else { theme::TEXT },
            ));
        figures::arrive(line, place.arrival, session.listed_at.elapsed())
    }
}

fn project_name(artifact: &Artifact) -> String {
    let name = artifact.project.file_name().map(|name| name.to_string_lossy().into_owned());
    name.unwrap_or_else(|| artifact.project.display().to_string())
}

pub fn days_ago(days: u32, language: Language) -> String {
    let (count, en, pt) = match days {
        0 => return language_pick(language, "today", "hoje").to_string(),
        1 => return language_pick(language, "yesterday", "ontem").to_string(),
        2..=59 => (days, "days ago", "dias"),
        60..=729 => (days / 30, "months ago", "meses"),
        _ => (days / 365, "years ago", "anos"),
    };
    match language {
        Language::English => format!("{count} {en}"),
        Language::Portuguese => format!("há {count} {pt}"),
    }
}

fn language_pick<'a>(language: Language, en: &'a str, pt: &'a str) -> &'a str {
    match language {
        Language::English => en,
        Language::Portuguese => pt,
    }
}

impl Render for ProjectsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let session = self.session.read(cx);
        let count = self.visible(session).len();
        let scanning = session.stage == Stage::Scanning;
        let page = div()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(14.0))
            .pt(px(8.0))
            .pl(theme::GUTTER)
            .pr(px(24.0))
            .child(self.header(cx));
        if count == 0 {
            let title = match scanning {
                true => session.tr("Looking through your folders…", "Procurando nas suas pastas…"),
                false => session.tr("No projects found", "Nenhum projeto encontrado"),
            };
            let detail = match scanning {
                true => "",
                false => session.tr(
                    "Add the folder where you keep your code in Settings.",
                    "Adicione em Ajustes a pasta onde você guarda seu código.",
                ),
            };
            return page.child(ui::empty_state(title, detail));
        }
        let label = session.tr("Projects", "Projetos");
        page.child(self.filters(cx)).child(
            div().flex_1().min_h_0().flex().flex_col().mx(px(-12.0)).child(self.columns(cx)).child(
                div()
                    .id("projects")
                    .key_context("List")
                    .role(Role::List)
                    .aria_label(label)
                    .track_focus(&self.list_focus)
                    .on_action(cx.listener(|this, _: &CursorUp, _, cx| this.move_cursor(-1, cx)))
                    .on_action(cx.listener(|this, _: &CursorDown, _, cx| this.move_cursor(1, cx)))
                    .on_action(cx.listener(|this, _: &ToggleRow, _, cx| this.toggle_at_cursor(cx)))
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        uniform_list("project-rows", count, cx.processor(Self::render_rows))
                            .track_scroll(&self.scroll)
                            .size_full(),
                    )
                    .child(
                        Scrollbar::new("projects-bar", &self.scroll.0.borrow().base_handle)
                            .outset(px(12.0)),
                    ),
            ),
        )
    }
}
