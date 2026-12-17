use egui::{Id, Key, PointerButton, Pos2, Rect, Response, Ui};
use std::{path::Path, sync::Arc};
use tracing::info;

use crate::{
    core::{
        blaze_state::{BlazeCoreState, state_structs::DragOwner},
        files::blaze_motor::motor_structs::FileEntry,
        runtime::{
            bus_structs::{SureTo, UiEvent},
            event_bus::with_event_bus,
        },
        system::trash_manager::manager::get_backend,
    },
    ui::{
        blaze_ui_state::BlazeUiState, custom_components::text_edit::BlazeTextEdit,
        modules::custom_context_menu::context_state::ContextMenuKind,
    },
};

pub enum RowViewKind<'a> {
    Flat {
        cwd: &'a Arc<Path>,
        content_rect: Rect,
        use_interact_pos: bool,
        menu_source_path: bool,
        i: usize,
        file: &'a Arc<FileEntry>,
        files: &'a [Arc<FileEntry>],
    },
    Miller {
        col_path: &'a Arc<Path>,
        col_index: usize,
        i: usize,
        file: &'a Arc<FileEntry>,
        files: &'a [Arc<FileEntry>],
    },
}

impl RowViewKind<'_> {
    fn file(&self) -> &Arc<FileEntry> {
        match self {
            Self::Flat { file, .. } => file,
            Self::Miller { file, .. } => file,
        }
    }

    fn files(&self) -> &[Arc<FileEntry>] {
        match self {
            Self::Flat { files, .. } => files,
            Self::Miller { files, .. } => files,
        }
    }

    fn index(&self) -> usize {
        match self {
            Self::Flat { i, .. } => *i,
            Self::Miller { i, .. } => *i,
        }
    }

    fn path(&self) -> &Arc<Path> {
        match self {
            Self::Flat { cwd, .. } => cwd,
            Self::Miller { col_path, .. } => col_path,
        }
    }

    fn source_col(&self) -> Option<usize> {
        match self {
            Self::Flat { .. } => None,
            Self::Miller { col_index, .. } => Some(*col_index),
        }
    }

    fn pointer_pos(&self, ui: &Ui) -> Option<Pos2> {
        match self {
            Self::Flat {
                use_interact_pos: true,
                ..
            } => ui.input(|i| i.pointer.interact_pos()),
            _ => ui.input(|i| i.pointer.hover_pos()),
        }
    }

    fn drop_allowed(&self, pos: Option<Pos2>) -> bool {
        match (self, pos) {
            (Self::Flat { content_rect, .. }, Some(p)) => {
                p.x <= content_rect.min.x + content_rect.width() * 0.80
            }
            (Self::Flat { .. }, None) => false,
            (Self::Miller { .. }, _) => true,
        }
    }
}

