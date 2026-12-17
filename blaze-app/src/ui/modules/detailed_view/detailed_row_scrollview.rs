use crate::{
    core::{
        blaze_state::{BlazeCoreState, state_structs::DragOwner},
        bootstrap::{
            Translate,
            configs::{
                config_manager::with_configs,
                platform::linux::conf_structs::{
                    DetailedColumn, OrderingDirection, OrderingKind, OrderingMode,
                },
            },
        },
        files::{blaze_motor::motor_structs::FileEntry, file_extension::StrExtension},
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
                sort_header::{resize_handle, sort_button},
                view_context::ViewContext,
            },
            utilities::{ensure_min_lightness, git_dot_color, resolve_icon, text_color_for_git},
        },
        themes::platform::color_ops,
    },
    utils::formating::{format_date, format_size},
};
use egui::{
    Color32, ColorImage, CursorIcon, FontId, PointerButton, Rect, ScrollArea, Sense, Stroke,
    StrokeKind, TextureOptions, Ui, Vec2, pos2, scroll_area::ScrollSource, vec2,
};
use std::{borrow::Cow, collections::HashMap, path::Path, sync::Arc};

fn col_sort_label(
    col: &DetailedColumn,
    order: &OrderingMode,
    i18n: &Arc<dyn Translate>,
) -> Box<str> {
    let (kind, dir) = (order.kind, order.direction);
    let arrow = match dir {
        OrderingDirection::Asc => "↑",
        OrderingDirection::Desc => "↓",
    };

    let base = match col {
        DetailedColumn::Name => i18n.t("tools.name"),
        DetailedColumn::Size => i18n.t("tools.size"),
        DetailedColumn::Extension => i18n.t("tools.extension"),
        DetailedColumn::Modified => i18n.t("tools.modified"),
        DetailedColumn::Created => i18n.t("tools.created"),
        DetailedColumn::Accessed => i18n.t("tools.accessed"),
        DetailedColumn::Owner => i18n.t("tools.owner"),
        DetailedColumn::Group => i18n.t("tools.group"),
        DetailedColumn::Permissions => i18n.t("tools.permissions"),
        DetailedColumn::Dimensions => i18n.t("tools.dimensions"),
        DetailedColumn::SymlinkTarget => i18n.t("tools.symlink"),
    };

    let ordering_kind = col_ordering_kind(col);
    if ordering_kind == Some(kind) {
        format!("{}{}", base, arrow).into()
    } else {
        base
    }
}

fn col_ordering_kind(col: &DetailedColumn) -> Option<OrderingKind> {
    match col {
        DetailedColumn::Name => Some(OrderingKind::Name),
        DetailedColumn::Size => Some(OrderingKind::Size),
        DetailedColumn::Modified => Some(OrderingKind::Date),
        _ => None,
    }
}

