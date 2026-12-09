use crate::models::MediaFile;
use crate::net::WhisperNetClient;
use crate::theme::Theme;
use egui::{RichText};
use tokio::runtime::Handle;

pub struct MediaViewScreen {
    pub media: Vec<MediaFile>,
    pub net: Option<WhisperNetClient>,
    pub runtime: Option<Handle>,
    pub status: Option<String>,
}

impl Default for MediaViewScreen {
    fn default() -> Self {
        Self { media: Vec::new(), net: None, runtime: None, status: None }
    }
}

impl MediaViewScreen {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn show(&mut self, ui: &mut egui::Ui) {
        ui.heading(RichText::new("Медиафайлы").strong());
        ui.add_space(8.0);

        if let Some(status) = &self.status {
            ui.colored_label(Theme::STATUS_ERROR, RichText::new(status).small());
            ui.add_space(4.0);
        }

        egui::ScrollArea::vertical().show(ui, |ui| {
            egui::Grid::new("media_grid").num_columns(3).spacing([8.0, 8.0]).show(ui, |ui| {
                for media in &self.media {
                    ui.vertical(|ui| {
                        ui.add_space(4.0);
                        let img_response = ui.image(egui::load::SizedTexture::new(
                            egui::TextureId::default(),
                            egui::vec2(64.0, 64.0),
                        ));
                        if img_response.clicked() {
                            if let (Some(net), Some(handle)) = (&self.net, &self.runtime) {
                                let url = media.file_path.clone();
                                let net = net.clone();
                                let handle = handle.clone();
                                handle.spawn(async move {
                                    let _ = net.download_file(&url, &[0u8; 32]).await;
                                });
                            } else {
                                self.status = Some("Сеть не инициализирована".to_string());
                            }
                        }
                        ui.label(RichText::new(&media.filename).small());
                        ui.label(RichText::new(format!("{} байт", media.size)).color(Theme::FG_MUTED).small());
                    });
                    ui.end_row();
                }
            });
        });
    }
}
