use std::{cell::Cell, path::Path, sync::Arc};

use crate::{
    core::{
        blaze_state::BlazeCoreState,
        bootstrap::configs::{
            config_manager::with_configs, platform::linux::conf_structs::OrderingMode,
        },
        system::{
            clipboard::global_clipboard::TOKIO_RUNTIME,
            knowndirs::knowndirs_manager::KnownDirsManager,
            trash_manager::manager::{TrashDestination, get_backend},
        },
    },
    ui::{
        blaze_ui_state::BlazeUiState,
        custom_components::UiExt,
        icons_cache::icons,
        modules::{
            custom_context_menu::context_state::ContextMenuKind,
            sidebar_left_component::sidebar_components::{
                render_drives_button, render_header_text, render_local_buttons, render_separator,
            },
        },
        themes::{platform::structs::BlazeAppTheme, theme_manager::with_theme},
    },
};
use egui::{
    Align, Area, CornerRadius, Frame, Id, Label, Layout, Margin, Panel, Rect, RichText, ScrollArea,
    Sense, Stroke, Ui, pos2, scroll_area::ScrollBarVisibility, vec2,
};

use crate::ui::modules::sidebar_left_component::leftbar_state::{
    MIN_PANEL_WIDTH_TOLERANCE, PANEL_TAB_WIDTH,
};

fn render_expanded_panel(
    ui: &mut Ui,
    state: &mut BlazeCoreState,
    ui_state: &mut BlazeUiState,
    current_order: OrderingMode,
) {
    let current_theme = with_theme(|t| t.current());
    let palette = current_theme.sidebar_left.palette(&current_theme.global);
    let i18n = with_configs(|c| c.get_i18n());

    let custom_frame = Frame::NONE
        .fill(current_theme.global.bg_main())
        .inner_margin(Margin {
            left: 15,
            right: 0,
            top: 10,
            bottom: 10,
        });

    let left_response = Panel::left("LeftSidePanel")
        .show_separator_line(false)
        .min_size(PANEL_TAB_WIDTH)
        .max_size(400.0)
        .default_size(current_order.leftpanel_state.width)
        .resizable(true)
        .frame(custom_frame)
        .show(ui, |ui| {
            ui.with_layout(Layout::left_to_right(Align::Min), |ui| {
                Frame::new()
                    .inner_margin(Margin::symmetric(10, 4))
                    .show(ui, |ui| {
                        let (blaze_icon, bytes) = ("blaze-logo", icons::LOGO_BLAZEPILOT);

                        let icon_size = vec2(25.0, 25.0);

                        ui.draw_icon((blaze_icon, bytes))
                            .size(icon_size)
                            .tint(current_theme.sidebar_left.accent())
                            .show();

                        ui.add(
                            Label::new(
                                RichText::new("BlazePilot")
                                    .strong()
                                    .size(18.0)
                                    .color(current_theme.global.text_primary()),
                            )
                            .selectable(false),
                        );
                    });
            });

            Frame::NONE
                .inner_margin(egui::Margin::same(10))
                .fill(current_theme.sidebar_left.bg_panel())
                .corner_radius(CornerRadius::same(20))
                .stroke(Stroke {
                    width: current_theme.global.panel_stroke_width,
                    color: palette.border_panel,
                })
                .show(ui, |ui| {
                    ui.set_height(ui.available_height());

                    ScrollArea::vertical()
                        .scroll_bar_visibility(ScrollBarVisibility::AlwaysHidden)
                        .show(ui, |ui| {
                            render_header_text(&i18n.t("left_sidebar.locals"), ui);

                            ui.add_space(10.0);

                            let kdm = KnownDirsManager::get();
                            let mut dirs = kdm.sidebar_dirs();

                            let Some(trash) =
                                get_backend().get_trash_files(&TrashDestination::Home).ok()
                            else {
                                return;
                            };

                            dirs.push(("trash", i18n.t("left_sidebar.trash"), &trash));

                            for (key, label, path) in dirs {
                                if path.exists() {
                                    render_local_buttons(key, &label, path.to_owned(), state, ui);
                                }
                            }

                            ui.add_space(20.0);
                            render_separator(ui, palette.border_panel);

                            ui.add_space(10.0);
                            render_header_text(&i18n.t("left_sidebar.disks"), ui);
                            ui.add_space(10.0);

                            let manager = state.motor.borrow_mut().disk_manager.clone();
                            let cached = state.cached_disks.clone();

                            let should_spawn = {
                                let mut cache = cached.lock();
                                if (cache.dirty_flag() || cache.is_cache_empty())
                                    && !cache.is_scanning()
                                {
                                    cache.set_is_scanning(true);
                                    true
                                } else {
                                    false
                                }
                            };

                            if should_spawn {
                                let cached_clone = cached.clone();
                                TOKIO_RUNTIME.spawn(async move {
                                    let mut manager = manager.lock().await;
                                    let drives = manager.load_disks().await;

                                    let mut cache = cached_clone.lock();
                                    cache.replace_disks(drives);
                                    cache.set_is_scanning(false);
                                    cache.set_dirty_flag(false);
                                });
                                ui.request_repaint();
                            }

                            let drives = {
                                let guard = cached.lock();
                                guard.get_disk().clone()
                            };

                            if !drives.is_empty() {
                                let action: Cell<Option<Arc<Path>>> = Cell::new(None);

                                ui.vertical(|ui| {
                                    for drive in drives {
                                        render_drives_button(ui, &drive, ui_state, |path| {
                                            action.set(Some(path));
                                        });
                                        ui.add_space(2.0);
                                    }
                                });

                                if let Some(path) = action.take() {
                                    state.navigate_to(path);
                                }
                            }

                            let mut ctx_menu = std::mem::take(&mut ui_state.context_menu_state);

                            if ctx_menu.kind == ContextMenuKind::DrivesPanel {
                                ctx_menu.render_drives_context(ui, state)
                            }

                            ui_state.context_menu_state = ctx_menu;
                        });
                });
        })
        .response;

    let stroke_total = 3.0 * current_theme.global.panel_stroke_width;

    let min_width = MIN_PANEL_WIDTH_TOLERANCE + stroke_total;

    let rect_width = left_response.rect.width();
    let prev_width = current_order.leftpanel_state.width;
    let was_open = prev_width >= min_width;
    let is_growing = rect_width > prev_width;

    if rect_width < min_width {
        if was_open && !is_growing {
            with_configs(|c| {
                let mut o = c.get_ordering_mode();
                o.leftpanel_state.collapsed = true;
                c.set_ordering_mode(o);
            });
        } else if is_growing {
            with_configs(|c| {
                let mut o = c.get_ordering_mode();
                o.leftpanel_state.collapsed = false;
                o.leftpanel_state.width = min_width;
                c.set_ordering_mode(o);
            })
        }
    } else {
        with_configs(|c| {
            let mut o = c.get_ordering_mode();
            o.leftpanel_state.width = rect_width;
            o.leftpanel_state.collapsed = false;
            c.set_ordering_mode(o);
        });
    }
}

