use crate::crypto::IdentityKeys;
use crate::db::Database;
use crate::dm_crypto::DmCrypto;
use crate::models::{DirectMessage, Screen};
use crate::net::WhisperNetClient;
use crate::secure_store::SecureStore;
use crate::theme::Theme;
use egui::RichText;

pub struct DmViewScreen {
    pub channel_id: String,
    pub peer_nickname: String,
    pub peer_user_id: String,
    pub messages: Vec<DirectMessage>,
    pub input: String,
    pub current_user_id: String,
    pub current_nickname: String,
    pub dm_crypto: Option<DmCrypto>,
    pub session_ready: bool,
}

impl Default for DmViewScreen {
    fn default() -> Self {
        Self {
            channel_id: String::new(),
            peer_nickname: String::new(),
            peer_user_id: String::new(),
            messages: Vec::new(),
            input: String::new(),
            current_user_id: String::new(),
            current_nickname: String::new(),
            dm_crypto: None,
            session_ready: false,
        }
    }
}

impl DmViewScreen {
    pub fn new() -> Self {
        Self::default()
    }

    /// Создать DmCrypto (identity + secure store), при наличии бандла — X3DH-сессия.
    pub fn ensure_session(
        &mut self,
        db: &Database,
        my_id: &str,
        my_nickname: &str,
        peer_id: &str,
        peer_nick: &str,
        bundle: Option<&serde_json::Value>,
    ) {
        if self.dm_crypto.is_some() && bundle.is_none() {
            return;
        }
        if self.dm_crypto.is_none() {
            let identity = IdentityKeys::generate();
            let data_dir = dirs::data_dir().unwrap_or_default().join("whispernet_rust");
            let store = SecureStore::new(data_dir);
            let _ = store.unlock(&self.current_user_id);
            self.dm_crypto = Some(DmCrypto::new(identity, store, my_id.to_string(), "single".to_string()));
        }
        if let Some(b) = bundle {
            if let Some(dm) = &self.dm_crypto {
                dm.ensure_session_from_bundle(peer_id, b, db);
                self.session_ready = true;
            }
        }
        self.peer_user_id = peer_id.to_string();
        self.peer_nickname = peer_nick.to_string();
        self.current_user_id = my_id.to_string();
        self.current_nickname = my_nickname.to_string();
    }

    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        db: &Database,
        channel_id: &str,
        _peer_id: &str,
        my_id: &str,
        my_nick: &str,
        net: &WhisperNetClient,
        pinned: &mut crate::pinned::PinnedBar,
        search: &mut crate::chat_search::ChatSearch,
        drafts: &mut crate::drafts::DraftStore,
        presence: &mut crate::presence::TypingState,
        report: &mut crate::report::ReportState,
    ) -> Option<Screen> {

        if self.messages.is_empty() && !self.channel_id.is_empty() {
            if let Ok(msgs) = db.get_dm_messages(&self.channel_id, 100) {
                self.messages = msgs;
            }
        }

        ui.heading(RichText::new(&self.peer_nickname).strong());
        if presence.is_typing(&self.channel_id) {
            ui.label(RichText::new("печатает...").color(Theme::FG_MUTED).small());
        }
        if ui.button("Поиск").clicked() {
            search.run(&self.input, &self.messages.iter().map(|m| m.clone().into()).collect::<Vec<crate::models::Message>>());
        }
        if ui.button("Пожаловаться").clicked() {
            report.open(self.peer_user_id.clone(), self.peer_nickname.clone());
        }
        if pinned.open {
            ui.label(format!("Закреплено: {}", pinned.top_name()));
        }
        ui.label(RichText::new("Личное сообщение (E2EE)").color(Theme::FG_MUTED).small());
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
                    drafts.set(self.channel_id.clone(), self.input.clone());
                    presence.note_typing(self.channel_id.clone());
                    if ui.button("Отправить").clicked() || enter_pressed {
                        let text = self.input.trim();
                        if !text.is_empty() {
                            if let Some(dm) = &self.dm_crypto {
                                let peer = self.peer_user_id.clone();
                                let (encrypted, _ratchet) = dm.seal_dm_json(&peer, text);
                                net.send_dm(&peer, "", encrypted);
                            }
                            let msg = DirectMessage {
                                id: uuid::Uuid::new_v4().to_string(),
                                channel_id: self.channel_id.clone(),
                                sender_id: self.current_user_id.clone(),
                                sender_nickname: self.current_nickname.clone(),
                                text: text.to_string(),
                                encrypted: None,
                                timestamp: chrono::Utc::now().timestamp(),
                                is_own: true,
                                file_key: None,
                                expires_at: None,
                                quoted_message_id: None,
                                quoted_message_text: None,
                                quoted_message_sender: None,
                            };
                            if db.save_dm_message(&msg).is_ok() {
                                self.messages.push(msg);
                                self.input.clear();
                                drafts.set(self.channel_id.clone(), String::new());
                            }
                        }
                    }
                });
            });

        None
    }

    /// Входящее `dm_message` от сервера: расшифровать и сохранить.
    pub fn on_server_dm(&mut self, db: &Database, value: &serde_json::Value, my_id: &str) {
        let channel = value.get("channel").and_then(|v| v.as_str()).unwrap_or("");
        if channel.is_empty() {
            return;
        }
        let encrypted = value.get("encrypted").cloned().unwrap_or(serde_json::json!({}));
        let sender_id = value.get("senderId").and_then(|v| v.as_str()).unwrap_or("");
        let sender_nick = value.get("senderNickname").and_then(|v| v.as_str()).unwrap_or("");
        if let Some(dm) = &self.dm_crypto {
            if let Some(_text) = dm.handle_incoming(channel, &encrypted, db, my_id) {
                if let Ok(existing) = db.get_dm_messages(channel, 100) {
                    self.messages = existing;
                }
                let _ = (sender_id, sender_nick);
            }
        }
    }

    fn render_message(&self, ui: &mut egui::Ui, msg: &DirectMessage) {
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
