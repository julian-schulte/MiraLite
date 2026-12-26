//! Smartphone-style grid layout engine for the MiraLite Live Preview Editor.
//!
//! Manages 12×4 (landscape) and 4×12 (portrait) widget placement, collision checks,
//! resize clamping, nearest-free-slot placement, and undo history.

use crate::config::{BuiltinPage, DashboardPage, Orientation, WidgetInstance, WidgetKind};

pub fn grid_dims(orientation: Orientation) -> (u8, u8) {
    match orientation {
        Orientation::Landscape => (12, 4),
        Orientation::Portrait => (4, 12),
    }
}

pub fn default_layout(orientation: Orientation, include_bambu: bool) -> Vec<WidgetInstance> {
    match orientation {
        Orientation::Landscape => {
            if include_bambu {
                vec![
                    WidgetInstance::new(1, WidgetKind::Clock, 0, 0, 4, 2),
                    WidgetInstance::new(2, WidgetKind::Weather, 0, 2, 4, 1),
                    WidgetInstance::new(3, WidgetKind::Sysmon, 4, 0, 4, 3),
                    WidgetInstance::new(4, WidgetKind::BambuLab, 8, 0, 4, 3),
                    WidgetInstance::new(5, WidgetKind::Media, 0, 3, 12, 1),
                ]
            } else {
                vec![
                    WidgetInstance::new(1, WidgetKind::Clock, 0, 0, 5, 2),
                    WidgetInstance::new(2, WidgetKind::Weather, 0, 2, 5, 1),
                    WidgetInstance::new(3, WidgetKind::Sysmon, 5, 0, 7, 3),
                    WidgetInstance::new(4, WidgetKind::Media, 0, 3, 12, 1),
                ]
            }
        }
        Orientation::Portrait => {
            if include_bambu {
                vec![
                    WidgetInstance::new(1, WidgetKind::Clock, 0, 0, 4, 2),
                    WidgetInstance::new(2, WidgetKind::Weather, 0, 2, 4, 1),
                    WidgetInstance::new(3, WidgetKind::Sysmon, 0, 3, 4, 4),
                    WidgetInstance::new(4, WidgetKind::BambuLab, 0, 7, 4, 4),
                    WidgetInstance::new(5, WidgetKind::Media, 0, 11, 4, 1),
                ]
            } else {
                vec![
                    WidgetInstance::new(1, WidgetKind::Clock, 0, 0, 4, 3),
                    WidgetInstance::new(2, WidgetKind::Weather, 0, 3, 4, 2),
                    WidgetInstance::new(3, WidgetKind::Sysmon, 0, 5, 4, 5),
                    WidgetInstance::new(4, WidgetKind::Media, 0, 10, 4, 2),
                ]
            }
        }
    }
}

pub fn prebuilt_page(id: u64, builtin: BuiltinPage, include_bambu_in_overview: bool) -> DashboardPage {
    let (landscape_widgets, portrait_widgets, in_carousel) = match builtin {
        BuiltinPage::Overview => (
            default_layout(Orientation::Landscape, include_bambu_in_overview),
            default_layout(Orientation::Portrait, include_bambu_in_overview),
            true,
        ),
        BuiltinPage::ClockWeather => (
            vec![
                WidgetInstance::new(1, WidgetKind::Clock, 0, 0, 7, 4),
                WidgetInstance::new(2, WidgetKind::Weather, 7, 0, 5, 4),
            ],
            vec![
                WidgetInstance::new(1, WidgetKind::Clock, 0, 0, 4, 6),
                WidgetInstance::new(2, WidgetKind::Weather, 0, 6, 4, 6),
            ],
            true,
        ),
        BuiltinPage::Sysmon => (
            vec![WidgetInstance::new(1, WidgetKind::Sysmon, 0, 0, 12, 4)],
            vec![WidgetInstance::new(1, WidgetKind::Sysmon, 0, 0, 4, 12)],
            true,
        ),
        BuiltinPage::BambuLab => (
            vec![WidgetInstance::new(1, WidgetKind::BambuLab, 0, 0, 12, 4)],
            vec![WidgetInstance::new(1, WidgetKind::BambuLab, 0, 0, 4, 12)],
            true,
        ),
        BuiltinPage::Media => (
            vec![WidgetInstance::new(1, WidgetKind::Media, 0, 0, 12, 4)],
            vec![WidgetInstance::new(1, WidgetKind::Media, 0, 0, 4, 12)],
            false,
        ),
        BuiltinPage::Wow => (
            vec![WidgetInstance::new(1, WidgetKind::Wow, 0, 0, 12, 4)],
            vec![WidgetInstance::new(1, WidgetKind::Wow, 0, 0, 4, 12)],
            true,
        ),
    };

    DashboardPage {
        id,
        name: String::new(),
        builtin: Some(builtin),
        in_carousel,
        landscape_widgets,
        portrait_widgets,
    }
}

