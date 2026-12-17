use crate::{
    core::{blaze_state::BlazeCoreState, files::blaze_motor::motor_structs::FileEntry},
    ui::custom_components::text_edit::BlazeTextEdit,
};
use egui::{FontId, Id, Key, Modifiers, Rect, Ui, vec2};
use std::sync::Arc;

pub fn render_rename_field(
    ui: &mut Ui,
    file: &Arc<FileEntry>,
    state: &mut BlazeCoreState,
    rect: Rect,
    is_renaming: bool,
) {
    let rename_id = Id::new("rename_space");

    let response = ui.put(
        rect,
        BlazeTextEdit::singleline(&mut state.rename_buffer)
            .id(rename_id)
            .margin(vec2(0.0, 5.0))
            .font(FontId::default()),
    );

    if is_renaming && !response.has_focus() {
        response.request_focus();
    }

    if response.has_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
        state.rename(&file.name);

        ui.input_mut(|i| {
            i.consume_key(Modifiers::NONE, Key::Enter);
        });

        state.renaming_file = None;
        return;
    }

    if ui.input(|i| i.key_pressed(Key::Escape)) {
        state.renaming_file = None;
        return;
    }

    if response.lost_focus() && !response.hovered() {
        state.renaming_file = None;
    }
}
