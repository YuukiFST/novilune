//! Window frame: title bar, sidebar, the current page and the confirmation.

use gpui::{
    Animation, AnimationExt, AnyElement, App, Context, Entity, FocusHandle, KeyBinding,
    SharedString, SpringAnimation, Window, WindowControlArea, accesskit::Role, actions, div,
    ease_out_quint, prelude::*, px,
};
use novilune_core::model::Group;
use novilune_core::paths::SystemPaths;

use crate::clean_view::CleanView;
use crate::confirm::Confirm;
use crate::disk_view::DiskView;
use crate::figures;
use crate::history_view::HistoryView;
use crate::icons::{Icon, icon};
use crate::projects_view::ProjectsView;
use crate::session::Session;
use crate::settings_view::SettingsView;
use crate::sky_view::SkyView;
use crate::{marks, theme, ui};

actions!(
    novilune,
    [
        FocusNext,
        FocusPrevious,
        Rescan,
        Dismiss,
        CleanSelection,
        OpenClean,
        OpenProjects,
        OpenDisk,
        OpenHistory,
        OpenSettings
    ]
);
actions!(list, [CursorUp, CursorDown, Collapse, Expand, ToggleRow]);

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("tab", FocusNext, None),
        KeyBinding::new("shift-tab", FocusPrevious, None),
        KeyBinding::new("ctrl-r", Rescan, None),
        KeyBinding::new("f5", Rescan, None),
        KeyBinding::new("escape", Dismiss, None),
        KeyBinding::new("ctrl-enter", CleanSelection, None),
        KeyBinding::new("ctrl-1", OpenClean, None),
        KeyBinding::new("ctrl-2", OpenProjects, None),
        KeyBinding::new("ctrl-3", OpenDisk, None),
        KeyBinding::new("ctrl-4", OpenHistory, None),
        KeyBinding::new("ctrl-5", OpenSettings, None),
        KeyBinding::new("up", CursorUp, Some("List")),
        KeyBinding::new("down", CursorDown, Some("List")),
        KeyBinding::new("left", Collapse, Some("List")),
        KeyBinding::new("right", Expand, Some("List")),
        KeyBinding::new("space", ToggleRow, Some("List")),
    ]);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Page {
    Clean,
    Projects,
    Disk,
    History,
    Settings,
}

const NAV_ROW: f32 = 34.0;

const PAGES: [(Page, Option<Icon>); 5] = [
    (Page::Clean, None),
    (Page::Projects, Some(Icon::Folder)),
    (Page::Disk, Some(Icon::Drives)),
    (Page::History, Some(Icon::History)),
    (Page::Settings, Some(Icon::Gear)),
];

impl Page {
    fn title(self, session: &Session) -> &'static str {
        match self {
            Page::Clean => session.tr("Clean", "Limpeza"),
            Page::Projects => session.tr("Projects", "Projetos"),
            Page::Disk => session.tr("Disk", "Disco"),
            Page::History => session.tr("History", "Histórico"),
            Page::Settings => session.tr("Settings", "Ajustes"),
        }
    }
}

pub struct Shell {
    page: Page,
    /// Counts the pages opened with the pointer; those slide in, a shortcut
    /// switches at once.
    entrance: usize,
    sky: Entity<SkyView>,
    focus: FocusHandle,
    session: Entity<Session>,
    clean: Entity<CleanView>,
    projects: Entity<ProjectsView>,
    disk: Entity<DiskView>,
    history: Entity<HistoryView>,
    settings: Entity<SettingsView>,
    /// Asked before anything permanent goes.
    confirm: Option<Entity<Confirm>>,
}

/// A page wants to clean its selection.
pub struct CleanRequested(pub Option<Group>);

impl Shell {
    pub fn new(paths: SystemPaths, window: &mut Window, cx: &mut Context<Self>) -> Self {
        marks::mark("window");
        window.on_next_frame(|_, _| marks::mark("first_frame"));
        let session = cx.new(|cx| Session::new(paths, cx));
        cx.observe(&session, |_, _, cx| cx.notify()).detach();
        let sky = cx.new(|_| SkyView::new());
        let clean = cx.new(|cx| CleanView::new(session.clone(), sky.clone(), cx));
        let projects = cx.new(|cx| ProjectsView::new(session.clone(), cx));
        cx.subscribe_in(&clean, window, |this, _, event: &CleanRequested, window, cx| {
            this.request_clean(event.0, window, cx);
        })
        .detach();
        cx.subscribe_in(&projects, window, |this, _, event: &CleanRequested, window, cx| {
            this.request_clean(event.0, window, cx);
        })
        .detach();

        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        Self {
            page: Page::Clean,
            entrance: 0,
            sky,
            focus,
            clean,
            projects,
            disk: cx.new(|cx| DiskView::new(session.clone(), cx)),
            history: cx.new(|cx| HistoryView::new(session.clone(), cx)),
            settings: cx.new(|cx| SettingsView::new(session.clone(), cx)),
            session,
            confirm: None,
        }
    }

