use crate::db::Database;
use crate::models::{Chat, Message, Screen};
use crate::net::WhisperNetClient;
use crate::theme::Theme;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use egui::RichText;

pub struct GroupKey {
    pub id: String,
    pub raw: [u8; 32],
    pub wrapped: Option<String>,
}

pub struct ChatViewScreen {
    pub chat: Option<Chat>,
    pub messages: Vec<Message>,
    pub input: String,
    pub current_user_id: String,
    pub current_nickname: String,
    pub chat_id: String,
    pub group_key: Option<GroupKey>,
    pub secure_store: Option<crate::secure_store::SecureStore>,
}

impl Default for ChatViewScreen {
    fn default() -> Self {
        Self { chat: None, messages: Vec::new(), input: String::new(), current_user_id: String::new(), current_nickname: String::new(), chat_id: String::new(), group_key: None, secure_store: None }
    }
}

impl ChatViewScreen {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        db: &Database,
        chat_id: &str,
        net: &WhisperNetClient,
        my_id: &str,
        my_nick: &str,
        pinned: &mut crate::pinned::PinnedBar,
        search: &mut crate::chat_search::ChatSearch,
        drafts: &mut crate::drafts::DraftStore,
        group_ops: &mut crate::group_ops::GroupOpsState,
    ) -> Option<Screen> {

        let chat = if self.chat.is_none() {
            match db.get_chats() {
                Ok(chats) => chats.into_iter().find(|c| c.id == chat_id),
                Err(_) => None,
            }
        } else {
            self.chat.clone()
        };
        if let Some(c) = chat {
            self.chat = Some(c);
        }
        let _chat = self.chat.as_ref();

        if self.messages.is_empty() {
            if let Ok(msgs) = db.get_messages(chat_id, 100) {
                self.messages = msgs;
            }
        }

        ui.heading(RichText::new(chat_id).strong());
        if pinned.open {
            ui.label(format!("Закреплено: {}", pinned.top_name()));
        }
        if ui.button("Поиск").clicked() {
            search.run(&self.input, &self.messages);
        }
        if ui.button("Участники").clicked() {
            group_ops.open = true;
        }
        ui.separator();

        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            if self.messages.is_empty() {
                ui.label(RichText::new("История пуста. Напишите первое сообщение.").color(Theme::FG_MUTED).small());
            } else {
                for msg in &self.messages {
                    self.render_message(ui, msg);
                }
            }
        });

        ui.separator();

        egui::Frame::none()
            .fill(Theme::BG_SECONDARY)
            .inner_margin(10.0)
            .stroke(egui::Stroke::new(1.0_f32, Theme::BORDER_DEFAULT))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let response = ui.text_edit_multiline(&mut self.input);
                    let enter_pressed = response.lost_focus() && ui.input(|_i| _i.key_pressed(egui::Key::Enter));
                    drafts.set(self.chat_id.clone(), self.input.clone());
                    if ui.button("Отправить").clicked() || enter_pressed {
                        let text = self.input.trim();
                        if !text.is_empty() {
                            let (ct_b64, iv_b64) = if let Some(ref key) = self.group_key {
                                let (ct, iv) = crate::group_crypto::encrypt_group_message(&key.raw, text.as_bytes()).unwrap();
                                (ct, iv)
                            } else {
                                let ct = STANDARD.encode(text.as_bytes());
                                let iv = STANDARD.encode(b"000000000000");
                                (ct, iv)
                            };
                            if chat_id.starts_with("group:") {
                                net.send_group_message(chat_id, &ct_b64, &iv_b64);
                            } else {
                                net.send_chat_message(chat_id, &ct_b64, &iv_b64);
                            }
                            let msg = Message {
                                id: uuid::Uuid::new_v4().to_string(),
                                sender_id: my_id.to_string(),
                                sender_nickname: my_nick.to_string(),
                                text: text.to_string(),
                                encrypted: None,
                                timestamp: chrono::Utc::now().timestamp(),
                                is_own: true,
                                file_key: None,
                                expires_at: None,
                                quoted_message_id: None,
                                quoted_message_text: None,
                                quoted_message_sender: None,
                                chat_id: chat_id.to_string(),
                            };
                            if db.save_message(&msg).is_ok() {
                                self.messages.push(msg);
                                self.input.clear();
                            }
                        }
                    }
                });
            });

        None
    }

    pub fn add_server_message(&mut self, db: &Database, value: &serde_json::Value) {
        let chat_id = value.get("channel").and_then(|v| v.as_str()).unwrap_or(&self.chat_id).to_string();
        if chat_id != self.chat_id {
            return;
        }
        let sender_id = value.get("senderId").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let sender_nickname = value.get("senderNickname").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let text = value.get("text").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let is_own = sender_id == self.current_user_id;
        let msg = Message {
            id: value.get("id").and_then(|v| v.as_str()).unwrap_or(&uuid::Uuid::new_v4().to_string()).to_string(),
            sender_id,
            sender_nickname,
            text,
            encrypted: None,
            timestamp: value.get("timestamp").and_then(|v| v.as_i64()).unwrap_or(chrono::Utc::now().timestamp()),
            is_own,
            file_key: None,
            expires_at: None,
            quoted_message_id: None,
            quoted_message_text: None,
            quoted_message_sender: None,
            chat_id: chat_id.clone(),
        };
        if db.save_message(&msg).is_ok() {
            self.messages.push(msg);
        }
    }

    fn render_message(&self, ui: &mut egui::Ui, msg: &Message) {
        let is_own = msg.is_own;
        let align = if is_own { egui::Align::RIGHT } else { egui::Align::LEFT };
        let text_color = if is_own { Theme::ACCENT_TEXT } else { Theme::FG_PRIMARY };
        ui.with_layout(egui::Layout::right_to_left(align), |ui| {
            ui.group(|ui| {
                ui.set_max_width(400.0);
                ui.add_space(4.0);
                ui.label(RichText::new(&msg.text).color(text_color).weak());
                ui.add_space(4.0);
                ui.label(RichText::new(format!("{}", msg.timestamp)).color(Theme::FG_MUTED).small());
                ui.add_space(4.0);
            });
        });
    }
}
