//! Squarified treemap layout (Bruls, Huizing and van Wijk).

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tile {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// Lays `weights`, sorted from largest to smallest, over a `width` by `height` area.
pub fn squarify(weights: &[f32], width: f32, height: f32) -> Vec<Tile> {
    let total: f32 = weights.iter().sum();
    if total <= 0.0 || width <= 0.0 || height <= 0.0 {
        return Vec::new();
    }
    let scale = width * height / total;
    let areas: Vec<f32> = weights.iter().map(|weight| weight * scale).collect();
    let mut free = Tile { x: 0.0, y: 0.0, width, height };
    let mut tiles = Vec::with_capacity(areas.len());
    let mut start = 0;
    while start < areas.len() {
        let side = free.width.min(free.height);
        let mut end = start + 1;
        while end < areas.len()
            && worst_ratio(&areas[start..=end], side) <= worst_ratio(&areas[start..end], side)
        {
            end += 1;
        }
        place_row(&areas[start..end], &mut free, &mut tiles);
        start = end;
    }
    tiles
}

fn worst_ratio(row: &[f32], side: f32) -> f32 {
    let sum: f32 = row.iter().sum();
    let largest = row.iter().copied().fold(0.0, f32::max);
    let smallest = row.iter().copied().fold(f32::MAX, f32::min).max(f32::EPSILON);
    let (side, sum) = (side * side, sum * sum);
    (side * largest / sum).max(sum / (side * smallest))
}

fn place_row(row: &[f32], free: &mut Tile, tiles: &mut Vec<Tile>) {
    let sum: f32 = row.iter().sum();
    let column = free.width >= free.height;
    let side = if column { free.height } else { free.width };
    let thickness = sum / side.max(f32::EPSILON);
    let mut offset = 0.0;
    for area in row {
        let length = area / thickness.max(f32::EPSILON);
        tiles.push(match column {
            true => Tile { x: free.x, y: free.y + offset, width: thickness, height: length },
            false => Tile { x: free.x + offset, y: free.y, width: length, height: thickness },
        });
        offset += length;
    }
    if column {
        free.x += thickness;
        free.width = (free.width - thickness).max(0.0);
    } else {
        free.y += thickness;
        free.height = (free.height - thickness).max(0.0);
    }
}
