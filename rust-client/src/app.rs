use crate::crypto::{IdentityKeys, PreKeyBundle};
use crate::db::Database;
use crate::models::{Chat, ChatType, Screen, User};
use crate::net::{ServerEvent, WhisperNetClient};
use crate::screens::app_lock::AppLock;
use crate::screens::auth::AuthScreen;
use crate::screens::chat_list::ChatListScreen;
use crate::screens::chat_view::ChatViewScreen;
use crate::screens::create_group::CreateGroupScreen;
use crate::screens::dm_list::DmListScreen;
use crate::screens::dm_view::DmViewScreen;
use crate::screens::media_picker::MediaPickerScreen;
use crate::screens::media_view::MediaViewScreen;
use crate::screens::register_pow::RegisterPowScreen;
use crate::secure_store::SecureStore;
use crate::theme::Theme;
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use egui::{CentralPanel, RichText};
use rand::rngs::OsRng;
use rand::RngCore;
use serde_json::json;
use std::fs;
use std::sync::{Arc, Mutex};
use std::path::PathBuf;

pub struct WhisperNetApp {
    pub db: Database,
    pub runtime: tokio::runtime::Runtime,
    pub net: WhisperNetClient,
    pub ws_events: tokio::sync::mpsc::Receiver<ServerEvent>,
    pub device_id: String,
    pub screen: Screen,
    pub auth: AuthScreen,
    pub register_pow: RegisterPowScreen,
    pub chat_list: ChatListScreen,
    pub chat_view: ChatViewScreen,
    pub dm_list: DmListScreen,
    pub dm_view: DmViewScreen,
    pub create_group: CreateGroupScreen,
    pub media_picker: MediaPickerScreen,
    pub media_view: MediaViewScreen,
    pub secure_store: Option<SecureStore>,
    pub app_lock: AppLock,
    pub profile: crate::screens::profile::ProfileModal,
    pub settings: crate::screens::settings::SettingsPanel,
    pub change_password: crate::change_password::ChangePasswordState,
    pub drafts: crate::drafts::DraftStore,
    pub presence: crate::presence::TypingState,
    pub dm_pinned: crate::pinned::PinnedBar,
    pub dm_search: crate::chat_search::ChatSearch,
    pub dm_report: crate::report::ReportState,
    pub chat_pinned: crate::pinned::PinnedBar,
    pub chat_search: crate::chat_search::ChatSearch,
    pub chat_drafts: crate::drafts::DraftStore,
    pub group_ops: crate::group_ops::GroupOpsState,
    pub current_user: Option<User>,
    pub status_message: Option<String>,
}

fn data_dir() -> PathBuf {
    dirs::data_dir().unwrap_or_default().join("whispernet_rust")
}

fn load_or_create_device_id() -> String {
    let dir = data_dir();
    let _ = fs::create_dir_all(&dir);
    let file = dir.join("device_id");
    if let Ok(s) = fs::read_to_string(&file) {
        let t = s.trim().to_string();
        if !t.is_empty() {
            return t;
        }
    }
    let id = uuid::Uuid::new_v4().to_string();
    let _ = fs::write(&file, &id);
    id
}

fn dm_channel_for(me: &str, peer: &str) -> String {
    if me < peer { format!("dm:{me}:{peer}") } else { format!("dm:{peer}:{me}") }
}

