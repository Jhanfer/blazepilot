// Copyright 2026 Jhanfer
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//     http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.

use std::{path::Path, sync::Arc};

use crate::{
    core::{
        bootstrap::configs::config_manager::with_configs,
        runtime::{bus_structs::FileOperation, event_bus::Dispatcher},
        system::fileopener_module::platform::risk::{OpenIntent, Risk, Signal, Verdict},
    },
    ui::{
        custom_components::UiExt,
        dialog_manager::{
            dialogs::{DialogButtonKind, dialog_button, dialog_button_spacing, dialog_frame},
            manager::ModalDialog,
        },
        themes::theme_manager::with_theme,
    },
};
use egui::{Order, RichText, Ui, Window};

pub struct OpenerNeedsConfirmationDialog {
    pub path: Option<Arc<Path>>,
    pub verdict: Option<Verdict>,
    pub show_modal: bool,
}

impl ModalDialog for OpenerNeedsConfirmationDialog {
    fn is_open(&self) -> bool {
        self.show_modal
    }
    fn close(&mut self) {
        self.close()
    }
    fn render(&mut self, ui: &mut Ui) -> bool {
        self.render_dialog(ui)
    }
}

impl OpenerNeedsConfirmationDialog {
    pub fn new() -> Self {
        Self {
            path: None,
            verdict: None,
            show_modal: false,
        }
    }

    pub fn close(&mut self) {
        self.show_modal = false;
    }

    pub fn open(&mut self, path: Arc<Path>, verdict: Verdict) {
        self.path = Some(path);
        self.verdict = Some(verdict);
        self.show_modal = true;
    }

    pub fn render_dialog(&mut self, ui: &mut Ui) -> bool {
        let i18n = with_configs(|c| c.get_i18n());
        let current_theme = with_theme(|t| t.current());
        let palette = current_theme.dialogs.palette(&current_theme.global);
        let mut should_close = false;

        let (Some(path), Some(verdict)) = (self.path.as_ref(), self.verdict.as_ref()) else {
            return false;
        };

        let title = i18n.t(&verdict.risk.title_token());

        let body = if verdict.signal.contains(&Signal::ExtensionMismatch)
            && verdict.signal.contains(&Signal::ExecutableContent)
        {
            i18n.t("opener_needsconf.body_disguised_executable")
        } else {
            i18n.t(&verdict.risk.body_token())
        };

        let mut choice: Option<OpenIntent> = None;
        let dangerous = verdict.risk == Risk::Dangerous;

        let (cancel_kind, execute_kind) = if dangerous {
            (DialogButtonKind::Primary, DialogButtonKind::Secondary)
        } else {
            (DialogButtonKind::Secondary, DialogButtonKind::Primary)
        };

        Window::new(RichText::new(title).color(palette.fg_primary))
            .frame(dialog_frame(
                &palette,
                current_theme.global.panel_stroke_width,
            ))
            .order(Order::Foreground)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .open(&mut self.show_modal)
            .show(ui, |ui| {
                ui.set_min_width(250.0);
                ui.set_max_width(300.0);
                ui.set_min_height(100.0);

                ui.vertical_centered(|ui| {
                    ui.label_ns(RichText::new(body).color(palette.fg_primary));
                    ui.add_space(8.0);
                });

                for signal in &verdict.signal {
                    ui.label_ns(
                        RichText::new(format!("• {}", i18n.t(&signal.token())))
                            .color(palette.fg_primary),
                    );
                }

                ui.add_space(20.0);

                ui.horizontal(|ui| {
                    let spacing = dialog_button_spacing(ui, 3);
                    ui.add_space(spacing);

                    if dialog_button(ui, i18n.t("general_dialog.cancel"), &palette, cancel_kind)
                        .show()
                        .clicked()
                    {
                        should_close = true;
                    }

                    ui.add_space(spacing);

                    if dialog_button(
                        ui,
                        i18n.t("opener_needsconf.btn_open_normal"),
                        &palette,
                        DialogButtonKind::Secondary,
                    )
                    .show()
                    .clicked()
                    {
                        choice = Some(OpenIntent::OpenNormal);
                    }

                    ui.add_space(spacing);

                    if dialog_button(
                        ui,
                        i18n.t("opener_needsconf.btn_execute"),
                        &palette,
                        execute_kind,
                    )
                    .show()
                    .clicked()
                    {
                        choice = Some(OpenIntent::Execute);
                    }

                    ui.add_space(spacing);
                });
            });

        if let Some(intent) = choice {
            Dispatcher::current()
                .send(FileOperation::OpenFileByPath {
                    path: path.clone(),
                    intent,
                })
                .ok();
        }

        should_close
    }
}
