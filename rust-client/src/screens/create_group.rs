use crate::db::Database;
use crate::models::{Chat, ChatType};
use crate::net::WhisperNetClient;
use crate::theme::Theme;
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use egui::{RichText};

pub struct CreateGroupScreen {
    pub name: String,
    pub description: String,
    pub is_private: bool,
    pub is_channel: bool,
    pub error: Option<String>,
    pub loading: bool,
}

impl Default for CreateGroupScreen {
    fn default() -> Self {
        Self { name: String::new(), description: String::new(), is_private: true, is_channel: false, error: None, loading: false }
    }
}

impl CreateGroupScreen {
    pub fn new() -> Self {
        Self::default()
    }

    /// Возвращает созданный `Chat` (для локального списка) после отправки `group_create` на сервер.
    pub fn show(&mut self, ui: &mut egui::Ui, db: &Database, net: &WhisperNetClient, current_user_id: &str) -> Option<Chat> {
        ui.heading(RichText::new("Создать чат").strong());
        ui.add_space(16.0);

        egui::Grid::new("create_group_grid")
            .num_columns(2)
            .spacing([12.0, 8.0])
            .show(ui, |ui| {
                ui.label(RichText::new("Название").color(Theme::FG_SECONDARY).small());
                ui.text_edit_singleline(&mut self.name);
                ui.end_row();

                ui.label(RichText::new("Описание").color(Theme::FG_SECONDARY).small());
                ui.text_edit_singleline(&mut self.description);
                ui.end_row();

                ui.label(RichText::new("Тип").color(Theme::FG_SECONDARY).small());
                ui.horizontal(|ui| {
                    if ui.radio(self.is_private, "Группа (E2EE)").clicked() {
                        self.is_private = true;
                        self.is_channel = false;
                    }
                    if ui.radio(self.is_channel, "Канал (открытый)").clicked() {
                        self.is_private = false;
                        self.is_channel = true;
                    }
                });
                ui.end_row();
            });

        ui.add_space(12.0);

        if let Some(err) = &self.error {
            ui.colored_label(Theme::STATUS_ERROR, RichText::new(err).small());
            ui.add_space(10.0);
        }

        ui.horizontal(|ui| {
            if ui.button("Отмена").clicked() {
                return None;
            }
            let can_create = !self.name.trim().is_empty() && !self.loading;
            let button = egui::Button::new(RichText::new("Создать").strong().color(Theme::ACCENT_TEXT))
                .fill(if can_create { Theme::ACCENT_PRIMARY } else { Theme::BG_TERTIARY })
                .min_size(egui::vec2(100.0, 36.0));

            if ui.add_enabled(can_create, button).clicked() {
                self.loading = true;
                // Отправляем group_create на сервер И создаём локальный чат для немедленного доступа.
                net.send_group_create(&self.name.trim(), &self.description.trim(), self.is_private, self.is_channel);
                let chat = Chat {
                    id: format!("group:{}", uuid::Uuid::new_v4()),
                    name: self.name.trim().to_string(),
                    chat_type: if self.is_channel { ChatType::Channel } else { ChatType::Group },
                    created_by: current_user_id.to_string(),
                    created_at: chrono::Utc::now().timestamp(),
                    description: if self.description.trim().is_empty() { None } else { Some(self.description.trim().to_string()) },
                    is_private: self.is_private,
                    is_channel: self.is_channel,
                    invite_code: Some(STANDARD.encode(&uuid::Uuid::new_v4().into_bytes()[..6])),
                    my_role: "admin".to_string(),
                    member_count: 1,
                };
                if db.create_chat(&chat).is_ok() {
                    return Some(chat);
                } else {
                    self.error = Some("Не удалось создать чат".to_string());
                    return None;
                }
            }
            None
        });

        if self.loading {
            ui.spinner();
        }

        None
    }
}