pub fn handle_row_interactions(
    ui: &mut Ui,
    response: &Response,
    state: &mut BlazeCoreState,
    ui_state: &mut BlazeUiState,
    rect: Rect,
    kind: RowViewKind<'_>,
    drag_owner: DragOwner,
) {
    let path = kind.path();

    //Habilitar seleccion con rueda de ratón
    let middle_clicked = ui.input(|i| {
        i.pointer.button_pressed(PointerButton::Middle)
            && i.pointer
                .hover_pos()
                .map(|p| rect.contains(p))
                .unwrap_or(false)
    });

    if middle_clicked {
        state.resize_selection_for(path, kind.files().len());
        let currently = state.is_selected_for(path, kind.index());
        state.set_selection_for(path, kind.index(), !currently);
        state.set_last_selected_index_for(path, Some(kind.index()));

        if kind.file().is_dir() {
            state.add_tab_from_file(&kind.file().full_path);
        }
    }

    if response.drag_started_by(PointerButton::Primary) {
        if !state.is_selected_for(path, kind.index()) {
            state.deselect_all_for(path);
            state.resize_selection_for(path, kind.files().len());
            state.set_selection_for(path, kind.index(), true);
            state.set_selection_anchor_for(path, Some(kind.index()));
            state.set_last_selected_index_for(path, Some(kind.index()));
        }

        let sources: Vec<Arc<Path>> = state
            .get_selected_paths_for(path, kind.files())
            .into_iter()
            .map(|(_, p)| p)
            .collect();

        state.drag_mut(drag_owner).start(kind.source_col(), sources);
    }

    if response.dragged_by(PointerButton::Primary) {
        state.drag_mut(drag_owner).ghost_pos = kind.pointer_pos(ui);
    }

    if response.drag_stopped() && state.drag_mut(drag_owner).is_active() {
        let pos = kind.pointer_pos(ui);
        state.drag_mut(drag_owner).ghost_pos = None;

        let (target, invalid) = state.drag_mut(drag_owner).take_drop();
        let drop_col = state.drag_mut(drag_owner).drop_col;

        state.drag_mut(drag_owner).reset();

        if let Some(bad) = invalid {
            info!("No es posible mover a {:?}", bad);
        } else {
            let fallback = match kind {
                RowViewKind::Flat { cwd, .. } if kind.drop_allowed(pos) => Some(cwd.clone()),
                RowViewKind::Miller { col_path, .. } => drop_col.map(|c| {
                    state
                        .miller_view
                        .columns
                        .get(c)
                        .cloned()
                        .unwrap_or_else(|| col_path.clone())
                }),
                _ => None,
            };

            if let Some(dest) = target.or(fallback) {
                let sources = state.get_selected_paths_for(path, kind.files());
                let already_there = sources
                    .iter()
                    .all(|(_, p)| p.parent().is_some_and(|par| *par == *dest));

                if !already_there {
                    let tab_id = state.active_id();
                    let dispatcher = with_event_bus(|e| e.dispatcher(tab_id));

                    dispatcher
                        .send(UiEvent::SureTo(SureTo::SureToMove {
                            files: sources,
                            dest,
                            is_copy: ui.input(|i| i.modifiers.ctrl),
                        }))
                        .ok();
                }
            }
        }
    }

    if response.secondary_clicked() {
        state.resize_selection_for(path, kind.files().len());

        if ui.input(|i| i.modifiers.ctrl) {
            let currently = state.is_selected_for(path, kind.index());
            state.set_selection_for(path, kind.index(), !currently);
            state.set_last_selected_index_for(path, Some(kind.index()));
        } else if !state.is_selected_for(path, kind.index()) {
            state.deselect_all_for(path);
            state.resize_selection_for(path, kind.files().len());
            state.set_selection_for(path, kind.index(), true);
            state.set_last_selected_index_for(path, Some(kind.index()));
        }
    }

    let current_cwd = state.cwd();
    let is_in_trash = get_backend().etched_in_trash_path(&current_cwd);

    if response.secondary_clicked() {
        let tab_id = state.active_id();
        let dispatcher = with_event_bus(|e| e.dispatcher(tab_id));
        let ctx = &mut ui_state.context_menu_state;

        ctx.handle_response(response);
        ctx.target_sender = Some(dispatcher);
        ctx.kind = if is_in_trash {
            ContextMenuKind::FileTrash
        } else {
            ContextMenuKind::FileNormal
        };

        if !is_in_trash {
            ctx.target_file = Some(kind.file().clone());
        }

        match kind {
            RowViewKind::Miller { col_index, .. } => {
                ctx.target_col = Some(col_index);
                ctx.target_row_col = Some(kind.index());
                ctx.source_path = Some(current_cwd.clone());
            }
            RowViewKind::Flat {
                cwd,
                menu_source_path: true,
                ..
            } => ctx.source_path = Some(cwd.clone()),
            RowViewKind::Flat { .. } => {}
        }
    }
}

pub fn new_ff_logic(state: &mut BlazeCoreState, ui: &mut Ui) {
    if let Some(item_type) = state.creating_new.clone() {
        let creating_new_id = Id::new("creating_new");

        ui.horizontal(|ui| {
            let response =
                ui.add(BlazeTextEdit::singleline(&mut state.new_item_buffer).id(creating_new_id));

            if !state.focus_requested {
                response.request_focus();
                state.focus_requested = true;
            }

            if ui.input(|i| i.key_pressed(Key::Enter)) && !state.new_item_buffer.trim().is_empty() {
                state.create_new(item_type);
                state.creating_new = None;
                state.refresh();
                state.focus_requested = false;
            }

            if ui.input(|i| i.key_pressed(Key::Escape))
                || (response.lost_focus() && !ui.input(|i| i.key_pressed(Key::Enter)))
            {
                state.creating_new = None;
                state.focus_requested = false;
            }
        });
    }
}
