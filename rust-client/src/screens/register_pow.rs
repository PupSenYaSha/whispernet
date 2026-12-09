//! Экран регистрации с Proof-of-Work.
//!
//! Точный алгоритм перебора — как `verifyPow` в `server/handlers.ts`:
//! SHA-256 от строки `"<powNonce>:<powChallenge>"` (десятичный nonce, двоеточие,
//! вызов как есть), число ведущих нулевых бит считается по байтам дайджеста;
//! сложность — `bits` из события `auth_pow_challenge` сервера, не из клиента.
//! Подбор идёт в `std::thread::spawn` с атомарным счётчиком попыток и флагом
//! отмены; найденный nonce забирает app.rs и повторно шлёт `auth_register` с
//! `powChallenge` + `powNonce`.

use crate::db::Database;
use crate::net::WhisperNetClient;
use crate::theme::Theme;
use egui::RichText;
use sha2::{Digest, Sha256};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// Состояние PoW-перебора, разделяемое между UI-потоком и фоновым тредом.
pub struct PowState {
    pub challenge: Mutex<Option<String>>,
    pub bits: Mutex<Option<u32>>,
    pub solution: Mutex<Option<u64>>,
    pub attempts: AtomicU64,
    pub running: AtomicBool,
    pub cancel: AtomicBool,
}

impl Default for PowState {
    fn default() -> Self {
        Self {
            challenge: Mutex::new(None),
            bits: Mutex::new(None),
            solution: Mutex::new(None),
            attempts: AtomicU64::new(0),
            running: AtomicBool::new(false),
            cancel: AtomicBool::new(false),
        }
    }
}

pub struct RegisterPowScreen {
    pub nickname: String,
    pub password: String,
    pub confirm_password: String,
    pub error: Option<String>,
    pub loading: bool,
    pub device_id: String,
    /// (nickname, password) — подставляются app.rs при повторной отправке с PoW.
    pub pending_credentials: Option<(String, String)>,
    pub state: Arc<PowState>,
}

impl Default for RegisterPowScreen {
    fn default() -> Self {
        Self {
            nickname: String::new(),
            password: String::new(),
            confirm_password: String::new(),
            error: None,
            loading: false,
            device_id: String::new(),
            pending_credentials: None,
            state: Arc::new(PowState::default()),
        }
    }
}

impl RegisterPowScreen {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        _db: &Database,
        net: &WhisperNetClient,
        device_id: &str,
    ) -> Option<crate::models::Screen> {
        self.device_id = device_id.to_string();

        ui.heading(RichText::new("Регистрация").strong());
        ui.add_space(8.0);
        ui.label(RichText::new("Proof of Work требуется для защиты от спама").color(Theme::FG_MUTED).small());
        ui.add_space(16.0);

        egui::Grid::new("register_grid")
            .num_columns(2)
            .spacing([12.0, 8.0])
            .show(ui, |ui| {
                ui.label(RichText::new("Никнейм").color(Theme::FG_SECONDARY).small());
                ui.text_edit_singleline(&mut self.nickname);
                ui.end_row();

                ui.label(RichText::new("Пароль").color(Theme::FG_SECONDARY).small());
                ui.add(egui::TextEdit::singleline(&mut self.password).password(true).hint_text("••••••••"));
                ui.end_row();

                ui.label(RichText::new("Подтвердить пароль").color(Theme::FG_SECONDARY).small());
                ui.add(egui::TextEdit::singleline(&mut self.confirm_password).password(true).hint_text("••••••••"));
                ui.end_row();
            });

        ui.add_space(12.0);

        if self.state.running.load(Ordering::Relaxed) {
            ui.label(RichText::new("Вычисление доказательства работы...").color(Theme::FG_MUTED).small());
            ui.label(RichText::new(format!("попыток: {}", self.state.attempts.load(Ordering::Relaxed))).small());
            if ui.button("Отмена").clicked() {
                self.state.cancel.store(true, Ordering::Relaxed);
            }
        }

        if let Some(err) = &self.error {
            ui.colored_label(Theme::STATUS_ERROR, RichText::new(err).small());
            ui.add_space(10.0);
        }

        let can_register = !self.nickname.trim().is_empty()
            && !self.password.trim().is_empty()
            && self.password.trim() == self.confirm_password.trim()
            && !self.loading;

        let button = egui::Button::new(RichText::new("Зарегистрироваться").strong().color(Theme::ACCENT_TEXT))
            .fill(if can_register { Theme::ACCENT_PRIMARY } else { Theme::BG_TERTIARY })
            .min_size(egui::vec2(200.0, 40.0));

        if ui.add_enabled(can_register, button).clicked() {
            let nick = self.nickname.trim().to_string();
            let pass = self.password.trim().to_string();
            if !nick.is_empty() && !pass.is_empty() {
                self.pending_credentials = Some((nick.clone(), pass.clone()));
                self.loading = true;
                self.error = None;
                net.send_auth_register(&nick, &pass, device_id, "WhisperNet Desktop Rust", None, None);
            }
        }

        if self.loading {
            ui.spinner();
        }

        None
    }

    /// Запустить фоновый подбор nonce (вызывается из app.rs при событии AuthPowChallenge).
    pub fn start_solving(&self, challenge: String, bits: u32) {
        let state = self.state.clone();
        *state.challenge.lock().unwrap() = Some(challenge.clone());
        *state.bits.lock().unwrap() = Some(bits);
        state.solution.lock().unwrap().take();
        state.attempts.store(0, Ordering::Relaxed);
        state.cancel.store(false, Ordering::Relaxed);
        state.running.store(true, Ordering::Relaxed);

        std::thread::spawn(move || {
            let target = bits as usize;
            let mut nonce: u64 = 0;
            loop {
                if state.cancel.load(Ordering::Relaxed) {
                    break;
                }
                if nonce % 256 == 0 {
                    state.attempts.store(nonce, Ordering::Relaxed);
                }
                let input = format!("{nonce}:{challenge}");
                let digest = Sha256::digest(input.as_bytes());
                let leading_zero_bits: usize = digest.iter().map(|b| b.leading_zeros() as usize).sum();
                if leading_zero_bits >= target {
                    *state.solution.lock().unwrap() = Some(nonce);
                    break;
                }
                nonce = nonce.wrapping_add(1);
            }
            state.running.store(false, Ordering::Relaxed);
        });
    }

    /// Забирает найденный nonce (если есть) для повторной отправки auth_register.
    pub fn take_solution(&self) -> Option<u64> {
        self.state.solution.lock().unwrap().take()
    }

    pub fn challenge_string(&self) -> Option<String> {
        self.state.challenge.lock().unwrap().clone()
    }

    pub fn pending_credentials(&self) -> Option<(String, String)> {
        self.pending_credentials.clone()
    }

    pub fn mark_sent(&mut self) {
        self.loading = false;
        self.pending_credentials = None;
        self.state.challenge.lock().unwrap().take();
    }
}