impl WhisperNetApp {
    pub fn new() -> Self {
        let db = Database::new().expect("не удалось инициализировать БД");
        let device_id = load_or_create_device_id();
        let current_user = db.get_current_user().unwrap_or(None);

        let runtime = tokio::runtime::Runtime::new().expect("не удалось запустить tokio runtime");
        let net = WhisperNetClient::new("http://127.0.0.1:50025".to_string());
        let ws_events = net.start(runtime.handle().clone());

        let screen = if current_user.is_some() { Screen::ChatList } else { Screen::Auth };

        Self {
            db,
            runtime,
            net,
            ws_events,
            device_id: device_id.clone(),
            screen,
            auth: AuthScreen::new(),
            register_pow: RegisterPowScreen::new(),
            chat_list: ChatListScreen::new(),
            chat_view: ChatViewScreen::new(),
            dm_list: DmListScreen::new(),
            dm_view: DmViewScreen::new(),
            create_group: CreateGroupScreen::new(),
            media_picker: MediaPickerScreen::new(),
            media_view: MediaViewScreen::new(),
            secure_store: Some(SecureStore::new(data_dir())),
            app_lock: AppLock::new(data_dir()),
            profile: crate::screens::profile::ProfileModal::new(),
            settings: crate::screens::settings::SettingsPanel::new(),
            change_password: crate::change_password::ChangePasswordState::new(),
            drafts: crate::drafts::DraftStore::new(Arc::new(SecureStore::new(data_dir()))),
            presence: crate::presence::TypingState::new(),
            dm_pinned: crate::pinned::PinnedBar::new(String::new()),
            dm_search: crate::chat_search::ChatSearch::new(true),
            dm_report: crate::report::ReportState::new(String::new(), String::new()),
            chat_pinned: crate::pinned::PinnedBar::new(String::new()),
            chat_search: crate::chat_search::ChatSearch::new(false),
            chat_drafts: crate::drafts::DraftStore::new(Arc::new(SecureStore::new(data_dir()))),
            group_ops: crate::group_ops::GroupOpsState::new(),
            current_user,
            status_message: None,
        }
    }

    fn drain_events(&mut self) {
        loop {
            match self.ws_events.try_recv() {
                Ok(ev) => self.handle_event(ev),
                Err(tokio::sync::mpsc::error::TryRecvError::Empty) => break,
                Err(tokio::sync::mpsc::error::TryRecvError::Disconnected) => break,
            }
        }
        if let Some(nonce) = self.register_pow.take_solution() {
            if let Some((nick, pass)) = self.register_pow.pending_credentials() {
                let challenge = self.register_pow.challenge_string().unwrap_or_default();
                self.net.send_auth_register(&nick, &pass, &self.device_id, "WhisperNet Desktop Rust", Some(&challenge), Some(nonce));
                self.register_pow.mark_sent();
            }
        }
        // DM: при открытом DmView без готовой сессии — инициализируем (бандл подставится из PrekeyBundles).
        let (need_session, my_id, my_nick, peer, peer_nick) = match &self.current_user {
            Some(user) if self.screen == Screen::DmView => {
                let peer = self.dm_view.peer_user_id.clone();
                (self.dm_view.dm_crypto.is_none() && !peer.is_empty(), user.id.clone(), user.nickname.clone(), peer, self.dm_view.peer_nickname.clone())
            }
            _ => (false, String::new(), String::new(), String::new(), String::new()),
        };
        if need_session {
            self.dm_view.ensure_session(&self.db, &my_id, &my_nick, &peer, &peer_nick, None);
        }
    }