pub fn default_pages(include_bambu_in_overview: bool) -> Vec<DashboardPage> {
    vec![
        prebuilt_page(1, BuiltinPage::Overview, include_bambu_in_overview),
        prebuilt_page(2, BuiltinPage::ClockWeather, include_bambu_in_overview),
        prebuilt_page(3, BuiltinPage::Sysmon, include_bambu_in_overview),
        prebuilt_page(4, BuiltinPage::BambuLab, include_bambu_in_overview),
        prebuilt_page(5, BuiltinPage::Media, include_bambu_in_overview),
        prebuilt_page(6, BuiltinPage::Wow, include_bambu_in_overview),
    ]
}

pub fn new_custom_page(id: u64, name: String) -> DashboardPage {
    DashboardPage {
        id,
        name,
        builtin: None,
        in_carousel: true,
        landscape_widgets: Vec::new(),
        portrait_widgets: Vec::new(),
    }
}

pub fn next_widget_id(widgets: &[WidgetInstance]) -> u64 {
    widgets.iter().map(|w| w.id).max().unwrap_or(0) + 1
}

pub fn rects_overlap(a: (u8, u8, u8, u8), b: (u8, u8, u8, u8)) -> bool {
    let (ax, ay, aw, ah) = a;
    let (bx, by, bw, bh) = b;
    ax < bx.saturating_add(bw)
        && ax.saturating_add(aw) > bx
        && ay < by.saturating_add(bh)
        && ay.saturating_add(ah) > by
}

pub fn can_place(
    widgets: &[WidgetInstance],
    orientation: Orientation,
    ignore_id: Option<u64>,
    rect: (u8, u8, u8, u8),
) -> bool {
    let (cols, rows) = grid_dims(orientation);
    let (x, y, w, h) = rect;
    if w == 0 || h == 0 || x.saturating_add(w) > cols || y.saturating_add(h) > rows {
        return false;
    }
    for existing in widgets {
        if Some(existing.id) == ignore_id {
            continue;
        }
        if rects_overlap(rect, (existing.x, existing.y, existing.w, existing.h)) {
            return false;
        }
    }
    true
}

/// Clamp a proposed (x, y) so a `(w, h)` widget stays inside grid bounds.
pub fn clamp_pos(orientation: Orientation, x: i32, y: i32, w: u8, h: u8) -> (u8, u8) {
    let (cols, rows) = grid_dims(orientation);
    let max_x = cols.saturating_sub(w) as i32;
    let max_y = rows.saturating_sub(h) as i32;
    (x.clamp(0, max_x) as u8, y.clamp(0, max_y) as u8)
}

