use std::{path::Path, sync::Arc};

use crate::{
    core::{
        blaze_state::BlazeCoreState, runtime::event_bus::with_event_bus,
        system::trash_manager::manager::get_backend,
    },
    ui::{
        blaze_ui_state::BlazeUiState, modules::custom_context_menu::context_state::ContextMenuKind,
    },
};
use egui::{PointerButton, Rect, Sense, Ui};

pub struct PanelMetrics<'a> {
    pub panel_top: f32,
    pub files_len: usize,
    pub row_height: f32,
    pub col_index: Option<usize>,
    pub selection_path: Option<&'a Arc<Path>>,
}

pub fn background_response_logic(
    state: &mut BlazeCoreState,
    ui_state: &mut BlazeUiState,
    ui: &mut Ui,
    panel_metrics: PanelMetrics,
    content_rect: Rect,
) {
    let bg_id = match panel_metrics.col_index {
        Some(c) => ui.id().with(("background_interact", c)),
        None => ui.id().with("background_interact"),
    };

    let bg_response = ui.interact(
        ui.available_rect_before_wrap(),
        bg_id,
        Sense::click_and_drag(),
    );

    let dragged_by = bg_response.drag_started_by(PointerButton::Primary)
        || bg_response.drag_started_by(PointerButton::Secondary);

    if dragged_by {
        if let Some(orgin) = ui.input(|i| i.pointer.press_origin()) {
            state.rubber_band.rubber_band_start_content_y =
                orgin.y - panel_metrics.panel_top + state.scroll_offset;
            state.rubber_band.rubber_band_start = Some(orgin);
        }
        state.rubber_band.is_rubber_banding = true;
    }

    if bg_response.dragged() {
        state.rubber_band.rubber_band_current = ui.input(|i| i.pointer.interact_pos());

        if let Some(current) = state.rubber_band.rubber_band_current {
            let total_content_height = panel_metrics.files_len as f32 * panel_metrics.row_height;
            let max_scroll = (total_content_height - content_rect.height()).max(0.0) + 80.0;

            if total_content_height <= content_rect.height() {
                state.scroll_offset = 0.0;
            } else {
                let scroll_speed = 14.0;
                let scroll_zone = 60.0;

                if current.y > content_rect.max.y - scroll_zone {
                    let distance = (current.y - (content_rect.max.y - scroll_zone)) / scroll_zone;
                    let acceleration = distance * distance;
                    state.scroll_offset += scroll_speed * acceleration;
                }

                if current.y < content_rect.min.y + scroll_zone {
                    let distance = ((content_rect.min.y + scroll_zone) - current.y) / scroll_zone;
                    let acceleration = distance * distance;
                    state.scroll_offset -= scroll_speed * acceleration;
                }

                state.scroll_offset = state.scroll_offset.clamp(0.0, max_scroll);
            }
        }
    }

    if bg_response.drag_stopped() {
        state.rubber_band.is_rubber_banding = false;
        state.rubber_band.rubber_band_start = None;
        state.rubber_band.rubber_band_current = None;
    }

    let cwd = state.cwd();
    let is_in_trash = get_backend().etched_in_trash_path(&cwd);

    if is_in_trash {
        let tab_id = state.active_id();
        let dispatcher = with_event_bus(|e| e.dispatcher(tab_id));
        if bg_response.secondary_clicked() {
            ui_state.context_menu_state.handle_response(&bg_response);
            ui_state.context_menu_state.kind = ContextMenuKind::BackgroundTrash;
            ui_state.context_menu_state.target_sender = Some(dispatcher);
            ui_state.context_menu_state.source_path = Some(cwd);
        }
    } else {
        if bg_response.secondary_clicked() {
            match panel_metrics.selection_path {
                Some(p) => {
                    state.deselect_all_for(p);
                    state.resize_selection_for(p, panel_metrics.files_len);
                }
                None => {
                    state.deselect_all();
                    state.resize_selection(panel_metrics.files_len);
                }
            }
            ui_state.context_menu_state.handle_response(&bg_response);
            ui_state.context_menu_state.kind = ContextMenuKind::BackgroundNormal;
            ui_state.context_menu_state.source_path = Some(cwd);
        }
    }

    ui_state.with_context_menu(|menu| match menu.kind {
        ContextMenuKind::BackgroundNormal => menu.background_context_menu(ui, state),
        ContextMenuKind::BackgroundTrash => menu.background_context_menu_in_trash(ui, state),
        _ => {}
    });

    if bg_response.clicked() {
        match panel_metrics.selection_path {
            Some(p) => {
                state.deselect_all_for(p);
            }
            None => {
                state.deselect_all();
            }
        }
    }
}
