use crate::db::Database;
use crate::media_crypto::encrypt_file_stream;
use crate::models::Screen;
use crate::net::WhisperNetClient;
use crate::theme::Theme;
use egui::{RichText};
use std::path::Path;
use tokio::runtime::Handle;

pub struct MediaPickerScreen {
    pub channel_id: String,
    pub current_user_id: String,
    pub file_path: String,
    pub error: Option<String>,
    pub net: Option<WhisperNetClient>,
    pub runtime: Option<Handle>,
}

impl Default for MediaPickerScreen {
    fn default() -> Self {
        Self {
            channel_id: String::new(),
            current_user_id: String::new(),
            file_path: String::new(),
            error: None,
            net: None,
            runtime: None,
        }
    }
}

impl MediaPickerScreen {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        db: &Database,
    ) -> Option<Screen> {
        ui.heading(RichText::new("Прикрепить файл").strong());
        ui.add_space(16.0);

        ui.label(RichText::new("Путь к файлу:").color(Theme::FG_SECONDARY).small());
        ui.text_edit_singleline(&mut self.file_path);
        ui.add_space(8.0);

        ui.horizontal(|ui| {
            if ui.button("Обзор…").clicked() {
                self.error = Some("Файловый диалог будет добавлен в следующей итерации".to_string());
            }
            if ui.button("Отправить").clicked() {
                if self.file_path.is_empty() {
                    self.error = Some("Укажите путь к файлу".to_string());
                } else {
                    let path = Path::new(&self.file_path);
                    let filename = path.file_name().and_then(|n| n.to_str()).unwrap_or("file").to_string();
                    let data = match std::fs::read(path) {
                        Ok(d) => d,
                        Err(e) => {
                            self.error = Some(format!("Не удалось прочитать файл: {e}"));
                            return None;
                        }
                    };
                    let ct = match encrypt_file_stream(&data) {
                        Ok(c) => c.0,
                        Err(e) => {
                            self.error = Some(format!("Шифрование не удалось: {e}"));
                            return None;
                        }
                    };
                    if let Some(net) = &self.net {
                        if let Some(handle) = &self.runtime {
                            let channel_id = self.channel_id.clone();
                            let filename = filename.clone();
                            let net = net.clone();
                            let handle = handle.clone();
                            handle.spawn(async move {
                                let _ = net.upload_file(&channel_id, &filename, "application/octet-stream", &ct).await;
                            });
                            return Some(Screen::DmView);
                        }
                    }
                    let media = crate::models::MediaFile {
                        id: uuid::Uuid::new_v4().to_string(),
                        channel_id: self.channel_id.clone(),
                        sender_id: self.current_user_id.clone(),
                        filename,
                        content_type: "application/octet-stream".to_string(),
                        size: data.len() as i64,
                        file_path: self.file_path.clone(),
                        thumbnail_path: None,
                        timestamp: chrono::Utc::now().timestamp(),
                        message_id: None,
                    };
                    if db.save_media_file(&media).is_ok() {
                        return Some(Screen::DmView);
                    } else {
                        self.error = Some("Не удалось сохранить файл".to_string());
                    }
                }
            }
            if ui.button("Отмена").clicked() {
                return Some(Screen::DmView);
            } else {
                None
            }
        });

        if let Some(err) = &self.error {
            ui.colored_label(Theme::STATUS_ERROR, RichText::new(err).small());
        }

        None
    }
}