/// Find the closest valid non-overlapping `(x, y)` to `(pref_x, pref_y)`,
/// shrinking down to `min_size` if needed so dropping a widget feels forgiving.
pub fn find_best_slot(
    widgets: &[WidgetInstance],
    orientation: Orientation,
    ignore_id: Option<u64>,
    kind: WidgetKind,
    pref_x: i32,
    pref_y: i32,
    pref_w: u8,
    pref_h: u8,
) -> Option<(u8, u8, u8, u8)> {
    let (cols, rows) = grid_dims(orientation);
    let (min_w, min_h) = kind.min_size(orientation);
    let start_w = pref_w.clamp(min_w, cols);
    let start_h = pref_h.clamp(min_h, rows);

    // 1. Try preferred size, scanning by Manhattan distance from preferred origin
    let sizes = if (start_w, start_h) == (min_w, min_h) {
        vec![(start_w, start_h)]
    } else {
        vec![(start_w, start_h), (min_w, min_h)]
    };

    for (try_w, try_h) in sizes {
        let (cx, cy) = clamp_pos(orientation, pref_x, pref_y, try_w, try_h);
        if can_place(widgets, orientation, ignore_id, (cx, cy, try_w, try_h)) {
            return Some((cx, cy, try_w, try_h));
        }

        let max_x = cols.saturating_sub(try_w);
        let max_y = rows.saturating_sub(try_h);
        let mut best: Option<(i32, u8, u8)> = None;
        for gy in 0..=max_y {
            for gx in 0..=max_x {
                if can_place(widgets, orientation, ignore_id, (gx, gy, try_w, try_h)) {
                    let dist = (gx as i32 - cx as i32).abs() + (gy as i32 - cy as i32).abs();
                    if best.map_or(true, |(bd, _, _)| dist < bd) {
                        best = Some((dist, gx, gy));
                    }
                }
            }
        }
        if let Some((_, gx, gy)) = best {
            return Some((gx, gy, try_w, try_h));
        }
    }
    None
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResizeEdge {
    East,
    South,
    SouthEast,
    West,
    North,
}

/// Compute a clamped, min-size-respecting resized rect from an anchor rect and target cursor cell.
pub fn compute_resize_rect(
    orig: (u8, u8, u8, u8),
    edge: ResizeEdge,
    target_col: i32,
    target_row: i32,
    kind: WidgetKind,
    orientation: Orientation,
) -> (u8, u8, u8, u8) {
    let (cols, rows) = grid_dims(orientation);
    let (min_w, min_h) = kind.min_size(orientation);
    let (ox, oy, ow, oh) = orig;
    let right = ox as i32 + ow as i32;
    let bottom = oy as i32 + oh as i32;

    let mut nx = ox as i32;
    let mut ny = oy as i32;
    let mut nw = ow as i32;
    let mut nh = oh as i32;

    match edge {
        ResizeEdge::East => {
            let new_right = (target_col + 1).clamp(nx + min_w as i32, cols as i32);
            nw = new_right - nx;
        }
        ResizeEdge::South => {
            let new_bottom = (target_row + 1).clamp(ny + min_h as i32, rows as i32);
            nh = new_bottom - ny;
        }
        ResizeEdge::SouthEast => {
            let new_right = (target_col + 1).clamp(nx + min_w as i32, cols as i32);
            let new_bottom = (target_row + 1).clamp(ny + min_h as i32, rows as i32);
            nw = new_right - nx;
            nh = new_bottom - ny;
        }
        ResizeEdge::West => {
            let new_left = target_col.clamp(0, right - min_w as i32);
            nx = new_left;
            nw = right - new_left;
        }
        ResizeEdge::North => {
            let new_top = target_row.clamp(0, bottom - min_h as i32);
            ny = new_top;
            nh = bottom - new_top;
        }
    }

    (nx as u8, ny as u8, nw as u8, nh as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_layouts_have_no_overlaps_and_fit_bounds() {
        for ori in [Orientation::Landscape, Orientation::Portrait] {
            for bambu in [false, true] {
                let layout = default_layout(ori, bambu);
                assert!(!layout.is_empty());
                for item in &layout {
                    assert!(
                        can_place(&layout, ori, Some(item.id), (item.x, item.y, item.w, item.h)),
                        "overlap/out-of-bounds in {ori:?} (bambu={bambu}): {item:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn find_best_slot_avoids_collisions_and_shrinks_if_needed() {
        let layout = vec![WidgetInstance::new(1, WidgetKind::Clock, 0, 0, 8, 4)];
        let slot = find_best_slot(
            &layout,
            Orientation::Landscape,
            None,
            WidgetKind::Weather,
            0,
            0,
            4,
            1,
        )
        .expect("found free slot");
        assert_eq!(slot, (8, 0, 4, 1));
        assert!(can_place(&layout, Orientation::Landscape, None, slot));
    }

    #[test]
    fn resize_respects_min_size_and_grid_bounds() {
        let resized = compute_resize_rect(
            (4, 0, 4, 2),
            ResizeEdge::SouthEast,
            15,
            10,
            WidgetKind::Sysmon,
            Orientation::Landscape,
        );
        assert_eq!(resized, (4, 0, 8, 4));

        let shrunk = compute_resize_rect(
            (4, 0, 4, 2),
            ResizeEdge::East,
            4,
            0,
            WidgetKind::Sysmon,
            Orientation::Landscape,
        );
        let (min_w, _) = WidgetKind::Sysmon.min_size(Orientation::Landscape);
        assert_eq!(shrunk.2, min_w);
    }

    #[test]
    fn all_prebuilt_pages_are_valid_in_both_orientations() {
        let pages = default_pages(true);
        assert_eq!(pages.len(), 6);
        for page in &pages {
            for ori in [Orientation::Landscape, Orientation::Portrait] {
                let widgets = page.widgets_for(ori);
                assert!(!widgets.is_empty());
                for item in widgets {
                    assert!(can_place(
                        widgets,
                        ori,
                        Some(item.id),
                        (item.x, item.y, item.w, item.h)
                    ));
                }
            }
        }
    }
}
