//! Нативные уведомления и базовое управление окном (десктоп).
//!
//! - `notify-rust` для системных уведомлений при входящем сообщении, когда окно не в фокусе.
//! - `egui::ViewportCommand::Visible` для минимизации/показа (без тяжёлых крейтов трея).

use crate::models::Message;
use eframe::egui;

/// Отправить нативное уведомление (ОС), если окно не в фокусе.
pub fn notify_if_unfocused(ctx: &egui::Context, title: &str, body: &str) {
    if ctx.input(|i| i.viewport().focused.unwrap_or(true)) {
        return;
    }
    let _ = notify_rust::Notification::new()
        .summary(title)
        .body(body)
        .show();
}

/// Показать окно (снять минимизацию).
pub fn show_window(ctx: &egui::Context) {
    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
}

/// Свернуть окно в трей (минимизация).
pub fn minimize_window(ctx: &egui::Context) {
    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
}

/// Вспомогательная: заголовок уведомления для входящего сообщения.
pub fn incoming_notification_title(sender_nick: &str) -> String {
    format!("WhisperNet — {}", sender_nick)
}
