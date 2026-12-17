use crate::{
    core::{
        blaze_state::BlazeCoreState,
        bootstrap::configs::{
            config_manager::with_configs,
            platform::linux::conf_structs::{OrderingDirection, OrderingKind, OrderingMode},
        },
    },
    ui::modules::shared::view_context::ViewContext,
};
use egui::{Button, CursorIcon, Id, Painter, Rect, RichText, Sense, Stroke, Ui};

pub fn sort_label(
    ctx: &ViewContext,
    kind: OrderingKind,
    order: &OrderingMode,
    i18n_key: &str,
) -> String {
    let arrow = if order.kind == kind {
        match order.direction {
            OrderingDirection::Asc => " ↑",
            OrderingDirection::Desc => " ↓",
        }
    } else {
        ""
    };

    format!("{}{}", ctx.i18n.t(i18n_key), arrow)
}

pub fn sort_button(
    ui: &mut Ui,
    state: &mut BlazeCoreState,
    ctx: &ViewContext,
    rect: Rect,
    label: String,
    kind: OrderingKind,
    order: &OrderingMode,
) {
    let clicked = ui
        .put(
            rect,
            Button::new(
                RichText::new(label)
                    .size(11.0)
                    .color(ctx.palette.fg_primary),
            )
            .fill(ctx.palette.bg_panel)
            .stroke(Stroke::NONE)
            .frame(true),
        )
        .clicked();

    if clicked {
        let next = if order.kind == kind && order.direction == OrderingDirection::Asc {
            OrderingMode {
                kind,
                direction: OrderingDirection::Desc,
                ..*order
            }
        } else {
            OrderingMode {
                kind,
                direction: OrderingDirection::Asc,
                ..*order
            }
        };

        with_configs(|c| c.set_ordering_mode(next));
        state.refresh();
    }
}

pub fn resize_handle(
    ui: &mut Ui,
    painter: &Painter,
    ctx: &ViewContext,
    rect: Rect,
    id: Id,
    current_w: f32,
    min_w: f32,
) -> Option<f32> {
    let resp = ui.interact(rect, id, Sense::click_and_drag());

    if resp.hovered() || resp.dragged() {
        ui.set_cursor_icon(CursorIcon::ResizeColumn);
        painter.rect_filled(rect, 0.0, ctx.palette.accent);
    } else {
        painter.rect_filled(rect, 0.0, ctx.palette.fg_secondary);
    }

    resp.dragged()
        .then(|| (current_w + resp.drag_delta().x).max(min_w))
}
