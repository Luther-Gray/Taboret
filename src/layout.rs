//! Pure, framework-free layout/arrange math. This is a direct transcription of
//! the JS implementation, including its quirks and 24px floor.
//! Keep this unit-tested — this is where "items stack on each other" bugs live.

use crate::constants::{ARRANGE_SPACING, DISTRIBUTE_GAP_FLOOR, GRID_SORT_TOLERANCE};
use crate::model::Bounds;

#[derive(Debug, Clone, Copy)]
pub struct LayoutItem {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub scale_x: f32,
    pub scale_y: f32,
}

impl LayoutItem {
    pub fn bounds(&self) -> Bounds {
        Bounds {
            x: self.x - self.width * self.scale_x / 2.0,
            y: self.y - self.height * self.scale_y / 2.0,
            w: self.width * self.scale_x,
            h: self.height * self.scale_y,
        }
    }

    pub fn set_center(&mut self, cx: f32, cy: f32) {
        self.x = cx;
        self.y = cy;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlignMode {
    Left,
    Right,
    CenterH,
    Top,
    Bottom,
    CenterV,
    DistributeH,
    DistributeV,
}

pub fn align(items: &mut [LayoutItem], mode: AlignMode) {
    if items.len() < 2 {
        return;
    }
    let bounds: Vec<Bounds> = items.iter().map(|i| i.bounds()).collect();
    let min_x = bounds.iter().map(|b| b.x).fold(f32::INFINITY, f32::min);
    let min_y = bounds.iter().map(|b| b.y).fold(f32::INFINITY, f32::min);
    let max_x = bounds
        .iter()
        .map(|b| b.right())
        .fold(f32::NEG_INFINITY, f32::max);
    let max_y = bounds
        .iter()
        .map(|b| b.bottom())
        .fold(f32::NEG_INFINITY, f32::max);
    let center_x = (min_x + max_x) / 2.0;
    let center_y = (min_y + max_y) / 2.0;

    match mode {
        AlignMode::DistributeH => {
            if items.len() < 3 {
                return;
            }
            let mut order: Vec<usize> = (0..items.len()).collect();
            order.sort_by(|&a, &b| {
                bounds[a]
                    .x
                    .partial_cmp(&bounds[b].x)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            let total_width: f32 = order.iter().map(|&i| bounds[i].w).sum();
            let span = max_x - min_x;
            let calculated_gap = (span - total_width) / (order.len() as f32 - 1.0);
            let gap = DISTRIBUTE_GAP_FLOOR.max(calculated_gap);
            let mut cur_x = min_x;
            for &i in &order {
                items[i].x = cur_x + bounds[i].w / 2.0;
                cur_x += bounds[i].w + gap;
            }
        }
        AlignMode::DistributeV => {
            if items.len() < 3 {
                return;
            }
            let mut order: Vec<usize> = (0..items.len()).collect();
            order.sort_by(|&a, &b| {
                bounds[a]
                    .y
                    .partial_cmp(&bounds[b].y)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            let total_height: f32 = order.iter().map(|&i| bounds[i].h).sum();
            let span = max_y - min_y;
            let calculated_gap = (span - total_height) / (order.len() as f32 - 1.0);
            let gap = DISTRIBUTE_GAP_FLOOR.max(calculated_gap);
            let mut cur_y = min_y;
            for &i in &order {
                items[i].y = cur_y + bounds[i].h / 2.0;
                cur_y += bounds[i].h + gap;
            }
        }
        _ => {
            for (item, b) in items.iter_mut().zip(bounds.iter()) {
                match mode {
                    AlignMode::Left => item.x = min_x + b.w / 2.0,
                    AlignMode::Right => item.x = max_x - b.w / 2.0,
                    AlignMode::CenterH => item.x = center_x,
                    AlignMode::Top => item.y = min_y + b.h / 2.0,
                    AlignMode::Bottom => item.y = max_y - b.h / 2.0,
                    AlignMode::CenterV => item.y = center_y,
                    _ => {}
                }
            }
        }
    }
}

/// Grid pack: columns = ceil(sqrt(n)); sort by Y then X with 40px row tolerance;
/// advance rows by the row's tallest item + 24px.
pub fn arrange_grid(items: &mut [LayoutItem]) {
    if items.len() < 2 {
        return;
    }
    let count = items.len();
    let cols = (count as f32).sqrt().ceil() as usize;
    let mut order: Vec<usize> = (0..items.len()).collect();
    order.sort_by(|&a, &b| {
        let dy = items[a].y - items[b].y;
        if dy.abs() > GRID_SORT_TOLERANCE {
            dy.partial_cmp(&0.0).unwrap_or(std::cmp::Ordering::Equal)
        } else {
            items[a]
                .x
                .partial_cmp(&items[b].x)
                .unwrap_or(std::cmp::Ordering::Equal)
        }
    });

    let start_x = order
        .iter()
        .map(|&i| items[i].bounds().x)
        .fold(f32::INFINITY, f32::min);
    let start_y = order
        .iter()
        .map(|&i| items[i].bounds().y)
        .fold(f32::INFINITY, f32::min);

    let mut cur_x = start_x;
    let mut cur_y = start_y;
    let mut row_max_h: f32 = 0.0;

    for (index, &i) in order.iter().enumerate() {
        let b = items[i].bounds();
        if index > 0 && index % cols == 0 {
            cur_x = start_x;
            cur_y += row_max_h + ARRANGE_SPACING;
            row_max_h = 0.0;
        }
        items[i].set_center(cur_x + b.w / 2.0, cur_y + b.h / 2.0);
        cur_x += b.w + ARRANGE_SPACING;
        row_max_h = row_max_h.max(b.h);
    }
}

/// Single horizontal row, sorted by X, centered on the collective vertical center.
pub fn arrange_row(items: &mut [LayoutItem]) {
    if items.len() < 2 {
        return;
    }
    let mut order: Vec<usize> = (0..items.len()).collect();
    order.sort_by(|&a, &b| {
        items[a]
            .x
            .partial_cmp(&items[b].x)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let bounds: Vec<Bounds> = items.iter().map(|i| i.bounds()).collect();
    let start_x = bounds.iter().map(|b| b.x).fold(f32::INFINITY, f32::min);
    let min_y = bounds.iter().map(|b| b.y).fold(f32::INFINITY, f32::min);
    let max_y = bounds
        .iter()
        .map(|b| b.bottom())
        .fold(f32::NEG_INFINITY, f32::max);
    let center_y = (min_y + max_y) / 2.0;
    let mut cur_x = start_x;
    for &i in &order {
        let w = bounds[i].w;
        items[i].set_center(cur_x + w / 2.0, center_y);
        cur_x += w + ARRANGE_SPACING;
    }
}

/// Single vertical column, sorted by Y, centered on the collective horizontal center.
pub fn arrange_column(items: &mut [LayoutItem]) {
    if items.len() < 2 {
        return;
    }
    let mut order: Vec<usize> = (0..items.len()).collect();
    order.sort_by(|&a, &b| {
        items[a]
            .y
            .partial_cmp(&items[b].y)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let bounds: Vec<Bounds> = items.iter().map(|i| i.bounds()).collect();
    let start_y = bounds.iter().map(|b| b.y).fold(f32::INFINITY, f32::min);
    let min_x = bounds.iter().map(|b| b.x).fold(f32::INFINITY, f32::min);
    let max_x = bounds
        .iter()
        .map(|b| b.right())
        .fold(f32::NEG_INFINITY, f32::max);
    let center_x = (min_x + max_x) / 2.0;
    let mut cur_y = start_y;
    for &i in &order {
        let h = bounds[i].h;
        items[i].set_center(center_x, cur_y + h / 2.0);
        cur_y += h + ARRANGE_SPACING;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NormalizeDimension {
    Height,
    Width,
}

/// Uniformly scale all but the first selected item to match its rendered
/// height or width. This intentionally clobbers per-axis scale (legacy L12).
pub fn normalize(items: &mut [LayoutItem], dimension: NormalizeDimension) {
    if items.len() < 2 {
        return;
    }
    let target = items[0];
    for item in items.iter_mut().skip(1) {
        match dimension {
            NormalizeDimension::Height => {
                let target_h = target.height * target.scale_y;
                let new_scale = target_h / item.height.max(0.001);
                item.scale_x = new_scale.max(crate::constants::SCALE_MIN);
                item.scale_y = new_scale.max(crate::constants::SCALE_MIN);
            }
            NormalizeDimension::Width => {
                let target_w = target.width * target.scale_x;
                let new_scale = target_w / item.width.max(0.001);
                item.scale_x = new_scale.max(crate::constants::SCALE_MIN);
                item.scale_y = new_scale.max(crate::constants::SCALE_MIN);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(_key: u64, x: f32, y: f32, w: f32, h: f32) -> LayoutItem {
        LayoutItem {
            x,
            y,
            width: w,
            height: h,
            scale_x: 1.0,
            scale_y: 1.0,
        }
    }

    #[test]
    fn bounds_are_top_left_and_center_anchored() {
        // Center (100,100), 200x100 => top-left (0,50).
        let b = item(0, 100.0, 100.0, 200.0, 100.0).bounds();
        assert_eq!((b.x, b.y, b.w, b.h), (0.0, 50.0, 200.0, 100.0));
    }

    #[test]
    fn align_left_uses_half_width_writeback() {
        let mut items = vec![
            item(0, 0.0, 0.0, 100.0, 50.0),
            item(1, 200.0, 100.0, 40.0, 20.0),
        ];
        align(&mut items, AlignMode::Left);
        // minX = -50, so centers are -50 + w/2.
        assert_eq!(items[0].x, 0.0);
        assert_eq!(items[1].x, -30.0);
    }

    #[test]
    fn align_right_uses_half_width_writeback() {
        let mut items = vec![
            item(0, 0.0, 0.0, 100.0, 50.0),
            item(1, 200.0, 100.0, 40.0, 20.0),
        ];
        align(&mut items, AlignMode::Right);
        // maxX = 220, so centers are 220 - w/2.
        assert_eq!(items[0].x, 170.0);
        assert_eq!(items[1].x, 200.0);
    }

    #[test]
    fn distribute_h_never_overlaps() {
        let mut items = vec![
            item(0, 0.0, 0.0, 100.0, 50.0),
            item(1, 20.0, 0.0, 100.0, 50.0),
            item(2, 40.0, 0.0, 100.0, 50.0),
        ];
        align(&mut items, AlignMode::DistributeH);
        let xs: Vec<f32> = items.iter().map(|i| i.bounds().x).collect();
        // 24px floor applies because the items overlap.
        assert!((xs[1] - xs[0] - 124.0).abs() < 0.001);
        assert!((xs[2] - xs[1] - 124.0).abs() < 0.001);
    }

    #[test]
    fn grid_pack_does_not_stack() {
        let mut items = vec![
            item(0, 0.0, 0.0, 100.0, 100.0),
            item(1, 300.0, 0.0, 50.0, 50.0),
            item(2, 0.0, 300.0, 80.0, 40.0),
            item(3, 300.0, 300.0, 60.0, 60.0),
        ];
        arrange_grid(&mut items);
        // Legacy starts at the collective top-left *bounds* (-50, -50),
        // not at the min center. 4 items => 2 cols.
        assert_eq!(items[0].center_y(), 0.0);
        assert_eq!(items[1].center_y(), -25.0);
        assert_eq!(items[2].center_y(), -50.0 + 100.0 + 24.0 + 20.0);
        assert_eq!(items[0].x, 0.0);
        assert_eq!(items[1].x, -50.0 + 100.0 + 24.0 + 25.0);
    }

    #[test]
    fn normalize_preserves_aspect() {
        let mut items = vec![
            item(0, 0.0, 0.0, 100.0, 100.0),
            item(1, 0.0, 0.0, 40.0, 20.0),
        ];
        items[0].scale_y = 2.0; // rendered 200 high
        normalize(&mut items, NormalizeDimension::Height);
        assert!((items[1].scale_x - 10.0).abs() < 0.001);
        assert!((items[1].scale_y - 10.0).abs() < 0.001);
    }
}

impl LayoutItem {
    #[cfg(test)]
    fn center_y(&self) -> f32 {
        self.y
    }
}
