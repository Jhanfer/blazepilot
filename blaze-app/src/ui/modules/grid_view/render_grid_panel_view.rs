use crate::{
    core::{
        blaze_state::BlazeCoreState,
        files::blaze_motor::motor_structs::FileEntry,
        runtime::event_bus::with_event_bus,
        system::{
            clipboard::global_clipboard::TOKIO_RUNTIME,
            extended_info::extended_info_manager::ExtendedInfoMessages,
            sizer_manager::manager::SizerMessages,
        },
    },
    ui::{
        blaze_ui_state::BlazeUiState,
        custom_components::{UiExt, panel_border::OpenSide},
        fonts::fonts_manager::with_fonts,
        icons_cache::thumbnails::thumbnails_manager::ThumbnailMessages,
        modules::{
            grid_view::grid_scroll_view::render_grid_scrollview,
            hot_keys::hot_keys_logic,
            island_n_bubble::render_island_bubble,
            shared::{
                drag_drop_logic::{DragMetrics, FlatHit, drag_files},
                panel::{PanelMetrics, background_response_logic},
                rubber_band::{RubberBandKind, render_rubberband},
                view_context::ViewContext,
            },
        },
    },
};
use egui::{CornerRadius, Frame, Margin, Stroke, Ui};
use std::sync::Arc;
use tracing::warn;
use uuid::Uuid;

pub fn grid_panel_frame(
    ui: &mut Ui,
    state: &mut BlazeCoreState,
    ui_state: &mut BlazeUiState,
    bottom_padding: i8,
    ctx: &ViewContext,
) {
    let path = state.cwd();
    let files: &[Arc<FileEntry>] = &state.get_files_for(&path);
    state.resize_selection(files.len());

    let panel_radius = CornerRadius {
        nw: 0,
        ne: 0,
        sw: 20,
        se: 20,
    };

    let frame = Frame::NONE
        .inner_margin(Margin {
            left: 10,
            right: 10,
            top: 0,
            bottom: 10,
        })
        .fill(ctx.palette.bg_panel)
        .corner_radius(panel_radius)
        .show(ui, |ui| {
            let original_clip = ui.clip_rect();
            let frame_rect = ui.max_rect();
            ui.set_clip_rect(frame_rect);

            let content_rect = ui.viewport_rect();
            let panel_top = content_rect.min.y;
            let clipped_painter = &ui.painter_at(content_rect);

            let total_rows = files.len();

            let row_height = state.grid_view.row_height;

            //Drag
            if state.grid_view.base.drag.is_active() {
                let scroll_offset = state.scroll_offset;
                let scroll_area_origin_y = state.grid_view.base.scroll_area_origin_y;
                let cell_size = state.grid_view.cell_size;
                let cols = state.grid_view.cols;
                let origin_x = state.grid_view.actual_origin.x;

                drag_files(
                    ui,
                    &mut state.grid_view.base.drag,
                    files,
                    DragMetrics {
                        scroll_offset,
                        scroll_area_origin_y,
                        column_rect: frame_rect,
                        row_height,
                        col_index: None,
                        flat_layout: FlatHit::Grid {
                            origin_x,
                            cell_size,
                            cols,
                        },
                    },
                    &ctx,
                );
            }

            //Rubberband
            if state.rubber_band.is_rubber_banding {
                let cell_size = state.grid_view.cell_size;
                let cols = state.grid_view.cols;
                let grid_origin = state.grid_view.actual_origin;
                render_rubberband(
                    state,
                    files,
                    clipped_painter,
                    content_rect,
                    row_height,
                    RubberBandKind::Grid {
                        origin_y: content_rect.min.y,
                        grid_origin,
                        cell_size,
                        cols,
                    },
                    &ctx,
                );
            }

            if !ui.memory(|m| m.focused().is_some()) {
                ui.memory_mut(|m| m.request_focus(ui.id()));
            }

            //Background
            background_response_logic(
                state,
                ui_state,
                ui,
                PanelMetrics {
                    panel_top,
                    files_len: total_rows,
                    row_height,
                    col_index: None,
                    selection_path: None,
                },
                content_rect,
            );

            //Scrollview
            render_grid_scrollview(ui, files, state, ui_state, content_rect, &ctx);

            let tab_id = state.active_id();
            let dispatcher = with_event_bus(|e| e.dispatcher(tab_id));

            // rescatar el rango de visibles
            let (first, last) = (
                state.grid_view.base.first_visible,
                state.grid_view.base.last_visible,
            );

            let just_loaded = state.filesource_just_loaded(&state.cwd());

            for file in files.get(first..last.min(files.len())).unwrap_or(&[]) {
                //Disparador de sizer
                if just_loaded && file.is_dir() && state.dir_sizes.needs_calc(&file.full_path) {
                    state.dir_sizes.start(file.full_path.clone());
                    if let Err(e) = dispatcher.send(SizerMessages::StartCal(
                        file.full_path.to_owned(),
                        Uuid::new_v4(),
                    )) {
                        warn!("Error enviando Sizer: {}", e);
                    }
                }

                //Disparador de Info extendida
                if just_loaded && state.extended_info.needs_calc(&file.full_path) {
                    state.extended_info.start(file.full_path.clone());
                    if let Err(e) =
                        dispatcher.send(ExtendedInfoMessages::StartScan(file.full_path.to_owned()))
                    {
                        warn!("Error enviando Sizer: {}", e);
                    }
                }

                //disparador de thumbnails
                let img_vid = file.extension.is_image() || file.extension.is_video();

                if !ui_state.calculating_thumbnails.contains(&file.full_path)
                    && !ui_state.calculated_thumbnails.contains(&file.full_path)
                    && img_vid
                {
                    let sent = dispatcher
                        .send(ThumbnailMessages::RequestThumb(file.full_path.clone()))
                        .is_ok();
                    if sent {
                        ui_state
                            .calculating_thumbnails
                            .insert(file.full_path.clone());
                    }
                }

                //skip si las fuentes están cargadas
                if state.fonts.is_requested(&file.name) {
                    continue;
                }
                state.fonts.start(file.name.clone());

                //Procesa nombres de los files para encontrar las fuentes necesarias
                let counter = with_fonts(|f| f.pending_tasks.clone());
                counter.fetch_add(1, std::sync::atomic::Ordering::Relaxed);

                let file_name = file.name.clone();
                let dir = state.cwd();

                let token = with_fonts(|f| f.cancellation_token.clone());

                TOKIO_RUNTIME.spawn_blocking(move || {
                    with_fonts(|f| {
                        if !token.is_cancelled() {
                            f.process_file(&file_name, dir);
                        }
                    });
                    counter.fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
                });
            }

            if state.grid_view.base.drag.is_active() && !ui.input(|i| i.pointer.any_down()) {
                state.grid_view.base.drag.reset();
            }

            //Isla y burbuja y las tabs
            render_island_bubble(ui, state, files, bottom_padding);

            //hotkeys
            hot_keys_logic(state, ui_state, files, ui);

            ui.set_clip_rect(original_clip);
        });

    ui.panel_border(frame.response.rect)
        .radius(panel_radius)
        .open_side(Some(OpenSide::Top))
        .stroke(Stroke::new(
            ctx.theme.global.panel_stroke_width,
            ctx.palette.border_panel,
        ))
        .paint_border();
}
