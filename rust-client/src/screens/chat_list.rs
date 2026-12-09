use crate::db::Database;
use crate::models::Chat;
use crate::net::WhisperNetClient;
use crate::theme::Theme;
use egui::RichText;

pub struct ChatListScreen {
    pub chats: Vec<Chat>,
    pub new_chat_name: String,
    pub show_new_chat: bool,
}

impl Default for ChatListScreen {
    fn default() -> Self {
        Self { chats: Vec::new(), new_chat_name: String::new(), show_new_chat: false }
    }
}

impl ChatListScreen {
    pub fn new() -> Self {
        Self::default()
    }

    /// Возвращает выбранный `channel_id`, `"__create_group__"` для создания группы, либо None.
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        db: &Database,
        net: &WhisperNetClient,
        _current_user_id: &str,
        _current_nickname: &str,
    ) -> Option<String> {
        ui.heading(RichText::new("Чаты").strong());
        ui.add_space(8.0);

        if ui.button("➕ Создать группу").clicked() {
            return Some("__create_group__".to_string());
        }

        ui.separator();
        ui.add_space(8.0);

        if self.chats.is_empty() {
            if let Ok(chats) = db.get_chats() {
                self.chats = chats;
            }
        }

        let mut chosen: Option<String> = None;
        egui::ScrollArea::vertical().show(ui, |ui| {
            for chat in &self.chats {
                let is_general = chat.is_general();
                let button_text = if is_general {
                    format!("{}  (общий)", chat.display_name())
                } else {
                    chat.display_name()
                };

                ui.set_min_height(44.0);
                if ui.selectable_label(false, RichText::new(&button_text).strong()).clicked() {
                    net.send_history_request("chat_history", &chat.id, 100);
                    chosen = Some(chat.id.clone());
                }
            }

            if self.chats.is_empty() {
                ui.label(RichText::new("Чатов пока нет").color(Theme::FG_MUTED).small());
            }
        });

        if let Some(id) = chosen {
            return Some(id);
        }

        ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
            ui.label(RichText::new("WhisperNet — локальная история").color(Theme::FG_MUTED).small());
        });

        None
    }
}
