use crate::{
    core::{
        blaze_state::{BlazeCoreState, state_structs::DragOwner},
        files::blaze_motor::motor_structs::FileEntry,
        system::extended_info::extended_info_manager::{ExtendedInfo, GitStatus},
    },
    ui::{
        blaze_ui_state::BlazeUiState,
        custom_components::UiExt,
        icons_cache::thumbnails::thumbnails_manager::Thumbnail,
        modules::{
            custom_context_menu::context_state::ContextMenuKind,
            shared::{
                rename::render_rename_field,
                shared_row_logic::{RowViewKind, handle_row_interactions, new_ff_logic},
                view_context::ViewContext,
            },
            utilities::{ensure_min_lightness, git_dot_color, resolve_icon, text_color_for_git},
        },
        themes::platform::color_ops,
    },
};
use egui::{
    Align, Align2, Color32, ColorImage, CursorIcon, FontId, Layout, PointerButton, Rect,
    ScrollArea, Sense, Stroke, StrokeKind, TextureOptions, Ui, Vec2, pos2,
    scroll_area::ScrollSource, vec2,
};
use std::{borrow::Cow, collections::HashMap, path::Path, sync::Arc};

pub fn render_miller_scrollview(
    ui: &mut Ui,
    files: &[Arc<FileEntry>],
    state: &mut BlazeCoreState,
    ui_state: &mut BlazeUiState,
    col_index: usize,
    col_path: Arc<Path>,
    ctx: &ViewContext,
) {
    if state.miller_view.columns.is_empty() {
        return;
    }

    ui_state.evict_thumbnail_cache_if_dir_changed(&state.cwd());
    ui_state.enforce_texture_cache_limit(500);

    let col_id = ui.id().with(("miller_col", col_index));

    let icon_size = state.miller_view.base.icon_size;
    let row_height = (icon_size + 8.0).clamp(28.0, 64.0);
    let total_rows = files.len();

    let col_width = 220.0;

    let available = ui.available_width() * 0.8;

    ui.allocate_ui_with_layout(
        vec2(col_width, ui.available_height()),
        Layout::top_down(Align::Min),
        |ui| {
            //Creacion de carpetas nuevas
            new_ff_logic(state, ui);

            let mut scroll_offset = state
                .miller_view
                .scroll_offsets
                .get(&col_index)
                .copied()
                .unwrap_or(0.0);

            if let Some(target_row) = state.pending_scroll_to.take()
                && !files.is_empty()
            {
                let target_row = target_row.min(files.len() - 1);
                let row_top = target_row as f32 * row_height;
                let row_bottom = row_top + row_height;

                let viewport_top = scroll_offset;
                let viewport_bottop = scroll_offset + state.row_view.viewport_height;

                if row_top < viewport_top {
                    scroll_offset = row_top;
                } else if row_bottom > viewport_bottop {
                    scroll_offset = row_bottom - state.row_view.viewport_height;
                }
            }

            let scroll_area = ScrollArea::vertical()
                .id_salt(col_id)
                .scroll_source(ScrollSource::MOUSE_WHEEL | ScrollSource::SCROLL_BAR)
                .auto_shrink([false, false])
                .vertical_scroll_offset(scroll_offset);

            let scroll_output =
                scroll_area.show_rows(ui, row_height, total_rows, |ui, row_range| {
                    let mut should_repaint = false;

                    let is_recursive = {
                        let motor = state.motor();
                        let tab = motor.active_tab();
                        tab.sources
                            .iter()
                            .find(|s| s.cwd == col_path)
                            .map(|s| s.is_recursive_active)
                            .unwrap_or(false)
                    };

                    let is_drop_col = state.miller_view.base.drag.drop_col == Some(col_index);

                    // insertar los rangos visibles
                    state
                        .miller_view
                        .visible_ranges
                        .insert(col_index, (row_range.start, row_range.end));

                    let info_snapshot: HashMap<Arc<Path>, ExtendedInfo> = {
                        match state.extended_info_manager.info_map.read() {
                            Ok(map) => row_range
                                .clone()
                                .filter_map(|i| {
                                    let path = &files[i].full_path;
                                    map.peek(path).map(|v| (path.clone(), v.clone()))
                                })
                                .collect::<HashMap<Arc<Path>, ExtendedInfo>>(),
                            Err(_) => HashMap::new(),
                        }
                    };

                    let thumbnail_snapshot: HashMap<Arc<Path>, Arc<Thumbnail>> = {
                        let guard = ui_state.thumbnail_manager.thumb_map.read();
                        row_range
                            .clone()
                            .filter_map(|i| {
                                let p = &files[i].full_path;
                                guard.peek(p).cloned().map(|t| (p.clone(), t))
                            })
                            .collect()
                    };

                    ui_state.color_snapshot = {
                        let color_map = &ui_state.folder_color_manager.cache_manager.color_cache;

                        row_range
                            .clone()
                            .filter_map(|i| {
                                files[i]
                                    .unique_id
                                    .as_ref()
                                    .and_then(|id| color_map.lock().get(id).map(|c| (*id, c.color)))
                            })
                            .collect()
                    };

                    for i in row_range.clone() {
                        let file = &files[i];
                        let is_renaming = state.renaming_file.as_deref() == Some(&file.full_path);

                        if is_renaming {
                            let (rect, _) =
                                ui.allocate_exact_size(vec2(available, row_height), Sense::hover());

                            if i == row_range.start {
                                state.row_view.scroll_area_origin_y =
                                    rect.min.y + state.scroll_offset - (i as f32 * row_height);
                            }

                            render_rename_field(ui, file, state, rect, is_renaming);

                            continue;
                        }

                        let (rect, resp) = ui.allocate_exact_size(
                            vec2(col_width, row_height),
                            Sense::click_and_drag(),
                        );

                        if i == row_range.start {
                            state
                                .miller_view
                                .base
                                .drag
                                .drop_hit
                                .insert(col_index, (i, rect.min.y));
                        }

                        if is_drop_col
                            && state.miller_view.base.drag.is_active()
                            && let Some(target) = state.miller_view.base.drag.drop_target.as_ref()
                            && file.full_path.as_ref() == target.as_ref()
                        {
                            ui.painter().rect_stroke(
                                rect,
                                5.0,
                                Stroke::new(
                                    ctx.theme.global.components_stroke_width,
                                    ctx.theme.global.success(),
                                ),
                                StrokeKind::Middle,
                            );
                        } else if is_drop_col
                            && state.miller_view.base.drag.is_active()
                            && let Some(invalid) = state.miller_view.base.drag.drop_invalid.as_ref()
                            && file.full_path.as_ref() == invalid.as_ref()
                        {
                            ui.painter().rect_stroke(
                                rect,
                                5.0,
                                Stroke::new(
                                    ctx.theme.global.components_stroke_width,
                                    ctx.theme.global.error(),
                                ),
                                StrokeKind::Middle,
                            );
                        }

                        // doble click para abrir files que no sean directorios
                        if resp.double_clicked_by(PointerButton::Primary) && !file.is_dir() {
                            state.open_file(file);
                        }

                        // clicks de selección y navegación
                        if resp.clicked_by(PointerButton::Primary) {
                            if state.im_navigating() {
                                return;
                            }

                            let modifiers = ui.input(|i| i.modifiers);

                            if modifiers.shift {
                                if let Some(anchor) = state.selection_anchor() {
                                    let start = anchor.min(i);
                                    let end = anchor.max(i);
                                    state.select_range(start, end);
                                } else {
                                    state.deselect_all_for(&col_path);
                                    state.resize_selection_for(&col_path, files.len());
                                    state.set_selection_for(&col_path, i, true);
                                    state.set_selection_anchor_for(&col_path, Some(i));
                                }

                                state.set_last_selected_index_for(&col_path, Some(i));
                            } else if modifiers.ctrl {
                                let currently = state.is_selected(i);
                                state.resize_selection_for(&col_path, files.len());
                                state.set_selection_for(&col_path, i, !currently);
                                state.set_selection_anchor_for(&col_path, Some(i));
                                state.set_last_selected_index_for(&col_path, Some(i));
                            } else {
                                state.deselect_all_for(&col_path);
                                state.resize_selection_for(&col_path, files.len());
                                state.set_selection_for(&col_path, i, true);
                                state.set_selection_anchor_for(&col_path, Some(i));
                                state.set_last_selected_index_for(&col_path, Some(i));
                            }

                            if file.is_dir() {
                                // Cargar siguiente columna
                                state.navigate_to_from_col(file.full_path.clone(), col_index);
                                state.miller_view.set_opened(col_index, i);
                            }
                        }

                        let is_opened = state.miller_view.is_opened(col_index, i);

                        let is_selected = state.is_selected_for(&col_path, i);

                        if is_opened || is_selected {
                            let color = if is_opened {
                                color_ops::with_alpha(ctx.palette.accent, 200)
                            } else {
                                color_ops::with_alpha(ctx.palette.accent, 60)
                            };

                            ui.painter().rect_filled(rect, 5.0, color);
                        }

                        // painter del hover
                        if resp.hovered() {
                            ui.set_cursor_icon(CursorIcon::PointingHand);
                            ui.painter().rect_filled(rect, 5.0, ctx.palette.bg_hover);
                        }

                        // interacción por cada row
                        handle_row_interactions(
                            ui,
                            &resp,
                            state,
                            ui_state,
                            rect,
                            RowViewKind::Miller {
                                col_path: &col_path,
                                col_index,
                                file,
                                files,
                                i,
                            },
                            DragOwner::Miller,
                        );

                        let extended = info_snapshot.get(&file.full_path);
                        let git = extended.and_then(|e| e.git_status.as_ref());

                        let is_cut = state.clipboard.is_cutted(&file.full_path).unwrap_or(false);
                        let base_name_color = text_color_for_git(git);
                        let (name_color, icon_tint) = if is_cut {
                            let c = base_name_color;
                            (
                                Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), 180),
                                Color32::from_white_alpha(180),
                            )
                        } else {
                            (base_name_color, Color32::WHITE)
                        };

                        let dot_color = git_dot_color(git);

                        let dot_size = icon_size / 8.0;

                        let icon_spacing = icon_size / 4.0;
                        let left_padding = icon_size / 6.0;

                        // Icono
                        let icon_rect = Rect::from_min_size(
                            pos2(rect.min.x + 4.0, rect.center().y - icon_size / 2.0),
                            vec2(icon_size, icon_size),
                        );

                        if let Some(thumb) = thumbnail_snapshot.get(&file.full_path) {
                            let tex = ui_state
                                .thumb_texture_cache
                                .entry(file.full_path.to_owned())
                                .or_insert_with_key(|path| {
                                    let color_image = ColorImage::from_rgba_unmultiplied(
                                        [thumb.width as usize, thumb.height as usize],
                                        &thumb.pixels,
                                    );

                                    should_repaint = true;

                                    ui.load_texture(
                                        format!("thumb:{}", path.to_string_lossy()),
                                        color_image,
                                        TextureOptions::LINEAR,
                                    )
                                });

                            ui.painter().image(
                                tex.id(),
                                icon_rect,
                                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                                icon_tint,
                            );
                        } else if ui_state
                            .newly_calculated_thumbnails
                            .contains(&file.full_path)
                        {
                            should_repaint = true;
                        } else {
                            let snapshot_color = file
                                .unique_id
                                .as_ref()
                                .and_then(|id| ui_state.color_snapshot.get(id))
                                .copied();

                            let (icon_name, icon_bytes, color) = resolve_icon(file, snapshot_color);

                            let normalized_color = ensure_min_lightness(color);

                            ui.draw_icon((&icon_name, icon_bytes))
                                .id(format!("icon_{i}"))
                                .size(Vec2::splat(icon_size))
                                .tint(normalized_color)
                                .show_at(icon_rect);
                        }

                        if let Some(dot) = dot_color {
                            let dot_center = pos2(
                                rect.min.x
                                    + left_padding
                                    + icon_size
                                    + icon_spacing
                                    + dot_size / 2.0,
                                rect.center().y,
                            );

                            ui.painter().circle_filled(dot_center, 3.5, dot);
                            let dot_rect =
                                Rect::from_center_size(dot_center, vec2(dot_size, dot_size));
                            if let Some(git_status) = git {
                                let label = match git_status {
                                    GitStatus::Modified => ctx.i18n.t("git_status.modified"),
                                    GitStatus::Staged => ctx.i18n.t("git_status.staged"),
                                    GitStatus::Untracked => ctx.i18n.t("git_status.untracked"),
                                    GitStatus::Ignored => ctx.i18n.t("git_status.ignored"),
                                    GitStatus::Conflict => ctx.i18n.t("git_status.conflict"),
                                    GitStatus::Deleted => ctx.i18n.t("git_status.deleted"),
                                    GitStatus::Clean => ctx.i18n.t("git_status.clean"),
                                };
                                ui.interact(dot_rect, ui.id().with(("dot", i)), Sense::hover())
                                    .on_hover_text(label);
                            }
                        }

                        // Nombre
                        let name_font_size = (icon_size / 2.0 * 1.2).clamp(13.0, 25.0);

                        // muestra la ruta o el nombre dependiendo del modod de búsqueda
                        let display_name: Cow<str> = if is_recursive {
                            file.full_path
                                .strip_prefix(state.cwd())
                                .unwrap_or(&file.full_path)
                                .to_string_lossy()
                        } else {
                            Cow::Borrowed(&file.name)
                        };

                        let name_start_x = icon_rect.max.x + 15.0;
                        let name_end_x = rect.max.x - 16.0; // espacio para chevron
                        let name_rect = Rect::from_min_max(
                            pos2(name_start_x, rect.min.y),
                            pos2(name_end_x, rect.max.y),
                        );

                        let name_galley = ui.fonts_mut(|f| {
                            f.layout_no_wrap(
                                display_name.to_string(),
                                FontId::proportional(name_font_size),
                                name_color,
                            )
                        });

                        ui.painter().with_clip_rect(name_rect).galley(
                            pos2(name_start_x, rect.center().y - name_galley.size().y / 2.0),
                            name_galley,
                            ensure_min_lightness(name_color),
                        );

                        // Chevron para directorios
                        if file.is_dir() {
                            ui.painter().text(
                                rect.right_center() - vec2(8.0, 0.0),
                                Align2::RIGHT_CENTER,
                                "›",
                                FontId::proportional(14.0),
                                ctx.palette.fg_primary,
                            );
                        }
                    }

                    // Context menu
                    ui_state.with_context_menu(|menu| match menu.kind {
                        ContextMenuKind::FileNormal => {
                            if menu.target_col == Some(col_index) {
                                menu.file_context_menu(ui, state);
                            }
                        }
                        ContextMenuKind::FileTrash => menu.file_context_menu_in_trash(ui, state),
                        _ => {}
                    });

                    if ui_state.needs_repaint || should_repaint {
                        ui_state.needs_repaint = false;
                    }

                    if !ui_state.newly_calculated_thumbnails.is_empty() {
                        ui_state.newly_calculated_thumbnails.clear();
                    }
                });

            state
                .miller_view
                .scroll_offsets
                .insert(col_index, scroll_output.state.offset.y);
        },
    );
}
