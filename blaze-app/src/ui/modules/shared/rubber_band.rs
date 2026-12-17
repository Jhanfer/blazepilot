use crate::{
    core::{blaze_state::BlazeCoreState, files::blaze_motor::motor_structs::FileEntry},
    ui::modules::shared::view_context::ViewContext,
};
use egui::{Color32, Painter, Pos2, Rect, Stroke, pos2, vec2};
use std::sync::Arc;

#[derive(Copy, Clone)]
pub enum RubberBandKind {
    Rows {
        origin_y: f32,
        scroll_area_origin_y: f32,
        content_width: f32,
    },
    Grid {
        origin_y: f32,
        grid_origin: Pos2,
        cell_size: f32,
        cols: usize,
    },
}

impl RubberBandKind {
    fn origin_y(&self) -> f32 {
        match self {
            Self::Grid { origin_y, .. } => *origin_y,
            Self::Rows { origin_y, .. } => *origin_y,
        }
    }
}

pub fn render_rubberband(
    state: &mut BlazeCoreState,
    files: &[Arc<FileEntry>],
    clipped_painter: &Painter,
    content_rect: Rect,
    row_height: f32,
    kind: RubberBandKind,
    ctx: &ViewContext,
) {
    let origin_y = kind.origin_y();

    if let (Some(start), Some(current)) = (
        state.rubber_band.rubber_band_start,
        state.rubber_band.rubber_band_current,
    ) {
        let start_screen_y =
            origin_y + state.rubber_band.rubber_band_start_content_y - state.scroll_offset;

        let start_screen = pos2(start.x, start_screen_y);
        let rect = Rect::from_two_pos(start_screen, current);
        let rubber = ctx.theme.global.rubberband();

        clipped_painter.rect_filled(
            rect,
            10.0,
            Color32::from_rgba_unmultiplied(rubber.r(), rubber.g(), rubber.b(), 40),
        );

        let mut points = Vec::new();

        let stroke = Stroke::new(
            3.0,
            Color32::from_rgba_unmultiplied(rubber.r(), rubber.g(), rubber.b(), 200),
        );
        let radius = (rect.width().min(rect.height()) / 2.0).min(10.0);
        let steps = 8;

        let mut add_arc = |center: egui::Pos2, start_angle: f32| {
            for i in 0..=steps {
                let angle = start_angle + (i as f32 / steps as f32) * std::f32::consts::FRAC_PI_2;
                points.push(center + egui::vec2(angle.cos() * radius, angle.sin() * radius));
            }
        };

        add_arc(
            rect.right_top() + vec2(-radius, radius),
            -std::f32::consts::FRAC_PI_2,
        );
        add_arc(rect.right_bottom() + vec2(-radius, -radius), 0.0);
        add_arc(
            rect.left_bottom() + vec2(radius, -radius),
            std::f32::consts::FRAC_PI_2,
        );
        add_arc(rect.left_top() + vec2(radius, radius), std::f32::consts::PI);

        for i in 0..points.len() {
            let p1 = points[i];
            let p2 = points[(i + 1) % points.len()];
            clipped_painter.add(egui::Shape::dashed_line(
                &[p1, p2],
                stroke,
                4.0, // largo del guion
                4.0, // espacio
            ));
        }

        state.deselect_all();
        state.resize_selection(files.len());

        if let RubberBandKind::Grid { cols: 0, .. } = kind {
            return;
        }

        for (i, _) in files.iter().enumerate() {
            let file_rect = match kind {
                RubberBandKind::Rows {
                    scroll_area_origin_y,
                    content_width,
                    ..
                } => {
                    let y = scroll_area_origin_y + i as f32 * row_height - state.scroll_offset;
                    Rect::from_min_size(
                        pos2(content_rect.min.x, y),
                        vec2(content_width, row_height),
                    )
                }
                RubberBandKind::Grid {
                    grid_origin,
                    cell_size,
                    cols,
                    ..
                } => {
                    let (row, col) = (i / cols, i % cols);
                    let x = grid_origin.x + col as f32 * cell_size;
                    let y = grid_origin.y + row as f32 * row_height - state.scroll_offset;
                    Rect::from_min_size(pos2(x, y), vec2(cell_size, row_height))
                }
            };

            if rect.intersects(file_rect) {
                state.set_selection(i, true);
            }
        }

        let last_selected_index = if state.selected_count(files.len()) > 0 {
            Some(files.len().saturating_sub(1))
        } else {
            None
        };
        state.set_last_selected_index(last_selected_index)
    }
}
