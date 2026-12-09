//! Экран входа: отправляет `auth_login` по WS и показывает ответ сервера.
//! Локальной проверки пароля/пользователя больше нет — она на стороне сервера
//! (bcrypt + лимиты в `server/handlers.ts`).

use crate::db::Database;
use crate::net::WhisperNetClient;
use crate::theme::Theme;
use egui::{RichText, Vec2};

pub struct AuthScreen {
    pub nickname: String,
    pub password: String,
    pub confirm_password: String,
    pub mode: AuthMode,
    pub error: Option<String>,
    pub loading: bool,
}

#[derive(PartialEq, Clone, Copy)]
pub enum AuthMode {
    Login,
    Register,
}

impl Default for AuthScreen {
    fn default() -> Self {
        Self {
            nickname: String::new(),
            password: String::new(),
            confirm_password: String::new(),
            mode: AuthMode::Login,
            error: None,
            loading: false,
        }
    }
}

impl AuthScreen {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn show(&mut self, ui: &mut egui::Ui, _db: &Database, net: &WhisperNetClient, device_id: &str) -> Option<crate::models::Screen> {
        let mut result = None;
        ui.vertical_centered(|ui| {
            ui.add_space(40.0);

            ui.heading(RichText::new("WhisperNet").color(Theme::ACCENT_PRIMARY).strong());
            ui.label(RichText::new("Modern minimalist messenger").color(Theme::FG_MUTED).small());
            ui.add_space(30.0);

            ui.horizontal(|ui| {
                let login_selected = self.mode == AuthMode::Login;
                let register_selected = self.mode == AuthMode::Register;

                if ui.selectable_label(login_selected, "Войти").clicked() {
                    self.mode = AuthMode::Login;
                    self.error = None;
                }
                if ui.selectable_label(register_selected, "Регистрация").clicked() {
                    result = Some(crate::models::Screen::RegisterPow);
                    self.error = None;
                }
            });
            ui.add_space(20.0);

            egui::Grid::new("auth_grid")
                .num_columns(2)
                .spacing([12.0, 8.0])
                .show(ui, |ui| {
                    ui.label(RichText::new("Никнейм").color(Theme::FG_SECONDARY).small());
                    ui.text_edit_singleline(&mut self.nickname);
                    ui.end_row();

                    ui.label(RichText::new("Пароль").color(Theme::FG_SECONDARY).small());
                    ui.add(egui::TextEdit::singleline(&mut self.password).password(true).hint_text("••••••••"));
                    ui.end_row();

                    if self.mode == AuthMode::Register {
                        ui.label(RichText::new("Подтвердить пароль").color(Theme::FG_SECONDARY).small());
                        ui.add(egui::TextEdit::singleline(&mut self.confirm_password).password(true).hint_text("••••••••"));
                        ui.end_row();
                    }
                });

            ui.add_space(10.0);
            if let Some(err) = &self.error {
                ui.colored_label(Theme::STATUS_ERROR, RichText::new(err).small());
                ui.add_space(10.0);
            }

            let button_text = match self.mode {
                AuthMode::Login => "Войти",
                AuthMode::Register => "Зарегистрироваться",
            };

            let button = egui::Button::new(RichText::new(button_text).strong().color(Theme::ACCENT_TEXT))
                .fill(Theme::ACCENT_PRIMARY)
                .min_size(Vec2::new(200.0, 40.0));

            if ui.add(button).clicked() && !self.loading {
                let nick = self.nickname.trim();
                let pass = self.password.trim();
                if !nick.is_empty() && !pass.is_empty() {
                    self.error = None;
                    self.loading = true;
                    net.send_auth_login(nick, pass, device_id, "WhisperNet Desktop Rust");
                } else {
                    self.error = Some("Никнейм и пароль не могут быть пустыми".to_string());
                }
            }

            if self.loading {
                ui.spinner();
            }
        });
        result
    }
}