    fn handle_event(&mut self, ev: ServerEvent) {
        match ev {
            ServerEvent::Connected | ServerEvent::Disconnected(_) => {}
            ServerEvent::AuthPowChallenge { challenge, bits } => {
                self.register_pow.start_solving(challenge, bits);
            }
            ServerEvent::AuthSuccess { upload_token, user_id } => {
                self.net.set_token(upload_token.clone());
                self.net.set_user_id(user_id.clone());
                let nick = self.auth.nickname.trim().to_string();
                self.dm_view.current_user_id = user_id.clone();
                if !nick.is_empty() && !user_id.is_empty() {
                    let user = match self.db.create_user(&nick, None) {
                        Ok(u) => u,
                        Err(_) => User { id: user_id.clone(), nickname: nick.clone(), public_key: None, created_at: chrono::Utc::now().timestamp() },
                    };
                    self.current_user = Some(user.clone());
                    self.chat_view.current_user_id = user.id.clone();
                    self.chat_view.current_nickname = user.nickname.clone();
                    self.dm_view.current_user_id = user.id.clone();
                    self.dm_view.current_nickname = user.nickname.clone();

                    let identity = IdentityKeys::generate();
                    let bundle = PreKeyBundle::generate(&identity, &mut OsRng);
                    let identity_public_b64 = STANDARD.encode(&identity.x25519_public_bytes);
                    let spk = &bundle.signed_prekey;
                    let spk_public_b64 = STANDARD.encode(&spk.public_bytes());
                    let signature_b64 = STANDARD.encode(&spk.signature);
                    let _ = self.db.save_prekey_bundle(&user.id, &identity_public_b64, 1, &spk_public_b64, &signature_b64);

                    let store_dir = data_dir();
                    let store = SecureStore::new(store_dir);
                    let _ = store.unlock(&self.auth.password);
                    let _ = store.save_identity_keys(&identity);
                    let _ = store.save_prekey_bundle(&bundle);

                    // one-time prekeys: generate + upload, then store
                    let mut otpks: Vec<([u8; 32], [u8; 32])> = Vec::new();
                    for _ in 0..20 {
                        let mut sec = [0u8; 32];
                        OsRng.fill_bytes(&mut sec);
                        let pub_bytes = x25519_dalek::x25519(sec, x25519_dalek::X25519_BASEPOINT_BYTES);
                        otpks.push((sec, pub_bytes));
                    }
                    let otpk_json = serde_json::json!(otpks.iter().map(|(_s,p)| {
                        serde_json::json!({"publicKey": STANDARD.encode(p), "keyId": rand::random::<u32>() % 1000})
                    }).collect::<Vec<_>>());
                    self.net.send_prekey_upload(serde_json::json!({
                        "identityKey": identity_public_b64,
                        "ed25519PublicKey": STANDARD.encode(&identity.verifying_key_bytes()),
                        "signedPrekey": { "publicKey": spk_public_b64, "signature": signature_b64 },
                        "oneTimePrekey": otpk_json,
                        "version": 1,
                    }));
                    // persist one-time prekey secrets for later unsealing
                    for (i,(sec,_pub)) in otpks.iter().enumerate() {
                        let _ = store.save_one_time_prekey(i as u32, sec);
                    }

                    self.net.send_group_list();
                    self.net.send_history_request("chat_history", "general", 100);
                    self.screen = Screen::ChatList;
                    self.status_message = Some("Вход выполнен".to_string());
                }
                self.auth.loading = false;
                self.register_pow.loading = false;
            }
            ServerEvent::AuthFailure { reason } | ServerEvent::Error { code: _, message: reason } => {
                self.auth.error = Some(reason.clone());
                self.auth.loading = false;
                self.register_pow.error = Some(reason);
                self.register_pow.loading = false;
            }
            ServerEvent::TwoFactorRequired => {
                self.auth.error = Some("Требуется второй фактор".to_string());
                self.auth.loading = false;
            }
            ServerEvent::PrekeyUploaded => {}
            ServerEvent::PrekeyBundles { bundles, identity_keys } => {
                // Передаём бандл собеседника в dm_crypto.ensure_session при открытом DmView.
                if self.screen == Screen::DmView && !self.dm_view.peer_user_id.is_empty() {
                    let peer = self.dm_view.peer_user_id.clone();
                    let my_id = self.dm_view.current_user_id.clone();
                    let my_nick = self.dm_view.current_nickname.clone();
                    let peer_nick = self.dm_view.peer_nickname.clone();
                    if let Some(bundle) = bundles.first().cloned() {
                        let bundle_json = json!({
                            "identityKey": bundle.get("identityKey"),
                            "signedPrekey": bundle.get("signedPrekey"),
                            "identityKeys": identity_keys,
                        });
                        self.dm_view.ensure_session(&self.db, &my_id, &my_nick, &peer, &peer_nick, Some(&bundle_json));
                    }
                    let channel = self.dm_view.channel_id.clone();
                    self.net.send_history_request("dm_history", &channel, 100);
                }
            }
            ServerEvent::PrekeysChanged { .. } => {}
            ServerEvent::DmMessage(value) => {
                let my_id = self.current_user.as_ref().map(|u| u.id.clone()).unwrap_or_default();
                if !my_id.is_empty() {
                    self.dm_view.on_server_dm(&self.db, &value, &my_id);
                }
            }
            ServerEvent::ChatMessage(value) | ServerEvent::GroupMessage(value) | ServerEvent::History(value) => {
                self.chat_view.add_server_message(&self.db, &value);
            }
            ServerEvent::GroupCreated(value) | ServerEvent::GroupList(value) => {
                let items = if value.is_array() { value.as_array().cloned().unwrap_or_default() } else { vec![value] };
                for item in items {
                    let id = item.get("groupId").and_then(|v| v.as_str()).or_else(|| item.get("id").and_then(|v| v.as_str())).unwrap_or("").to_string();
                    let name = item.get("name").and_then(|v| v.as_str()).unwrap_or("Группа").to_string();
                    if id.is_empty() {
                        continue;
                    }
                    let is_channel = item.get("isChannel").and_then(|v| v.as_bool()).unwrap_or(false);
                    let chat = Chat {
                        id: id.clone(),
                        name,
                        chat_type: if is_channel { ChatType::Channel } else { ChatType::Group },
                        created_by: self.current_user.as_ref().map(|u| u.id.clone()).unwrap_or_default(),
                        created_at: chrono::Utc::now().timestamp(),
                        description: None,
                        is_private: true,
                        is_channel,
                        invite_code: item.get("inviteCode").and_then(|v| v.as_str()).map(|s| s.to_string()),
                        my_role: "admin".to_string(),
                        member_count: 1,
                    };
                    if !self.chat_list.chats.iter().any(|c| c.id == id) {
                        self.chat_list.chats.push(chat);
                    }
                }
            }
            ServerEvent::SearchUsers(value) => {
                let results = value.get("results").and_then(|v| v.as_array()).cloned().unwrap_or_default();
                let mut found = Vec::new();
                for r in results {
                    let id = r.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
                    let nickname = r.get("nickname").and_then(|v| v.as_str()).unwrap_or("").to_string();
                    if !id.is_empty() {
                        found.push(User { id, nickname, public_key: None, created_at: 0 });
                    }
                }
                self.dm_list.found = found;
            }
        }
    }
}

