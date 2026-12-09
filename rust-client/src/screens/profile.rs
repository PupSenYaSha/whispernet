// rust-client/src/screens/profile.rs
// Порт ProfileModal.tsx + avatar.ts (ред. аватара, просмотр профиля, блок/разблок, жалоба)

use crate::models::{ProfileInfo, User};
use crate::net::WhisperNetClient;
use crate::secure_store::SecureStore;
use crate::theme::ColorScheme;
use egui::{Align, CentralPanel, Context, Ui, Vec2, Window};
use std::sync::{Arc, Mutex};

pub struct ProfileModal {
    pub open: bool,
    pub profile: Option<ProfileInfo>,
    pub saving_avatar: bool,
    pub error: Option<String>,
}

impl ProfileModal {
    pub fn new() -> Self {
        Self { open: false, profile: None, saving_avatar: false, error: None }
    }

    pub fn open(&mut self, profile: ProfileInfo) {
        self.profile = Some(profile);
        self.open = true;
        self.error = None;
    }

    pub fn close(&mut self) {
        self.open = false;
        self.profile = None;
        self.error = None;
    }

    pub fn ui(&mut self, ctx: &Context, net: &Arc<Mutex<WhisperNetClient>>, secure: &Arc<SecureStore>) -> bool {
        let mut keep_open = true;
        if !self.open { return keep_open; }

        let title = self.profile.as_ref().map(|p| format!("@{}", p.nickname)).unwrap_or_default();
        Window::new(&title)
            .open(&mut keep_open)
            .collapsible(false)
            .resizable(false)
            .default_size(Vec2::new(360.0, 480.0))
            .anchor(Align::Center, Vec2::ZERO)
            .show(ctx, |ui| {
                if let Some(profile) = &self.profile {
                    // Аватар (заглушка: инициалы на градиенте — как Avatar.tsx)
                    ui.vertical_centered(|ui| {
                        let initials = profile.nickname.chars().next().unwrap_or('?').to_string();
                        let (rect, _) = ui.allocate_at_least(Vec2::new(72.0, 72.0), egui::Sense::empty());
                        ui.painter().rect_filled(rect, 36.0, egui::Color32::from_gray(60));
                        ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, initials, egui::FontId::proportional(28.0), egui::Color32::WHITE);
                    });

                    ui.label(format!("@{}", profile.nickname));
                    ui.label(if profile.online { "online" } else { "offline" });

                    if profile.is_me {
                        // Кнопка смены аватара (файл → data URL → setMyAvatar)
                        if ui.button("Edit avatar").clicked() {
                            self.saving_avatar = true;
                            // В десктопе: диалог выбора файла → file_to_avatar_data_url → net.set_my_avatar(...)
                            // Здесь — заглушка, реальный файловый пикер подключается в screens::app
                            self.saving_avatar = false;
                        }
                        if ui.button("Remove avatar").clicked() {
                            // net.remove_my_avatar()
                        }
                    } else {
                        if ui.button("Message").clicked() {
                            // open_dm(profile.id, profile.nickname)
                        }
                        if ui.button("Call").clicked() {
                            // start_call(profile.id) — WebRTC вне скоупа
                        }
                        if ui.button("Block").clicked() {
                            // block_user(profile.id, profile.nickname)
                        }
                        if ui.button("Report").clicked() {
                            // open_report(profile)
                        }
                    }
                } else {
                    ui.label("No profile loaded");
                }
            });
        keep_open
    }
}
