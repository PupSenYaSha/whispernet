use crate::db::Database;
use crate::models::{DmChannel, User};
use crate::net::WhisperNetClient;
use crate::theme::Theme;
use egui::RichText;

pub struct DmListScreen {
    pub dms: Vec<DmChannel>,
    pub users: Vec<User>,
    pub found: Vec<User>,
    pub search: String,
    pub selected_dm: Option<usize>,
}

impl Default for DmListScreen {
    fn default() -> Self {
        Self { dms: Vec::new(), users: Vec::new(), found: Vec::new(), search: String::new(), selected_dm: None }
    }
}

impl DmListScreen {
    pub fn new() -> Self {
        Self::default()
    }

    /// Клик по найденному пользователю или существующему DM-каналу возвращает (peer_id, nickname).
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        db: &Database,
        net: &WhisperNetClient,
        current_user_id: &str,
        found: &[User],
    ) -> Option<(String, String)> {
        self.found = found.to_vec();

        ui.heading(RichText::new("Личные сообщения").strong());
        ui.add_space(8.0);

        ui.horizontal(|ui| {
            ui.label(RichText::new("Поиск пользователя:").color(Theme::FG_SECONDARY).small());
            ui.text_edit_singleline(&mut self.search);
            if ui.button("Найти").clicked() && !self.search.trim().is_empty() {
                net.send_search_users(self.search.trim());
            }
        });
        ui.add_space(8.0);

        let mut chosen: Option<(String, String)> = None;

        if !self.found.is_empty() {
            ui.label(RichText::new("Найдены:").color(Theme::FG_MUTED).small());
            egui::ScrollArea::vertical().max_height(160.0).show(ui, |ui| {
                for user in &self.found {
                    if ui.selectable_label(false, RichText::new(&user.nickname).strong()).clicked() {
                        chosen = Some((user.id.clone(), user.nickname.clone()));
                    }
                }
            });
            ui.separator();
        }

        if self.dms.is_empty() {
            if let Ok(channels) = db.get_dm_channels(current_user_id) {
                self.dms = channels;
            }
        }

        egui::ScrollArea::vertical().show(ui, |ui| {
            if self.dms.is_empty() && self.found.is_empty() {
                ui.label(RichText::new("Нет личных чатов").color(Theme::FG_MUTED).small());
            }
            for dm in &self.dms {
                let other_id = if dm.user_id_a == current_user_id { &dm.user_id_b } else { &dm.user_id_a };
                let label = self.users.iter().find(|u| u.id == *other_id).map(|u| u.nickname.clone()).unwrap_or_else(|| {
                    let s = other_id.as_str();
                    format!("{}", &s[..8.min(s.len())])
                });
                if ui.selectable_label(false, RichText::new(&label).strong()).clicked() {
                    let peer_nick = self.users.iter().find(|u| u.id == *other_id).map(|u| u.nickname.clone()).unwrap_or_else(|| {
                        let s = other_id.as_str();
                        format!("{}", &s[..8.min(s.len())])
                    });
                    chosen = Some((other_id.clone(), peer_nick));
                }
            }
        });

        ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
            ui.label(RichText::new("WhisperNet — локальная история").color(Theme::FG_MUTED).small());
        });

        chosen
    }
}