impl eframe::App for WhisperNetApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.drain_events();
        Theme::style(ctx);

        match self.screen {
            Screen::Auth => {
                CentralPanel::default().show(ctx, |ui| {
                    ui.vertical_centered(|ui| {
                        ui.add_space(40.0);
                        ui.heading(RichText::new("WhisperNet").color(Theme::ACCENT_PRIMARY).strong());
                        ui.label(RichText::new("Modern minimalist messenger").color(Theme::FG_MUTED).small());
                        ui.add_space(30.0);

                        ui.horizontal(|ui| {
                            let login_selected = self.auth.mode == crate::screens::auth::AuthMode::Login;
                            let register_selected = self.auth.mode == crate::screens::auth::AuthMode::Register;
                            if ui.selectable_label(login_selected, "Войти").clicked() {
                                self.auth.mode = crate::screens::auth::AuthMode::Login;
                                self.auth.error = None;
                            }
                            if ui.selectable_label(register_selected, "Регистрация").clicked() {
                                self.screen = Screen::RegisterPow;
                            }
                        });
                        ui.add_space(20.0);

                        if let Some(s) = self.auth.show(ui, &self.db, &self.net, &self.device_id) {
                            self.screen = s;
                        }
                        if self.auth.loading {
                            ui.spinner();
                        }
                        if let Some(err) = &self.auth.error {
                            ui.colored_label(Theme::STATUS_ERROR, RichText::new(err).small());
                        }
                    });
                });
            }
            Screen::RegisterPow => {
                CentralPanel::default().show(ctx, |ui| {
                    let _ = self.register_pow.show(ui, &self.db, &self.net, &self.device_id);
                    if let Some(err) = &self.register_pow.error {
                        ui.colored_label(Theme::STATUS_ERROR, RichText::new(err).small());
                    }
                });
            }
            Screen::ChatList => {
                egui::TopBottomPanel::top("top_panel").show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        if ui.button("💬 Личные").clicked() {
                            self.screen = Screen::DmList;
                        }
                        if ui.button("👥 Группы").clicked() {
                            self.screen = Screen::ChatList;
                        }
                        if ui.button("➕ Новый чат").clicked() {
                            self.screen = Screen::CreateGroup;
                        }
                        if ui.button("📎 Медиа").clicked() {
                            self.screen = Screen::MediaView;
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::RIGHT), |ui| {
                            if ui.button("Выйти").clicked() {
                                self.current_user = None;
                                self.screen = Screen::Auth;
                                self.auth = AuthScreen::new();
                            }
                        });
                    });
                });

                egui::SidePanel::left("chat_list_panel")
                    .default_width(260.0)
                    .show(ctx, |ui| {
                        if let Some(user) = &self.current_user {
                            if let Some(sel) = self.chat_list.show(ui, &self.db, &self.net, &user.id, &user.nickname) {
                                if sel == "__create_group__" {
                                    self.screen = Screen::CreateGroup;
                                } else {
                                    self.chat_view.chat_id = sel.clone();
                                    self.screen = Screen::ChatView;
                                    self.net.send_history_request("chat_history", &sel, 100);
                                }
                            }
                        }
                    });

                CentralPanel::default().show(ctx, |ui| {
                    if self.current_user.is_some() {
                        ui.heading("Групповые чаты");
                        ui.label("Выберите чат слева.");
                    } else {
                        ui.heading("Войдите в аккаунт");
                    }
                });
            }
            Screen::CreateGroup => {
                egui::TopBottomPanel::top("top_panel").show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        if ui.button("← Назад").clicked() {
                            self.screen = Screen::ChatList;
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::RIGHT), |ui| {
                            if ui.button("Выйти").clicked() {
                                self.current_user = None;
                                self.screen = Screen::Auth;
                                self.auth = AuthScreen::new();
                            }
                        });
                    });
                });

                CentralPanel::default().show(ctx, |ui| {
                    ui.vertical_centered(|ui| {
                        if let Some(user) = &self.current_user {
                            if let Some(chat) = self.create_group.show(ui, &self.db, &self.net, &user.id) {
                                self.chat_list.chats.push(chat.clone());
                                self.chat_view.chat_id = chat.id.clone();
                                self.screen = Screen::ChatView;
                                self.net.send_history_request("chat_history", &chat.id, 100);
                            }
                        }
                    });
                });
            }
            Screen::ChatView => {
                let chat_id = self.chat_view.chat_id.clone();
                CentralPanel::default().show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        if ui.button("📎 Вложение").clicked() {
                            self.media_picker.channel_id = chat_id.clone();
                            self.media_picker.current_user_id = self.current_user.as_ref().map(|u| u.id.clone()).unwrap_or_default();
                            self.screen = Screen::MediaPicker;
                        }
                    });
                    if let Some(user) = &self.current_user {
                        self.chat_view.show(ui, &self.db, &chat_id, &self.net, &user.id, &user.nickname, &mut self.dm_pinned, &mut self.chat_search, &mut self.drafts, &mut self.group_ops);
                    }
                });
            }
            Screen::DmList => {
                egui::TopBottomPanel::top("top_panel").show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        if ui.button("👥 Группы").clicked() {
                            self.screen = Screen::ChatList;
                        }
                        if ui.button("💬 Личные").clicked() {
                            self.screen = Screen::DmList;
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::RIGHT), |ui| {
                            if ui.button("Выйти").clicked() {
                                self.current_user = None;
                                self.screen = Screen::Auth;
                                self.auth = AuthScreen::new();
                            }
                        });
                    });
                });

                egui::SidePanel::left("dm_list_panel")
                    .default_width(260.0)
                    .show(ctx, |ui| {
                        if let Some(user) = &self.current_user {
                            let found = self.dm_list.found.clone();
                            if let Some((peer_id, peer_nick)) = self.dm_list.show(ui, &self.db, &self.net, &user.id, &found) {
                                // Открыть DM: найти/создать канал, показать DmView, запросить prekey + историю.
                                let channel = self.db.get_dm_channels(&user.id)
                                    .ok()
                                    .and_then(|chs| chs.into_iter().find(|c| c.user_id_a == peer_id || c.user_id_b == peer_id))
                                    .map(|c| c.id.clone())
                                    .unwrap_or_else(|| {
                                        let id = self.db.create_dm_channel(&user.id, &peer_id).unwrap_or_else(|_| dm_channel_for(&user.id, &peer_id));
                                        id
                                    });
                                self.dm_view.channel_id = channel.clone();
                                self.dm_view.peer_user_id = peer_id.clone();
                                self.dm_view.peer_nickname = peer_nick.clone();
                                let peer_for_session = peer_id.clone();
                                let peer_nick_for_session = peer_nick.clone();
                                self.dm_view.ensure_session(&self.db, &user.id, &user.nickname, &peer_for_session, &peer_nick_for_session, None);
                                self.net.send_prekey_fetch(&peer_id);
                                self.net.send_history_request("dm_history", &channel, 100);
                                self.dm_list.found.clear();
                                self.dm_list.search.clear();
                            }
                        }
                    });

                CentralPanel::default().show(ctx, |ui| {
                    ui.heading("Выберите беседу слева");
                });
            }
            Screen::DmView => {
                ui_horizontal_attachment(ctx, self);
                let channel_id = self.dm_view.channel_id.clone();
                let peer_user_id = self.dm_view.peer_user_id.clone();
                let my_id = self.current_user.as_ref().map(|u| u.id.clone()).unwrap_or_default();
                let my_nick = self.current_user.as_ref().map(|u| u.nickname.clone()).unwrap_or_default();
                CentralPanel::default().show(ctx, |ui| {
                    self.dm_view.show(
                        ui,
                        &self.db,
                        &channel_id,
                        &peer_user_id,
                        &my_id,
                        &my_nick,
                        &self.net,
                        &mut self.dm_pinned,
                        &mut self.dm_search,
                        &mut self.drafts,
                        &mut self.presence,
                        &mut self.dm_report,
                    );
                });
            }
            Screen::Profile => {
                CentralPanel::default().show(ctx, |ui| {
                    if self.profile.ui(ctx, &self.net, &self.secure_store.as_ref().unwrap()) {
                        self.screen = Screen::ChatList;
                    }
                });
            }
            Screen::Settings => {
                CentralPanel::default().show(ctx, |ui| {
                    if self.settings.ui(ctx, &self.net, &self.secure_store.as_ref().unwrap()) {
                        self.screen = Screen::ChatList;
                    }
                });
            }
            Screen::ChangePassword => {
                CentralPanel::default().show(ctx, |ui| {
                    ui.heading("Change password");
                    if ui.button("Back").clicked() {
                        self.screen = Screen::Settings;
                    }
                });
            }
            Screen::MediaPicker => {
                CentralPanel::default().show(ctx, |ui| {
                    if let Some(screen) = self.media_picker.show(ui, &self.db) {
                        self.screen = screen;
                    }
                });
            }
            Screen::MediaView => {
                CentralPanel::default().show(ctx, |ui| {
                    self.media_view.show(ui);
                });
            }
        }
    }
}

fn ui_horizontal_attachment(ctx: &egui::Context, app: &mut WhisperNetApp) {
    egui::TopBottomPanel::top("dm_top_panel").show(ctx, |ui| {
        ui.horizontal(|ui| {
            if ui.button("👥 Группы").clicked() {
                app.screen = Screen::ChatList;
            }
            if ui.button("💬 Личные").clicked() {
                app.screen = Screen::DmList;
            }
            if ui.button("📎 Вложение").clicked() {
                app.media_picker.channel_id = app.dm_view.channel_id.clone();
                app.media_picker.current_user_id = app.current_user.as_ref().map(|u| u.id.clone()).unwrap_or_default();
                app.screen = Screen::MediaPicker;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::RIGHT), |ui| {
                if ui.button("Выйти").clicked() {
                    app.current_user = None;
                    app.screen = Screen::Auth;
                    app.auth = AuthScreen::new();
                }
            });
        });
    });
}
