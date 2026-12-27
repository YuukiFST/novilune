//! The panes of the disk map: their light, their grain, and the flight between
//! a folder and its parent.

use gpui::{div, linear_color_stop, linear_gradient, prelude::*, px, relative};
use novilune_core::disk::Node;

use crate::theme;
use crate::treemap::{Tile, squarify};

pub const MAX_TILES: usize = 60;
pub const TILE_GAP: f32 = 2.0;
/// Height of the name and size over the folders drawn inside a tile.
const LABEL_HEIGHT: f32 = 44.0;

/// A move of the camera between a folder and the one above it.
#[derive(Clone, Copy)]
pub struct Zoom {
    pub path: Flight,
    /// Tells one flight from the next.
    pub count: usize,
}

#[derive(Clone, Copy)]
pub enum Flight {
    /// The map grows out of the tile that was opened, given as shares of the map.
    Into(Tile),
    /// The map closes in around the child it just left.
    OutOf(usize),
}

impl Flight {
    /// Where `tile` stands as the flight begins.
    pub fn start(self, tile: Tile, tiles: &[Tile], width: f32, height: f32) -> Tile {
        match self {
            Self::Into(door) => Tile {
                x: door.x * width + tile.x * door.width,
                y: door.y * height + tile.y * door.height,
                width: tile.width * door.width,
                height: tile.height * door.height,
            },
            Self::OutOf(child) => {
                let Some(child) = tiles.get(child).filter(|child| child.width * child.height > 1.0)
                else {
                    return tile;
                };
                let (across, down) = (width / child.width, height / child.height);
                Tile {
                    x: (tile.x - child.x) * across,
                    y: (tile.y - child.y) * down,
                    width: tile.width * across,
                    height: tile.height * down,
                }
            }
        }
    }
}

/// Light falling from the upper right, as it does on the moon.
pub fn moonlit(strength: f32) -> gpui::Background {
    let ink = gpui::Hsla::from(theme::MOONLIGHT);
    linear_gradient(
        215.0,
        linear_color_stop(ink.opacity(strength * 1.35), 0.0),
        linear_color_stop(ink.opacity(strength * 0.4), 1.0),
    )
}

pub fn place(pane: gpui::Stateful<gpui::Div>, tile: Tile) -> gpui::Stateful<gpui::Div> {
    pane.left(px(tile.x))
        .top(px(tile.y))
        .w(px((tile.width - TILE_GAP).max(1.0)))
        .h(px((tile.height - TILE_GAP).max(1.0)))
}

/// The next level down, as unlabeled panes, so a folder shows its grain before
/// it is opened.
pub fn contents(folder: &Node, width: f32, height: f32) -> gpui::Div {
    const INSET: f32 = 6.0;
    const SMALLEST_PANE: f32 = 5.0;
    let children = &folder.children[..folder.children.len().min(MAX_TILES)];
    let mut weights: Vec<f32> = children.iter().map(|child| child.bytes as f32).collect();
    let named: u64 = children.iter().map(|child| child.bytes).sum();
    if !weights.is_empty() {
        weights.push(folder.bytes.saturating_sub(named) as f32);
    }
    let (width, height) = (width - INSET * 2.0, height - LABEL_HEIGHT - INSET);
    let panes = squarify(&weights, width, height).into_iter().zip(children);
    div()
        .absolute()
        .left(px(INSET))
        .right(px(INSET))
        .top(px(LABEL_HEIGHT))
        .bottom(px(INSET))
        .children(panes.filter(|(pane, _)| pane.width.min(pane.height) > SMALLEST_PANE).map(
            |(pane, child)| {
                // Shares, not pixels, so the panes keep their place in flight.
                div()
                    .absolute()
                    .left(relative(pane.x / width))
                    .top(relative(pane.y / height))
                    .w(relative((pane.width - TILE_GAP) / width))
                    .h(relative((pane.height - TILE_GAP) / height))
                    .rounded(px(3.0))
                    .overflow_hidden()
                    .bg(moonlit(0.075))
                    .when(pane.width > 84.0 && pane.height > 30.0, |this| {
                        this.px(px(6.0)).py(px(4.0)).child(
                            div()
                                .truncate()
                                .text_size(theme::TEXT_SMALL)
                                .text_color(theme::TEXT_SECONDARY)
                                .child(child.name.clone()),
                        )
                    })
            },
        ))
}