    fn open(&mut self, page: Page, cx: &mut Context<Self>) {
        if self.confirm.is_some() {
            return;
        }
        self.page = page;
        if page == Page::Disk {
            self.disk.update(cx, |disk, cx| disk.opened(cx));
        }
        cx.notify();
    }

    fn request_clean(&mut self, group: Option<Group>, window: &mut Window, cx: &mut Context<Self>) {
        if self.session.read(cx).permanent_picks(group).is_empty() {
            self.start_clean(group, cx);
            return;
        }
        let confirm = cx.new(|cx| Confirm::new(self.session.clone(), group, window, cx));
        cx.subscribe_in(&confirm, window, move |this, _, event, window, cx| {
            this.dismiss_confirm(window, cx);
            if *event == crate::confirm::Answer::Delete {
                this.start_clean(group, cx);
            }
            cx.notify();
        })
        .detach();
        self.confirm = Some(confirm);
        self.page = Page::Clean;
        self.sky.update(cx, |sky, cx| sky.set_blood_moon(true, cx));
        cx.notify();
    }

    fn dismiss_confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.confirm = None;
        self.sky.update(cx, |sky, cx| sky.set_blood_moon(false, cx));
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// Progress lives on the clean page, whichever page asked for it.
    fn start_clean(&mut self, group: Option<Group>, cx: &mut Context<Self>) {
        self.page = Page::Clean;
        self.session.update(cx, |session, cx| session.clean(group, cx));
    }

    fn title_bar(&self, window: &Window, cx: &Context<Self>) -> impl IntoElement {
        let session = self.session.read(cx);
        // Glyphs of the font Windows itself draws its caption buttons with.
        let maximize = if window.is_maximized() { "\u{E923}" } else { "\u{E922}" };
        let controls = [
            ("minimize", "\u{E921}", WindowControlArea::Min, session.tr("Minimize", "Minimizar")),
            ("maximize", maximize, WindowControlArea::Max, session.tr("Maximize", "Maximizar")),
            ("close", "\u{E8BB}", WindowControlArea::Close, session.tr("Close", "Fechar")),
        ];
        div()
            .h(theme::TITLEBAR_HEIGHT)
            .w_full()
            .flex_none()
            .flex()
            .items_center()
            .child(
                div()
                    .id("drag")
                    .window_control_area(WindowControlArea::Drag)
                    .flex_1()
                    .h_full()
                    .pl(px(20.0))
                    .flex()
                    .items_center()
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .child("Novilune"),
            )
            .children(controls.map(|(id, glyph, area, label)| {
                let close = area == WindowControlArea::Close;
                div()
                    .id(id)
                    .role(Role::Button)
                    .aria_label(label)
                    .window_control_area(area)
                    .w(px(46.0))
                    .h_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .font_family("Segoe MDL2 Assets")
                    .text_size(px(10.0))
                    .text_color(theme::TEXT_SECONDARY)
                    .hover(move |style| match close {
                        true => style.bg(gpui::rgb(0xC42B1C)).text_color(gpui::white()),
                        false => style.bg(theme::veil(0.08)).text_color(theme::TEXT),
                    })
                    .child(glyph)
            }))
    }

