//! Preferences. Every change applies and saves at once.

use gpui::{
    Context, Div, Entity, PathPromptOptions, ScrollHandle, SharedString, Window, div, prelude::*,
    px,
};
use novilune_core::accessibility::Motion;
use novilune_core::model::Language;

use crate::icons::Icon;
use crate::scrollbar::Scrollbar;
use crate::session::Session;
use crate::theme;
use crate::ui::{self, Button, Segment, Tone};

const REPOSITORY: &str = "https://github.com/YuukiFST/novilune";

pub struct SettingsView {
    session: Entity<Session>,
    scroll: ScrollHandle,
}

impl SettingsView {
    pub fn new(session: Entity<Session>, cx: &mut Context<Self>) -> Self {
        cx.observe(&session, |_, _, cx| cx.notify()).detach();
        Self { session, scroll: ScrollHandle::new() }
    }

    fn add_folder(&mut self, cx: &mut Context<Self>) {
        let answer = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: true,
            prompt: None,
        });
        let session = self.session.clone();
        cx.spawn(async move |_, cx| {
            let Ok(Ok(Some(folders))) = answer.await else { return };
            session.update(cx, |session, cx| {
                session.update_settings(true, cx, |settings| {
                    for folder in folders {
                        if !settings.project_roots.contains(&folder) {
                            settings.project_roots.push(folder);
                        }
                    }
                });
            });
        })
        .detach();
    }

    fn folders(&self, cx: &Context<Self>) -> Div {
        let session = self.session.read(cx);
        let remove: SharedString = session.tr("Remove", "Remover").into();
        let rows = session.settings.project_roots.iter().enumerate().map(|(index, folder)| {
            div()
                .flex()
                .items_center()
                .justify_end()
                .gap(px(4.0))
                .child(
                    div()
                        .text_color(theme::TEXT_SECONDARY)
                        .child(ui::shorten_path(&folder.display().to_string(), 44)),
                )
                .child(ui::icon_button(("remove", index), Icon::Close, remove.clone()).on_click(
                    cx.listener(move |this, _, _, cx| {
                        this.session.update(cx, |session, cx| {
                            session.update_settings(true, cx, |settings| {
                                settings.project_roots.remove(index);
                            });
                        });
                    }),
                ))
        });
        let label = session.tr("Add folder", "Adicionar pasta");
        div().flex().flex_col().items_end().gap(px(4.0)).children(rows).child(
            Button::new("add-folder", label, Tone::Secondary)
                .icon(Icon::Plus)
                .on_click(cx.listener(|this, _, _, cx| this.add_folder(cx))),
        )
    }
}

fn setting(name: &'static str, about: &'static str, control: impl IntoElement) -> Div {
    div()
        .py(px(14.0))
        .flex()
        .items_center()
        .gap(px(24.0))
        .border_t_1()
        .border_color(theme::HAIRLINE)
        .child(div().flex_1().min_w_0().child(name).when(!about.is_empty(), |this| {
            this.child(div().text_color(theme::TEXT_SECONDARY).child(about))
        }))
        .child(control)
}

fn choices<T>(values: impl IntoIterator<Item = (T, String)>) -> Vec<Segment<T>> {
    let option = |(value, label): (T, String)| Segment { value, label: label.into(), count: None };
    values.into_iter().map(option).collect()
}

impl Render for SettingsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let session = self.session.read(cx);
        let settings = &session.settings;
        let days = session.tr("days", "dias");

        let entity = self.session.clone();
        let language = ui::segments(
            "language",
            choices([
                (Language::English, "English".to_string()),
                (Language::Portuguese, "Português".to_string()),
            ]),
            settings.language,
            move |language, _, cx| {
                entity.update(cx, |session, cx| {
                    session.update_settings(false, cx, |settings| settings.language = language);
                });
            },
        );
        let entity = self.session.clone();
        let motion = ui::segments(
            "motion",
            choices([
                (Motion::System, session.tr("Same as Windows", "Igual ao Windows").to_string()),
                (Motion::Full, session.tr("On", "Ligadas").to_string()),
                (Motion::Reduced, session.tr("Off", "Desligadas").to_string()),
            ]),
            settings.motion,
            move |motion, _, cx| {
                cx.set_reduce_motion(motion.is_reduced());
                entity.update(cx, |session, cx| {
                    session.update_settings(false, cx, |s| s.motion = motion);
                });
            },
        );
        let entity = self.session.clone();
        let temp_age = ui::segments(
            "temp-age",
            choices([
                (0, session.tr("Any age", "Qualquer idade").to_string()),
                (24, session.tr("1 day", "1 dia").to_string()),
                (72, format!("3 {days}")),
                (168, format!("7 {days}")),
            ]),
            settings.temp_min_age_hours,
            move |hours, _, cx| {
                entity.update(cx, |session, cx| {
                    session.update_settings(true, cx, |s| s.temp_min_age_hours = hours);
                });
            },
        );
        let entity = self.session.clone();
        let idle_age = ui::segments(
            "idle-age",
            choices([7, 14, 30, 90].map(|count| (count, format!("{count} {days}")))),
            settings.project_idle_days,
            move |days, _, cx| {
                entity.update(cx, |session, cx| {
                    session.update_settings(true, cx, |s| s.project_idle_days = days);
                });
            },
        );

        let version = format!("Novilune {}", env!("CARGO_PKG_VERSION"));
        let source = Button::new(
            "source",
            session.tr("Source code on GitHub", "Código-fonte no GitHub"),
            Tone::Secondary,
        )
        .on_click(|_, _, cx| cx.open_url(REPOSITORY));

        let page =
            div().id("settings").size_full().overflow_y_scroll().track_scroll(&self.scroll).child(
                div()
                    .max_w(px(780.0))
                    .pt(px(8.0))
                    .px(theme::GUTTER)
                    .pb(theme::GUTTER)
                    .child(ui::page_title(session.tr("Settings", "Ajustes"), version).pb(px(14.0)))
                    .child(setting(session.tr("Language", "Idioma"), "", language))
                    .child(setting(session.tr("Animations", "Animações"), "", motion))
                    .child(setting(
                        session.tr("Temporary files", "Arquivos temporários"),
                        session.tr(
                            "Only remove what has not changed for this long",
                            "Só remove o que não muda há este tempo",
                        ),
                        temp_age,
                    ))
                    .child(setting(
                        session.tr("Idle projects", "Projetos parados"),
                        session.tr(
                            "Select build output of projects untouched for this long",
                            "Seleciona builds de projetos sem edição há este tempo",
                        ),
                        idle_age,
                    ))
                    .child(setting(
                        session.tr("Project folders", "Pastas de projetos"),
                        session.tr(
                            "Searched besides the usual ones, like Documents and source",
                            "Procuradas além das comuns, como Documentos e source",
                        ),
                        self.folders(cx),
                    ))
                    .child(
                        div()
                            .border_t_1()
                            .border_color(theme::HAIRLINE)
                            .pt(px(14.0))
                            .flex()
                            .child(source),
                    ),
            );
        div().relative().size_full().child(page).child(Scrollbar::new("settings-bar", &self.scroll))
    }
}
