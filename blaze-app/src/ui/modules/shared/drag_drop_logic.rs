use crate::{
    core::{
        blaze_state::state_structs::DragDropState, files::blaze_motor::motor_structs::FileEntry,
    },
    ui::modules::shared::view_context::ViewContext,
};
use egui::{Align2, Color32, CursorIcon, FontId, Id, LayerId, Order, Rect, Ui, vec2};
use std::sync::Arc;

#[derive(Clone, Copy)]
pub enum FlatHit {
    Rows,
    Grid {
        origin_x: f32,
        cell_size: f32,
        cols: usize,
    },
}

pub struct DragMetrics {
    pub scroll_offset: f32,
    pub scroll_area_origin_y: f32,
    pub row_height: f32,
    pub column_rect: Rect,
    pub col_index: Option<usize>,
    pub flat_layout: FlatHit,
}

fn row_index(y: f32, m: &DragMetrics) -> Option<usize> {
    let v = (y - m.scroll_area_origin_y + m.scroll_offset) / m.row_height;
    if v < 0.0 {
        return None;
    }
    Some(v.floor() as usize)
}

pub fn drag_files(
    ui: &mut Ui,
    drag: &mut DragDropState,
    files: &[Arc<FileEntry>],
    drag_metrics: DragMetrics,
    ctx: &ViewContext,
) {
    let clipped_painter = ui.layer_painter(LayerId::new(Order::Foreground, Id::new("drag_ghost")));

    let ctrl_pressed = ui.input(|i| i.modifiers.ctrl);

    let owns_ghost = match (drag_metrics.col_index, drag.source_col) {
        (Some(c), Some(s)) => c == s,
        (None, _) => true,
        (Some(_), None) => false,
    };

    if owns_ghost && let Some(pos) = drag.ghost_pos {
        let count = drag.sources.len();
        let first_name = drag
            .sources
            .first()
            .and_then(|p| files.iter().find(|f| f.full_path.as_ref() == p.as_ref()))
            .map(|f| f.name.to_string())
            .unwrap_or_else(|| "archivo".to_string());

        let ghost_size = vec2(220.0, 28.0);
        let layers = count.min(3);

        for layer in (0..layers).rev() {
            let offset = layer as f32 * 3.0;

            let layer_rect = Rect::from_min_size(pos + vec2(offset, offset), ghost_size);

            let color = if ctrl_pressed {
                Color32::from_rgba_unmultiplied(80, 180, 100, 122)
            } else {
                Color32::from_rgba_unmultiplied(80, 80, 200, 122)
            };

            clipped_painter.rect_filled(layer_rect, 4.0, color);
        }

        let label = if count > 1 {
            format!("{} y {} más", first_name, count - 1)
        } else {
            first_name
        };

        clipped_painter.text(
            pos + vec2(10.0, 14.0),
            Align2::LEFT_CENTER,
            label,
            FontId::default(),
            ctx.theme.global.text_primary(),
        );

        if ctrl_pressed {
            clipped_painter.text(
                pos + vec2(ghost_size.x - 6.0, -6.0),
                Align2::RIGHT_BOTTOM,
                "+",
                FontId::proportional(16.0),
                Color32::from_rgb(80, 220, 120),
            );
        }
    }

    if !drag.is_active() {
        return;
    }

    ui.set_cursor_icon(if ctrl_pressed {
        CursorIcon::Copy
    } else {
        CursorIcon::Grabbing
    });

    let Some(pos) = ui.input(|i| i.pointer.hover_pos()) else {
        return;
    };

    drag.set_drop(None, None);

    if let Some(c) = drag_metrics.col_index {
        if !drag_metrics.column_rect.contains(pos) {
            return;
        }
        drag.drop_col = Some(c);
    }

    let idx = match drag_metrics.col_index {
        Some(c) => match drag.drop_hit.get(&c) {
            Some(&(first, first_y)) if pos.y >= first_y => Some(
                first.saturating_add(
                    ((pos.y - first_y) / drag_metrics.row_height)
                        .floor()
                        .max(0.0) as usize,
                ),
            ),
            _ => row_index(pos.y, &drag_metrics),
        },
        None => match drag_metrics.flat_layout {
            FlatHit::Rows => row_index(pos.y, &drag_metrics),
            FlatHit::Grid {
                origin_x,
                cell_size,
                cols,
            } => {
                if cols == 0 {
                    return;
                }
                let col = ((pos.x - origin_x) / cell_size).floor();
                let row = ((pos.y - drag_metrics.scroll_area_origin_y
                    + drag_metrics.scroll_offset)
                    / drag_metrics.row_height)
                    .floor();
                if col < 0.0 || row < 0.0 {
                    return;
                }
                let i = row as usize * cols + col as usize;
                if i >= files.len() {
                    return;
                }
                Some(i)
            }
        },
    };

    if let Some(idx) = idx
        && let Some(file) = files.get(idx)
    {
        let into_source = drag
            .sources
            .iter()
            .any(|s| file.full_path.as_ref().starts_with(s.as_ref()));

        if file.is_dir() && !into_source {
            drag.set_drop(Some(file.full_path.clone()), None);
        } else {
            drag.set_drop(None, Some(file.full_path.clone()));
        }
    }
}