    fn sidebar(&self, cx: &Context<Self>) -> impl IntoElement {
        let session = self.session.read(cx);
        let current = PAGES.iter().position(|(page, _)| *page == self.page).unwrap_or(0);
        let pill = div()
            .absolute()
            .left(px(10.0))
            .right(px(10.0))
            .h(px(NAV_ROW))
            .rounded(theme::RADIUS_CONTROL)
            .bg(theme::veil(0.08))
            .with_spring(
                "pill",
                SpringAnimation::new(theme::SNAP).to(current as f32),
                |this, row| this.top(px(8.0 + row * NAV_ROW)),
            );
        let lit = if session.spotless() { 0.0 } else { session.lit_share() };
        div()
            .id("pages")
            .w(theme::SIDEBAR_WIDTH)
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .px(px(10.0))
            .pt(px(8.0))
            .relative()
            .role(Role::Navigation)
            .child(pill)
            .children(PAGES.into_iter().enumerate().map(|(index, (page, glyph))| {
                let current = page == self.page;
                let label: SharedString = page.title(session).into();
                let ink = if current { theme::TEXT } else { theme::TEXT_SECONDARY };
                div()
                    .id(("page", index))
                    .role(Role::Link)
                    .aria_label(label.clone())
                    .aria_selected(current)
                    .aria_keyshortcuts(format!("Control+{}", index + 1))
                    .tab_index(0)
                    .h(px(NAV_ROW))
                    .px(px(10.0))
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .rounded(theme::RADIUS_CONTROL)
                    .cursor_pointer()
                    .text_color(ink)
                    .when(!current, |this| this.hover(|style| style.bg(theme::veil(0.04))))
                    .focus_visible(ui::focus_ring)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if this.page != page && !window.last_input_was_keyboard() {
                            this.entrance += 1;
                        }
                        this.open(page, cx);
                    }))
                    .child(match glyph {
                        Some(glyph) => icon(glyph, px(17.0)).text_color(ink).into_any_element(),
                        // The moon of the clean page, small, on every page.
                        None => div()
                            .p(px(1.0))
                            .child(figures::phase_glyph(lit, 15.0))
                            .into_any_element(),
                    })
                    .child(label)
            }))
    }

    fn page(&self) -> AnyElement {
        let page = match self.page {
            Page::Clean => self.clean.clone().into_any_element(),
            Page::Projects => self.projects.clone().into_any_element(),
            Page::Disk => self.disk.clone().into_any_element(),
            Page::History => self.history.clone().into_any_element(),
            Page::Settings => self.settings.clone().into_any_element(),
        };
        let stage = div().flex_1().min_w_0().h_full().flex().relative().child(page);
        if self.entrance == 0 {
            return stage.into_any_element();
        }
        let arrival = Animation::new(theme::ARRIVAL).with_easing(ease_out_quint());
        stage
            .with_animation(("page-in", self.entrance), arrival, |this, shown| {
                this.opacity(shown).top(px(12.0 * (1.0 - shown)))
            })
            .into_any_element()
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let notice = self.session.read(cx).notice.clone();
        div()
            .id("novilune")
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &FocusNext, window, cx| match &this.confirm {
                Some(confirm) => confirm.update(cx, |confirm, cx| confirm.swap_focus(window, cx)),
                None => window.focus_next(cx),
            }))
            .on_action(cx.listener(|this, _: &FocusPrevious, window, cx| match &this.confirm {
                Some(confirm) => confirm.update(cx, |confirm, cx| confirm.swap_focus(window, cx)),
                None => window.focus_prev(cx),
            }))
            .on_action(cx.listener(|this, _: &Rescan, _, cx| {
                this.session.update(cx, |session, cx| session.scan(cx));
            }))
            .on_action(cx.listener(|this, _: &CleanSelection, window, cx| {
                let selected = this.session.read(cx).totals(None).selected_items;
                if this.confirm.is_none() && selected > 0 {
                    this.request_clean(None, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &Dismiss, window, cx| {
                if this.confirm.is_some() {
                    this.dismiss_confirm(window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &OpenClean, _, cx| this.open(Page::Clean, cx)))
            .on_action(cx.listener(|this, _: &OpenProjects, _, cx| this.open(Page::Projects, cx)))
            .on_action(cx.listener(|this, _: &OpenDisk, _, cx| this.open(Page::Disk, cx)))
            .on_action(cx.listener(|this, _: &OpenHistory, _, cx| this.open(Page::History, cx)))
            .on_action(cx.listener(|this, _: &OpenSettings, _, cx| this.open(Page::Settings, cx)))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(theme::BACKGROUND)
            .font_family(theme::FONT)
            .text_size(theme::TEXT_BODY)
            .line_height(px(18.0))
            .text_color(theme::TEXT)
            .when(self.page == Page::Clean, |this| this.child(self.sky.clone()))
            .child(self.title_bar(window, cx))
            .child(div().flex_1().min_h_0().flex().child(self.sidebar(cx)).child(self.page()))
            .when_some(notice, |this, notice| {
                let close = self.session.read(cx).tr("Close", "Fechar");
                let detail = SharedString::from(notice.detail);
                this.child(
                    div()
                        .id("notice")
                        .role(Role::Alert)
                        .tooltip(move |_, cx| ui::tooltip(detail.clone(), Vec::new(), cx))
                        .pl(px(20.0))
                        .pr(px(12.0))
                        .py(px(4.0))
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .bg(theme::SURFACE)
                        .child(icon(Icon::Warning, px(16.0)).text_color(theme::DANGER))
                        .child(div().flex_1().min_w_0().truncate().child(notice.text))
                        .child(
                            ui::icon_button("close-notice", Icon::Close, close.into()).on_click(
                                cx.listener(|this, _, _, cx| {
                                    this.session.update(cx, |session, cx| {
                                        session.notice = None;
                                        cx.notify();
                                    });
                                }),
                            ),
                        ),
                )
            })
            .children(self.confirm.clone())
    }
}
