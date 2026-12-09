// rust-client/src/report.rs
// Порт ReportModal.tsx + WS-фрейм report_user (server/handlers.ts:1333).

use crate::net::WhisperNetClient;
use std::sync::{Arc, Mutex};

const SUBMIT_TIMEOUT_MS: u64 = 10000;
const MAX_TEXT_LEN: usize = 500;

#[derive(Clone, Debug, PartialEq)]
pub enum ReportStatus { Idle, Pending, Sent, Failed }

pub struct ReportState {
    pub target_id: String,
    pub target_nickname: String,
    pub reason: Option<String>,
    pub comment: String,
    pub status: ReportStatus,
}

impl ReportState {
    pub fn new(target_id: String, target_nickname: String) -> Self {
        Self { target_id, target_nickname, reason: None, comment: String::new(), status: ReportStatus::Idle }
    }

    pub fn open(&mut self, target_id: String, target_nickname: String) {
        self.target_id = target_id;
        self.target_nickname = target_nickname;
        self.status = ReportStatus::Idle;
    }

    pub fn can_submit(&self) -> bool {
        self.reason.is_some()
    }

    pub fn build_text(&self, reason_label: &str) -> String {
        let base = if self.reason.as_deref() == Some("report_reason_other") {
            self.comment.trim().to_string()
        } else {
            reason_label.to_string()
        };
        let out = if self.reason.as_deref() != Some("report_reason_other") && !self.comment.trim().is_empty() {
            format!("{}: {}", base, self.comment.trim())
        } else {
            base
        };
        out.chars().take(MAX_TEXT_LEN).collect()
    }

    /// Отправляет WS-фрейм `{"type":"report_user","payload":{...}}`.
    pub fn submit(&mut self, net: &Arc<Mutex<WhisperNetClient>>, reason_label: &str) {
        if self.status == ReportStatus::Pending || !self.can_submit() { return; }
        let details = self.build_text(reason_label);
        let guard = net.lock().unwrap();
        let _ = guard.send_report_user(&self.target_id, &details, None);
        self.status = ReportStatus::Pending;
    }
}

// Расширение net.rs: фрейм report_user
impl WhisperNetClient {
    pub fn send_report_user(&self, target_id: &str, details: &str, message_id: Option<&str>) -> Result<(), String> {
        let mut payload = serde_json::json!({ "targetId": target_id, "details": details });
        if let Some(mid) = message_id {
            payload["messageId"] = serde_json::json!(mid);
        }
        self.send_frame("report_user", payload)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requires_reason() {
        let r = ReportState::new("u1".into(), "alice".into());
        assert!(!r.can_submit());
    }

    #[test]
    fn text_capped() {
        let mut r = ReportState::new("u1".into(), "alice".into());
        r.reason = Some("report_reason_other".into());
        r.comment = "x".repeat(1000);
        let out = r.build_text("other");
        assert!(out.len() <= MAX_TEXT_LEN);
    }
}