fn render_collapsed_tab(ui: &mut Ui, current_theme: Arc<BlazeAppTheme>) {
    let palette = current_theme.sidebar_left.palette(&current_theme.global);
    let area_id = Id::new("left_tab");
    let hover_state_id = Id::new("left_tab_hover_state");

    let mut is_hovered = ui.data(|data| data.get_temp::<bool>(hover_state_id).unwrap_or(false));

    Panel::left("left_panel_tab")
        .exact_size(PANEL_TAB_WIDTH)
        .resizable(false)
        .show_separator_line(false)
        .show(ui, |ui| {
            let rect: Rect = ui.max_rect();
            let area_height = 20.0;

            let visual_pos = pos2(rect.left() - 2.0, rect.center().y - area_height / 2.0);

            let area_response = Area::new(area_id)
                .fixed_pos(visual_pos)
                .sense(Sense::all())
                .show(ui, |ui| {
                    let area_rect = ui.max_rect();
                    let frame_width = if is_hovered { 20.0 } else { 5.0 };

                    Frame::NONE
                        .inner_margin(Margin::same(10))
                        .fill(if is_hovered {
                            palette.bg_hover
                        } else {
                            palette.bg_panel
                        })
                        .stroke(Stroke::new(
                            current_theme.global.panel_stroke_width,
                            palette.border_panel,
                        ))
                        .corner_radius(CornerRadius::same(20))
                        .show(ui, |ui| {
                            ui.set_width(frame_width);
                            ui.set_height(area_height / 2.0);

                            let area_center = area_rect.center();
                            let icon_size = vec2(18.0, 18.0);
                            let t_icon_rect = Rect::from_center_size(area_center, icon_size);

                            let (icon_n, icon_b) = ("left_sidebar", icons::ICON_SIDEBAR_LEFT);

                            ui.draw_icon((icon_n, icon_b))
                                .size(icon_size)
                                .tint(if is_hovered {
                                    palette.icon_hover
                                } else {
                                    palette.icon_secondary
                                })
                                .show_at(t_icon_rect);
                        });
                })
                .response;

            if area_response.clicked() {
                with_configs(|c| {
                    let mut current_ordering = c.get_ordering_mode();
                    current_ordering.leftpanel_state.collapsed = false;
                    c.set_ordering_mode(current_ordering);
                });
            }

            let new_hovered = area_response.hovered();

            if new_hovered != is_hovered {
                is_hovered = new_hovered;
                ui.data_mut(|data| {
                    data.insert_temp(hover_state_id, is_hovered);
                });
            }
        });
}

pub fn sidebar_left_component(
    ui: &mut Ui,
    state: &mut BlazeCoreState,
    ui_state: &mut BlazeUiState,
) {
    let current_theme = with_theme(|t| t.current());
    let current_order = with_configs(|c| c.get_ordering_mode());

    if current_order.leftpanel_state.collapsed {
        render_collapsed_tab(ui, current_theme);
    } else {
        render_expanded_panel(ui, state, ui_state, current_order);
    }
}
