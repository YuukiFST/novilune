//! Where the space of a drive went: a treemap to walk into, and advice on what
//! Novilune never does by itself.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use gpui::{
    Animation, AnimationExt, ClipboardItem, Context, Entity, ScrollHandle, SharedString,
    SpringAnimation, Window, accesskit::Role, div, ease_out_quint, prelude::*, px,
};
use novilune_core::disk::{self, Node, Space, Tip};
use novilune_core::format;
use novilune_core::model::{Cancel, Language};

use crate::figures;
use crate::icons::{Icon, icon};
use crate::scrollbar::Scrollbar;
use crate::session::{Session, share};
use crate::tiles::{Flight, MAX_TILES, TILE_GAP, Zoom, contents, moonlit, place};
use crate::treemap::{Tile, squarify};
use crate::ui::{self, Button, Segment, Tone};
use crate::{system, theme};

const TIPS_WIDTH: f32 = 268.0;
/// Title, breadcrumb and paddings above and below the map.
const CHROME_HEIGHT: f32 = 120.0;

enum Map {
    Missing,
    Measuring { read: Arc<AtomicU64> },
    Ready(Node),
}

pub struct DiskView {
    session: Entity<Session>,
    drives: Vec<PathBuf>,
    drive: usize,
    space: Option<Space>,
    map: Map,
    /// Child positions from the root of the map to the folder on screen.
    trail: Vec<usize>,
    tips: Option<Vec<Tip>>,
    tips_scroll: ScrollHandle,
    copied: Option<usize>,
    cancel: Cancel,
    zoom: Option<Zoom>,
}

/// The child that holds nearly everything in `folder` and can be opened.
fn only_child(folder: &Node) -> Option<usize> {
    let first = folder.children.first()?;
    (share(first.bytes, folder.bytes) > 0.98 && !first.children.is_empty()).then_some(0)
}

impl DiskView {
    pub fn new(session: Entity<Session>, cx: &mut Context<Self>) -> Self {
        cx.observe(&session, |_, _, cx| cx.notify()).detach();
        let paths = &session.read(cx).paths;
        let drives = paths.drives.clone();
        let drive = drives.iter().position(|drive| *drive == paths.system_drive).unwrap_or(0);
        Self {
            drives,
            drive,
            session,
            space: None,
            map: Map::Missing,
            trail: Vec::new(),
            tips: None,
            tips_scroll: ScrollHandle::new(),
            copied: None,
            cancel: Cancel::default(),
            zoom: None,
        }
    }

    fn enter(&mut self, position: usize, door: Tile, cx: &mut Context<Self>) {
        self.trail.push(position);
        // A folder that holds little besides one other opens straight into it.
        while let Some(only) = self.current().and_then(|(node, _)| only_child(node)) {
            self.trail.push(only);
        }
        self.fly(Flight::Into(door), cx);
    }

    /// Goes into a folder; what has nothing to go into is shown in Explorer.
    fn open_tile(&mut self, position: usize, folder: bool, door: Tile, cx: &mut Context<Self>) {
        if folder {
            return self.enter(position, door, cx);
        }
        let name = self.current().and_then(|(node, _)| node.children.get(position));
        let path = name.map(|child| child.name.clone());
        if let Some(path) = self.current_path().zip(path).map(|(folder, name)| folder.join(name)) {
            system::show_in_explorer(&self.session, &path, cx);
        }
    }

    /// Back to a folder on the trail.
    fn leave_to(&mut self, depth: usize, cx: &mut Context<Self>) {
        let Some(&child) = self.trail.get(depth) else { return };
        self.trail.truncate(depth);
        self.fly(Flight::OutOf(child), cx);
    }

    fn fly(&mut self, path: Flight, cx: &mut Context<Self>) {
        let count = self.zoom.map_or(0, |zoom| zoom.count) + 1;
        self.zoom = Some(Zoom { path, count });
        cx.notify();
    }

    /// The first visit measures the drive; later ones keep the result.
    pub fn opened(&mut self, cx: &mut Context<Self>) {
        if matches!(self.map, Map::Missing) {
            self.measure(cx);
        }
        if self.tips.is_none() {
            self.tips = Some(Vec::new());
            let paths = self.session.read(cx).paths.clone();
            let tips = cx.background_executor().spawn(async move { disk::tips(&paths) });
            cx.spawn(async move |this, cx| {
                let tips = tips.await;
                this.update(cx, |this, cx| {
                    this.tips = Some(tips);
                    cx.notify();
                })
                .ok();
            })
            .detach();
        }
    }

