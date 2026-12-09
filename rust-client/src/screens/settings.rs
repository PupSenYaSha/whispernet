// rust-client/src/screens/settings.rs
// Порт SettingsPanel.tsx: внешний вид, уведомления, приватность (disappearing/screenshot), ключи (export/change/reset), сессии, админ.

use crate::models::Session;
use crate::net::WhisperNetClient;
use crate::secure_store::SecureStore;
use crate::theme::ColorScheme;
use egui::{Align, CentralPanel, Context, Ui, Vec2, Window};
use std::sync::{Arc, Mutex};

pub struct SettingsPanel {
    pub open: bool,
    pub password_open: bool,
    pub confirm_action: Option<ConfirmAction>,
    pub ban_nick: String,
    pub pending_ban: Option<String>,
    pub ban_list_open: bool,
    pub keys_notice: Option<String>,
}

pub enum ConfirmAction {
    Logout,
    ResetKeys,
    RevokeSession { session: Session },
    AdminBan,
    AdminUnban,
}

impl SettingsPanel {
    pub fn new() -> Self {
        Self {
            open: false,
            password_open: false,
            confirm_action: None,
            ban_nick: String::new(),
            pending_ban: None,
            ban_list_open: false,
            keys_notice: None,
        }
    }

    pub fn open(&mut self) { self.open = true; }

    pub fn close(&mut self) { self.open = false; }

    pub fn ui(&mut self, ctx: &Context, net: &Arc<Mutex<WhisperNetClient>>, secure: &Arc<SecureStore>) -> bool {
        let mut keep_open = true;
        if !self.open { return keep_open; }

        Window::new("Settings")
            .open(&mut keep_open)
            .collapsible(false)
            .resizable(false)
            .default_size(Vec2::new(360.0, 560.0))
            .anchor(Align::Center, Vec2::ZERO)
            .show(ctx, |ui| {
                // Внешний вид: тема/акцент/язык — заглушки, переключатели ставят update_settings(...)
                ui.heading("Appearance");
                // ...

                // Текст: размер шрифта, компактный режим
                ui.heading("Text");
                // ...

                // Уведомления: enable_notifications, message_sound
                ui.heading("Notifications");
                // ...

                // Приватность: disappearing TTL, screenshot protection
                ui.heading("Privacy");
                // ...

                // Ключи: AppLock, export, change password, reset encryption
                ui.heading("Keys");
                if ui.button("Change password").clicked() {
                    self.password_open = true;
                }
                if ui.button("Export keys").clicked() {
                    // export_keys()
                }
                if ui.button("Reset encryption identity").clicked() {
                    self.confirm_action = Some(ConfirmAction::ResetKeys);
                }

                // Сессии: список + revoke
                ui.heading("Sessions");
                // ...

                // Админ (is_admin): бан/разбан, жалобы
                ui.heading("Admin");
                // ...
            });
        keep_open
    }
}
