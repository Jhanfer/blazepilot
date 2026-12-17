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
            hot_keys::hot_keys_logic,
            island_n_bubble::render_island_bubble,
            miller_view::miller_scrollview::render_miller_scrollview,
            shared::{
                drag_drop_logic::{DragMetrics, FlatHit, drag_files},
                panel::{PanelMetrics, background_response_logic},
                view_context::ViewContext,
            },
        },
    },
};
use egui::{CornerRadius, Frame, Margin, ScrollArea, Sense, Stroke, StrokeKind, Ui};
use std::{path::Path, sync::Arc};
use tracing::warn;
use uuid::Uuid;

pub fn miller_panel_frame(
    ui: &mut Ui,
    state: &mut BlazeCoreState,
    ui_state: &mut BlazeUiState,
    bottom_padding: i8,
    ctx: &ViewContext,
) {
    ScrollArea::horizontal()
        .id_salt("miller_horizontal")
        .show(ui, |ui| {
            let total_height = ui.available_height();

            ui.horizontal(|ui| {
                ui.set_height(total_height);

                // ruta del filesource enfocado
                let focused = {
                    let mut motor = state.motor_mut();
                    let tab = motor.active_tab_mut();
                    tab.focused.clone()
                };

                // rutas de las columnas existentes
                let column_paths: Vec<Arc<Path>> = state.miller_view.columns.clone();

                state
                    .miller_view
                    .column_rects
                    .retain(|&k, _| k < column_paths.len());

                state
                    .miller_view
                    .base
                    .drag
                    .drop_hit
                    .retain(|&k, _| k < column_paths.len());

                for (col_index, col_path) in column_paths.iter().enumerate() {
                    let is_focused = focused == *col_path;
                    let files: &[Arc<FileEntry>] = &state.get_files_for(col_path);

                    let panel_radius = CornerRadius {
                        nw: 0,
                        ne: 0,
                        sw: 20,
                        se: 20,
                    };

                    let frame_response = Frame::NONE
                        .inner_margin(Margin {
                            left: 5,
                            right: 5,
                            top: 0,
                            bottom: 5,
                        })
                        .fill(ctx.palette.bg_panel)
                        .corner_radius(panel_radius)
                        .show(ui, |ui| {
                            let original_clip = ui.clip_rect();
                            let frame_rect = ui.max_rect();

                            let clipped = original_clip.intersect(frame_rect);
                            ui.set_clip_rect(clipped);

                            let content_rect = ui.viewport_rect();
                            let panel_top = content_rect.min.y;

                            let row_height =
                                (state.miller_view.base.icon_size + 8.0).clamp(28.0, 64.0);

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
                                    files_len: files.len(),
                                    row_height,
                                    col_index: Some(col_index),
                                    selection_path: Some(col_path),
                                },
                                content_rect,
                            );

                            let tab_id = state.active_id();
                            let dispatcher = with_event_bus(|e| e.dispatcher(tab_id));

                            // rescatar el rango de visibles
                            let (first, last) = state
                                .miller_view
                                .visible_ranges
                                .get(&col_index)
                                .map_or((0, files.len()), |r| *r);

                            let just_loaded = state.filesource_just_loaded(col_path);

                            for file in files.get(first..last.min(files.len())).unwrap_or(&[]) {
                                //Disparador de sizer
                                if just_loaded
                                    && file.is_dir()
                                    && state.dir_sizes.needs_calc(&file.full_path)
                                {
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
                                    if let Err(e) = dispatcher.send(
                                        ExtendedInfoMessages::StartScan(file.full_path.to_owned()),
                                    ) {
                                        warn!("Error enviando Sizer: {}", e);
                                    }
                                }

                                //disparador de thumbnails
                                let img_vid =
                                    file.extension.is_image() || file.extension.is_video();

                                if !ui_state.calculating_thumbnails.contains(&file.full_path)
                                    && !ui_state.calculated_thumbnails.contains(&file.full_path)
                                    && img_vid
                                {
                                    let sent = dispatcher
                                        .send(ThumbnailMessages::RequestThumb(
                                            file.full_path.clone(),
                                        ))
                                        .is_ok();
                                    if sent {
                                        ui_state
                                            .calculating_thumbnails
                                            .insert(file.full_path.clone());
                                    }
                                }

                                if state.fonts.is_requested(&file.name) {
                                    continue;
                                }
                                state.fonts.start(file.name.clone());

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

                            if state.miller_view.base.drag.is_active() {
                                let column_rect = state
                                    .miller_view
                                    .column_rects
                                    .get(&col_index)
                                    .copied()
                                    .unwrap_or(frame_rect);

                                let scroll_offset = state.scroll_offset;
                                let scroll_area_origin_y =
                                    state.miller_view.base.scroll_area_origin_y;

                                drag_files(
                                    ui,
                                    &mut state.miller_view.base.drag,
                                    files,
                                    DragMetrics {
                                        scroll_offset,
                                        scroll_area_origin_y,
                                        column_rect,
                                        row_height,
                                        col_index: Some(col_index),
                                        flat_layout: FlatHit::Rows,
                                    },
                                    &ctx,
                                );
                            }

                            //Scrollview
                            render_miller_scrollview(
                                ui,
                                files,
                                state,
                                ui_state,
                                col_index,
                                col_path.clone(),
                                &ctx,
                            );

                            //hotkeys
                            if is_focused {
                                hot_keys_logic(state, ui_state, files, ui);
                            }

                            ui.set_clip_rect(original_clip);
                        })
                        .response;

                    let frame_rect = frame_response.rect;

                    state.miller_view.column_rects.insert(col_index, frame_rect);

                    if state.miller_view.base.drag.is_active()
                        && state.miller_view.base.drag.drop_col == Some(col_index)
                    {
                        ui.painter().rect_stroke(
                            frame_rect,
                            panel_radius,
                            Stroke::new(2.0, ctx.palette.accent),
                            StrokeKind::Middle,
                        );
                    }

                    let interaction = ui.interact(
                        frame_rect,
                        ui.id().with(("miller_col_interact", col_index)),
                        Sense::hover(),
                    );

                    if interaction.hovered() {
                        let path = column_paths[col_index].clone();
                        let mut motor = state.motor_mut();
                        let tab = motor.active_tab_mut();
                        tab.set_focus(path);
                    }

                    ui.panel_border(frame_rect)
                        .radius(panel_radius)
                        .open_side(Some(OpenSide::Top))
                        .stroke(Stroke::new(
                            ctx.theme.global.panel_stroke_width,
                            ctx.palette.border_panel,
                        ))
                        .paint_border();
                }

                {
                    let files: &[Arc<FileEntry>] = &state.get_files_for(&focused);
                    //Isla y burbuja y las tabs
                    render_island_bubble(ui, state, files, bottom_padding);
                }
            });
        });
}