pub fn render_detailed_row_scrollview(
    ui: &mut Ui,
    files: &[Arc<FileEntry>],
    state: &mut BlazeCoreState,
    ui_state: &mut BlazeUiState,
    row_height: f32,
    total_rows: usize,
    content_rect: Rect,
    ctx: &ViewContext,
) {
    let icon_size = state.row_view.icon_size;

    ui_state.evict_thumbnail_cache_if_dir_changed(&state.cwd());
    ui_state.enforce_texture_cache_limit(500);

    let current_order = with_configs(|c| c.get_ordering_mode());

    // --- Header ---
    let detailed_columns_configs = with_configs(|c| c.get_detailed_view_config());
    let columns = &detailed_columns_configs.visible_columns;
    let available = ui.available_width() * 0.8;

    let other_cols_totals: f32 = columns
        .iter()
        .filter(|c| **c != DetailedColumn::Name)
        .map(|c| {
            let id = ui.id().with(format!("col_{:?}", c));
            ui.data(|d| d.get_temp(id).unwrap_or(c.default_width()))
                .max(c.min_width())
        })
        .sum();

    let name_id = ui.id().with("col_Name");
    let name_w: f32 = ui
        .data(|d| d.get_temp(name_id).unwrap_or(available - other_cols_totals))
        .max(DetailedColumn::Name.min_width());

    let header_height = 24.0;
    let (header_rect, _) = ui.allocate_exact_size(vec2(available, header_height), Sense::hover());

    let painter = ui.painter_at(header_rect);
    painter.rect_filled(header_rect, 0.0, Color32::TRANSPARENT);

    let handle_w = 4.0;
    let mut c_x = header_rect.min.x;

    for col in columns.iter() {
        let col_id = ui.id().with(format!("col_{:?}", col));

        let col_w = if *col == DetailedColumn::Name {
            name_w
        } else {
            let id = ui.id().with(format!("col_{:?}", col));
            ui.data(|d| d.get_temp(id).unwrap_or(col.default_width()))
                .max(col.min_width())
        };

        let btn_rect =
            Rect::from_min_size(pos2(c_x, header_rect.min.y), vec2(col_w, header_height));

        c_x += col_w;

        if let Some(kind) = col_ordering_kind(col) {
            let label = col_sort_label(col, &current_order, &ctx.i18n);
            sort_button(
                ui,
                state,
                &ctx,
                btn_rect,
                label.into(),
                kind,
                &current_order,
            );
        } else {
            let label = col_sort_label(col, &current_order, &ctx.i18n);
            ui.put(
                btn_rect,
                egui::Button::new(
                    egui::RichText::new(label)
                        .size(11.0)
                        .color(ctx.palette.fg_primary),
                )
                .fill(ctx.palette.bg_panel)
                .stroke(egui::Stroke::NONE)
                .frame(true),
            );
        };

        let handle_rect = Rect::from_min_size(
            pos2(c_x - handle_w / 2.0, header_rect.min.y),
            vec2(handle_w, header_height),
        );

        if let Some(new_w) = resize_handle(
            ui,
            &painter,
            &ctx,
            handle_rect,
            ui.id().with(("resize_handle", col_id)),
            col_w,
            col.min_width(),
        ) {
            ui.data_mut(|d| d.insert_temp(col_id, new_w));
        }
    }

    let col_widths: Vec<(DetailedColumn, f32)> = columns
        .iter()
        .map(|col| {
            let width = if *col == DetailedColumn::Name {
                name_w
            } else {
                let id = ui.id().with(format!("col_{:?}", col));
                ui.data(|d| d.get_temp(id).unwrap_or(col.default_width()))
                    .max(col.min_width())
            };
            (col.clone(), width)
        })
        .collect();

    //Creacion de carpetas nuevas
    new_ff_logic(state, ui);

    if let Some(target_row) = state.pending_scroll_to.take()
        && !files.is_empty()
    {
        let target_row = target_row.min(files.len() - 1);
        let row_top = target_row as f32 * row_height;
        let row_bottom = row_top + row_height;

        let viewport_top = state.scroll_offset;
        let viewport_bottop = state.scroll_offset + state.row_view.viewport_height;

        if row_top < viewport_top {
            state.scroll_offset = row_top;
        } else if row_bottom > viewport_bottop {
            state.scroll_offset = row_bottom - state.row_view.viewport_height;
        }
    }

    let scroll_area = ScrollArea::vertical()
        .scroll_source(ScrollSource::MOUSE_WHEEL | ScrollSource::SCROLL_BAR)
        .auto_shrink([false, false])
        .vertical_scroll_offset(state.scroll_offset);

    let scroll_output = scroll_area.show_rows(ui, row_height, total_rows, |ui, row_range| {
        let mut should_repaint = false;

        let is_recursive = {
            let motor = state.motor();
            let tab = motor.active_tab();
            tab.sources
                .iter()
                .find(|s| s.cwd == state.cwd())
                .map(|s| s.is_recursive_active)
                .unwrap_or(false)
        };

        ui.spacing_mut().item_spacing.y = 0.0;

        state.row_view.first_visible = row_range.start;
        state.row_view.last_visible = row_range.end;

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

        for i in row_range.clone() {
            let file = &files[i];
            let is_renaming = state.renaming_file.as_deref() == Some(&file.full_path);

            if is_renaming {
                let (rect, _) = ui.allocate_exact_size(vec2(available, row_height), Sense::hover());

                if i == row_range.start {
                    state.row_view.scroll_area_origin_y =
                        rect.min.y + state.scroll_offset - (i as f32 * row_height);
                }

                render_rename_field(ui, file, state, rect, is_renaming);
                continue;
            }

            let (rect, response) =
                ui.allocate_exact_size(vec2(available, row_height), Sense::click_and_drag());

            // --- Corrección de la rubberband ---
            if i == row_range.start {
                state.row_view.scroll_area_origin_y =
                    rect.min.y + state.scroll_offset - (i as f32 * row_height);
            }

            // --- Selección y hover ---
            if response.hovered() {
                ui.set_cursor_icon(CursorIcon::PointingHand);
                ui.painter().rect_filled(rect, 5.0, ctx.palette.bg_hover);
            }

            if state.is_selected(i) {
                let selection = color_ops::with_alpha(ctx.palette.accent, 60);
                ui.painter().rect_filled(rect, 5.0, selection);
            }

            // Drop target highlight
            if let Some(ref target) = state.row_view.drag.drop_target.clone() {
                if *file.full_path == **target {
                    ui.painter().rect_stroke(
                        rect,
                        5.0,
                        Stroke::new(
                            ctx.theme.global.components_stroke_width,
                            ctx.theme.global.success(),
                        ),
                        StrokeKind::Middle,
                    );
                }
            } else if let Some(ref target_invalid) = state.row_view.drag.drop_invalid.clone()
                && *file.full_path == **target_invalid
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

            // Lógica de interacción
            handle_row_interactions(
                ui,
                &response,
                state,
                ui_state,
                rect,
                RowViewKind::Flat {
                    cwd: &state.cwd(),
                    content_rect,
                    use_interact_pos: false,
                    menu_source_path: true,
                    file,
                    files,
                    i,
                },
                DragOwner::Row,
            );

            // clicks y selección
            if response.double_clicked_by(PointerButton::Primary) {
                if file.is_dir() {
                    state.navigate_to(file.full_path.to_owned());
                    state.deselect_all();
                    state.resize_selection(files.len());
                } else {
                    state.open_file(file);
                }
            }

            if response.clicked_by(PointerButton::Primary) {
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
                        state.deselect_all();
                        state.resize_selection(files.len());
                        state.set_selection(i, true);
                        state.set_selection_anchor(Some(i));
                    }

                    state.set_last_selected_index(Some(i));
                } else if modifiers.ctrl {
                    let currently = state.is_selected(i);
                    state.resize_selection(files.len());
                    state.set_selection(i, !currently);
                    state.set_selection_anchor(Some(i));
                    state.set_last_selected_index(Some(i));
                } else {
                    state.deselect_all();
                    state.resize_selection(files.len());
                    state.set_selection(i, true);
                    state.set_selection_anchor(Some(i));
                    state.set_last_selected_index(Some(i));
                }
            }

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

            let mut cell_x = rect.min.x;

            for (col, col_w) in col_widths.iter() {
                let cell_rect =
                    Rect::from_min_max(pos2(cell_x, rect.min.y), pos2(cell_x + col_w, rect.max.y));

                let text_color = ctx.palette.fg_primary;

                if *col == DetailedColumn::Name {
                    let dot_size = icon_size / 8.0;
                    let icon_spacing = icon_size / 4.0;
                    let left_padding = icon_size / 6.0;
                    let name_start_x =
                        cell_rect.min.x + left_padding + icon_size + dot_size + icon_spacing * 2.0;

                    let icon_rect = Rect::from_min_size(
                        pos2(
                            cell_rect.min.x + left_padding,
                            rect.center().y - icon_size / 2.0,
                        ),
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

                    let dot_center = pos2(
                        rect.min.x + left_padding + icon_size + icon_spacing + dot_size / 2.0,
                        rect.center().y,
                    );
                    if let Some(dot) = dot_color {
                        ui.painter().circle_filled(dot_center, 3.5, dot);
                        let dot_rect = Rect::from_center_size(dot_center, vec2(dot_size, dot_size));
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

                    let name_font_size = (icon_size / 2.0 * 1.2).clamp(13.0, 25.0);

                    let display_name: Cow<str> = if is_recursive {
                        file.full_path
                            .strip_prefix(state.cwd())
                            .unwrap_or(&file.full_path)
                            .to_string_lossy()
                    } else {
                        Cow::Borrowed(&file.name)
                    };

                    let name_galley = ui.fonts_mut(|f| {
                        f.layout_no_wrap(
                            display_name.to_string(),
                            FontId::proportional(name_font_size),
                            name_color,
                        )
                    });

                    ui.painter().with_clip_rect(cell_rect).galley(
                        pos2(name_start_x, rect.center().y - name_galley.size().y / 2.0),
                        name_galley,
                        ensure_min_lightness(name_color),
                    );
                } else {
                    let text = match col {
                        DetailedColumn::Size => {
                            let display_size = if file.is_dir() {
                                state
                                    .sizer_manager
                                    .cache_manager
                                    .get_cached_size(&file.full_path)
                            } else {
                                Some(file.size)
                            };

                            match display_size {
                                None => "...",
                                Some(0) if file.is_dir() => "-",
                                Some(s) => &format_size(s),
                            }
                        }
                        DetailedColumn::Modified => &format_date(file.modified),
                        DetailedColumn::Created => &format_date(file.created),
                        DetailedColumn::Accessed => &format_date(file.accessed),
                        DetailedColumn::Extension if file.is_dir() => "",
                        DetailedColumn::Extension => file.extension.extension(),
                        DetailedColumn::Owner => &extended
                            .and_then(|e| e.owner.clone())
                            .unwrap_or("...".to_owned()),
                        DetailedColumn::Group => &extended
                            .and_then(|e| e.group_name.clone())
                            .unwrap_or("...".to_owned()),
                        DetailedColumn::Permissions => {
                            #[cfg(unix)]
                            {
                                &format!("{}", file.permissions)
                            }
                            #[cfg(windows)]
                            {
                                &format!("{}", file.attributes)
                            }
                        }
                        DetailedColumn::Dimensions => &extended
                            .and_then(|e| e.dimensions)
                            .map(|(w, h)| format!("{}×{}", w, h))
                            .unwrap_or("_".to_owned()),
                        DetailedColumn::SymlinkTarget => &extended
                            .and_then(|e| e.symlink_target.clone())
                            .map(|p| p.display().to_string())
                            .unwrap_or("...".to_owned()),
                        DetailedColumn::Name => unreachable!(),
                    };

                    let font_size = (icon_size / 2.0 * 1.2).clamp(12.0, 24.0);
                    let galley = ui.fonts_mut(|f| {
                        f.layout_no_wrap(
                            text.to_owned(),
                            FontId::proportional(font_size),
                            text_color,
                        )
                    });

                    ui.painter().with_clip_rect(cell_rect).galley(
                        pos2(
                            cell_rect.min.x + 4.0,
                            cell_rect.center().y - galley.size().y / 2.0,
                        ),
                        galley,
                        text_color,
                    );
                }
                cell_x += col_w;
            }
        }

        // Context menu
        ui_state.with_context_menu(|menu| match menu.kind {
            ContextMenuKind::BackgroundNormal => menu.background_context_menu(ui, state),
            ContextMenuKind::BackgroundTrash => menu.background_context_menu_in_trash(ui, state),
            _ => {}
        });

        if ui_state.needs_repaint || should_repaint {
            ui_state.needs_repaint = false;
        }

        if !ui_state.newly_calculated_thumbnails.is_empty() {
            ui_state.newly_calculated_thumbnails.clear();
        }
    });

    if !state.rubber_band.is_rubber_banding {
        state.scroll_offset = scroll_output.state.offset.y;
    }

    state.row_view.viewport_height = scroll_output.inner_rect.height();
}