    fn measure(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.drives.get(self.drive).cloned() else { return };
        self.cancel.cancel();
        self.cancel = Cancel::default();
        self.trail.clear();
        self.space = disk::space(&root).ok();
        let read = Arc::new(AtomicU64::new(0));
        self.map = Map::Measuring { read: read.clone() };

        let cancel = self.cancel.clone();
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let map = disk::map(&root, &cancel, &|bytes| read.store(bytes, Ordering::Relaxed));
            sender.send(map).ok();
        });
        let cancel = self.cancel.clone();
        cx.spawn(async move |this, cx| {
            let map = loop {
                cx.background_executor().timer(Duration::from_millis(50)).await;
                match receiver.try_recv() {
                    Ok(map) => break map,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => break None,
                    Err(std::sync::mpsc::TryRecvError::Empty) => {}
                }
                if cancel.is_cancelled() || this.update(cx, |_, cx| cx.notify()).is_err() {
                    return;
                }
            };
            this.update(cx, |this, cx| {
                if !cancel.is_cancelled() {
                    this.map = map.map_or(Map::Missing, Map::Ready);
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// The folder on screen and the names that lead to it.
    fn current(&self) -> Option<(&Node, Vec<&str>)> {
        let Map::Ready(root) = &self.map else { return None };
        let mut names = Vec::new();
        let mut node = root;
        for &position in &self.trail {
            node = node.children.get(position)?;
            names.push(node.name.as_str());
        }
        Some((node, names))
    }

    fn current_path(&self) -> Option<PathBuf> {
        let (_, names) = self.current()?;
        Some(names.iter().fold(self.drives.get(self.drive)?.clone(), |path, name| path.join(name)))
    }

    fn header(&self, cx: &Context<Self>) -> impl IntoElement {
        let session = self.session.read(cx);
        let language = session.language();
        let detail = self.space.map_or(String::new(), |space| {
            let (free, total) =
                (format::size(space.free, language), format::size(space.total, language));
            match language {
                Language::English => format!("{free} free of {total}"),
                Language::Portuguese => format!("{free} livres de {total}"),
            }
        });
        let options = self
            .drives
            .iter()
            .enumerate()
            .map(|(value, drive)| Segment {
                value,
                label: system::drive_label(drive).into(),
                count: None,
            })
            .collect();
        let this = cx.entity();
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.0))
            .child(ui::page_title(session.tr("Disk", "Disco"), detail).flex_1())
            .when(self.drives.len() > 1, |header| {
                header.child(ui::segments("drive", options, self.drive, move |drive, _, cx| {
                    this.update(cx, |this, cx| {
                        this.drive = drive;
                        this.measure(cx);
                    });
                }))
            })
            .child(
                ui::icon_button(
                    "remeasure",
                    Icon::Refresh,
                    session.tr("Measure again", "Medir de novo").into(),
                )
                .on_click(cx.listener(|this, _, _, cx| this.measure(cx))),
            )
    }

    fn breadcrumb(&self, cx: &Context<Self>) -> impl IntoElement {
        let session = self.session.read(cx);
        let drive = self.drives.get(self.drive).map_or(String::new(), |d| system::drive_label(d));
        let names = self.current().map_or(Vec::new(), |(_, names)| names);
        let last = names.len();
        let crumbs =
            std::iter::once(drive.as_str()).chain(names).enumerate().map(|(depth, name)| {
                let here = depth == last;
                let link = div()
                    .id(("crumb", depth))
                    .min_w_0()
                    .truncate()
                    .px(px(4.0))
                    .rounded(px(4.0))
                    .text_color(if here { theme::TEXT } else { theme::TEXT_SECONDARY })
                    .when(!here, |this| {
                        this.role(Role::Link)
                            .tab_index(0)
                            .cursor_pointer()
                            .hover(|style| style.text_color(theme::TEXT).bg(theme::veil(0.06)))
                            .focus_visible(ui::focus_ring)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.leave_to(depth, cx);
                            }))
                    })
                    .child(name.to_string());
                div()
                    .flex()
                    .items_center()
                    .min_w_0()
                    .when(depth > 0, |this| {
                        this.child(icon(Icon::CaretRight, px(10.0)).text_color(theme::TEXT_MUTED))
                    })
                    .child(link)
            });
        let size = self.current().map(|(node, _)| format::size(node.bytes, session.language()));
        let label = session.tr("Show in Explorer", "Mostrar no Explorer").into();
        div()
            .h(px(30.0))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(div().flex().flex_1().min_w_0().ml(px(-4.0)).children(crumbs))
            .children(size.map(|size| {
                div().font_features(ui::tabular()).text_color(theme::TEXT_SECONDARY).child(size)
            }))
            .child(ui::icon_button("reveal", Icon::FolderOpen, label).on_click(cx.listener(
                |this, _, _, cx| {
                    if let Some(path) = this.current_path() {
                        system::show_in_explorer(&this.session, &path, cx);
                    }
                },
            )))
    }

    fn treemap(&self, width: f32, height: f32, cx: &Context<Self>) -> impl IntoElement {
        let session = self.session.read(cx);
        let language = session.language();
        let Some((node, _)) = self.current() else {
            return self.waiting(session).into_any_element();
        };
        let shown = node.children.len().min(MAX_TILES);
        let folded: u64 = node.children[shown..].iter().map(|child| child.bytes).sum();
        let rest = node.other_bytes + folded;
        let mut weights: Vec<f32> =
            node.children[..shown].iter().map(|child| child.bytes as f32).collect();
        weights.push(rest as f32);
        let largest = weights.first().copied().unwrap_or(1.0).max(1.0);
        let tiles = squarify(&weights, width, height);
        let small_files: SharedString = session.tr("Smaller items", "Itens menores").into();

        let panes = tiles.iter().copied().enumerate().map(|(position, tile)| {
            let child = node.children[..shown].get(position);
            let name = child.map_or(small_files.clone(), |child| child.name.clone().into());
            let bytes = child.map_or(rest, |child| child.bytes);
            let folder = child.is_some_and(|child| !child.children.is_empty());
            let size = format::size(bytes, language);
            let hint = SharedString::from(match child.is_some() && !folder {
                true => format!(
                    "{name}, {size}. {}",
                    session.tr("Click to show in Explorer", "Clique para mostrar no Explorer")
                ),
                false => format!("{name}, {size}"),
            });
            // Larger tiles catch more light.
            let light = 0.055 + 0.125 * (bytes as f32 / largest).sqrt();
            let inside = child
                .filter(|_| tile.width > 90.0 && tile.height > 96.0)
                .map(|child| contents(child, tile.width - TILE_GAP, tile.height - TILE_GAP));
            let origin = Tile {
                x: tile.x / width,
                y: tile.y / height,
                width: tile.width / width,
                height: tile.height / height,
            };
            let labelled = tile.width > 64.0 && tile.height > 30.0;
            let pane = place(div().id(("tile", position)).absolute(), tile)
                .rounded(px(if tile.width.min(tile.height) > 24.0 { 6.0 } else { 2.0 }))
                .overflow_hidden()
                .bg(moonlit(light))
                .border_1()
                .border_color(theme::veil(0.05))
                .aria_label(hint.clone())
                .tooltip(move |_, cx| ui::tooltip(hint.clone(), Vec::new(), cx))
                .when(child.is_some(), |this| {
                    this.role(Role::Button)
                        .tab_index(0)
                        .cursor_pointer()
                        .hover(|style| {
                            style.bg(moonlit(light + 0.09)).border_color(theme::veil(0.22))
                        })
                        .focus_visible(|style| style.border_2().border_color(theme::MOONLIGHT))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.open_tile(position, folder, origin, cx);
                        }))
                })
                .children(inside)
                .when(labelled, |this| {
                    this.px(px(8.0)).py(px(6.0)).child(div().truncate().child(name)).when(
                        tile.height > 48.0,
                        |this| {
                            this.child(
                                div()
                                    .truncate()
                                    .text_size(theme::TEXT_SMALL)
                                    .font_features(ui::tabular())
                                    .text_color(theme::TEXT_SECONDARY)
                                    .child(size),
                            )
                        },
                    )
                });
            let Some(zoom) = self.zoom else { return pane.into_any_element() };
            let start = zoom.path.start(tile, &tiles, width, height);
            let flight = Animation::new(theme::FLIGHT).with_easing(ease_out_quint());
            pane.with_animation(
                ("flight", zoom.count * 1000 + position),
                flight,
                move |pane, flown| {
                    let between = |from: f32, to: f32| from + (to - from) * flown;
                    let now = Tile {
                        x: between(start.x, tile.x),
                        y: between(start.y, tile.y),
                        width: between(start.width, tile.width),
                        height: between(start.height, tile.height),
                    };
                    place(pane, now).opacity(0.5 + 0.5 * flown)
                },
            )
            .into_any_element()
        });
        div()
            .relative()
            .w(px(width))
            .h(px(height))
            .flex_none()
            .overflow_hidden()
            .children(panes.collect::<Vec<_>>())
            .into_any_element()
    }

    fn waiting(&self, session: &Session) -> gpui::Div {
        let read = match &self.map {
            Map::Measuring { read } => read.load(Ordering::Relaxed),
            _ => {
                return ui::empty_state(
                    session.tr("This drive could not be read", "Não foi possível ler este disco"),
                    session.tr(
                        "Check that it is connected, then measure again.",
                        "Confira se ele está conectado e meça de novo.",
                    ),
                );
            }
        };
        let used = self.space.map_or(0, |space| space.total.saturating_sub(space.free));
        // Hard links are read twice, so the estimate may run past the end.
        let measured = share(read, used).min(0.97);
        div()
            .flex_1()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(14.0))
            .child(match read {
                0 => div()
                    .text_size(theme::TEXT_TITLE)
                    .text_color(theme::TEXT_SECONDARY)
                    .child(session.tr("Measuring the drive…", "Medindo o disco…"))
                    .into_any_element(),
                _ => figures::display_size(
                    read,
                    session.language(),
                    session.tr(" measured", " medidos"),
                )
                .into_any_element(),
            })
            .child(
                div()
                    .w(px(280.0))
                    .h(px(6.0))
                    .rounded_full()
                    .overflow_hidden()
                    .bg(theme::veil(0.06))
                    .child(div().h_full().rounded_full().bg(theme::MOONLIGHT).with_spring(
                        "measured",
                        SpringAnimation::new(theme::FLOW).to(measured).from(0.0),
                        |this, measured| this.w(gpui::relative(measured.clamp(0.0, 1.0))),
                    )),
            )
    }

    fn tips(&self, cx: &Context<Self>) -> Option<impl IntoElement> {
        let tips = self.tips.as_ref().filter(|tips| !tips.is_empty())?;
        let session = self.session.read(cx);
        let language = session.language();
        let cards = tips.iter().enumerate().map(|(index, tip)| {
            let copied = self.copied == Some(index);
            let label = match copied {
                true => session.tr("Copied", "Copiado"),
                false => session.tr("Copy command", "Copiar comando"),
            };
            div()
                .py(px(12.0))
                .flex()
                .flex_col()
                .gap(px(4.0))
                .when(index > 0, |this| this.border_t_1().border_color(theme::HAIRLINE))
                .child(
                    div()
                        .flex()
                        .gap(px(8.0))
                        .child(div().flex_1().min_w_0().child(tip.title.get(language).to_string()))
                        .child(ui::size_cell(tip.bytes, language, theme::TEXT)),
                )
                .child(
                    div()
                        .text_size(theme::TEXT_SMALL)
                        .text_color(theme::TEXT_SECONDARY)
                        .child(tip.how.get(language).to_string()),
                )
                .when_some(tip.command.clone(), |this, command| {
                    this.child(
                        div().flex().mt(px(6.0)).child(
                            Button::new(("copy", index), label, Tone::Secondary)
                                .icon(if copied { Icon::Check } else { Icon::Copy })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        command.clone(),
                                    ));
                                    this.copied = Some(index);
                                    cx.notify();
                                })),
                        ),
                    )
                })
        });
        Some(
            div()
                .relative()
                .w(px(TIPS_WIDTH))
                .h_full()
                .flex_none()
                .child(
                    div()
                        .id("tips")
                        .size_full()
                        .overflow_y_scroll()
                        .track_scroll(&self.tips_scroll)
                        .child(
                            div().text_size(px(14.0)).font_weight(gpui::FontWeight::MEDIUM).child(
                                session.tr("Worth doing yourself", "Vale fazer por conta própria"),
                            ),
                        )
                        .children(cards),
                )
                .child(Scrollbar::new("tips-bar", &self.tips_scroll).outset(px(18.0))),
        )
    }
}

impl Render for DiskView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tips = self.tips(cx);
        let area = window.viewport_size();
        let gutters = f32::from(theme::GUTTER) * 2.0;
        let aside = if tips.is_some() { TIPS_WIDTH + 20.0 } else { 0.0 };
        let width = f32::from(area.width) - f32::from(theme::SIDEBAR_WIDTH) - gutters - aside;
        let height = f32::from(area.height) - f32::from(theme::TITLEBAR_HEIGHT) - CHROME_HEIGHT;
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .pt(px(8.0))
            .px(theme::GUTTER)
            .pb(theme::GUTTER)
            .child(self.header(cx))
            .child(self.breadcrumb(cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .gap(px(20.0))
                    .child(self.treemap(width, height, cx))
                    .children(tips),
            )
    }
}
