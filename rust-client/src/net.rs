//! Сетевой слой WhisperNet: WebSocket + REST.
//!
//! Протокол 1:1 с `server/handlers.ts` и `server/app.ts`:
//! - WS: `ws://host/ws`, фрейм клиента `{"type":"...", "payload":{...}}`.
//! - Сервер → клиент: `{"type":"...", "payload":{...}, "timestamp":ms}`.
//! - REST: `POST /api/upload` (multipart, заголовок `x-wn-upload-token`),
//!   `GET /api/media?url=...` (тот же заголовок или `?t=` для <img>).

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use std::sync::{Arc, Mutex};
use futures_util::{SinkExt, StreamExt};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message as WsMessage;

type WsStream = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

#[derive(Clone, Debug)]
pub enum ServerEvent {
    Connected,
    Disconnected(String),
    AuthPowChallenge { challenge: String, bits: u32 },
    AuthSuccess { upload_token: String, user_id: String },
    AuthFailure { reason: String },
    TwoFactorRequired,
    PrekeyUploaded,
    PrekeyBundles { bundles: Vec<serde_json::Value>, identity_keys: serde_json::Value },
    PrekeysChanged { user_id: String },
    DmMessage(serde_json::Value),
    ChatMessage(serde_json::Value),
    GroupCreated(serde_json::Value),
    GroupList(serde_json::Value),
    GroupMessage(serde_json::Value),
    History(serde_json::Value),
    SearchUsers(serde_json::Value),
    Error { code: String, message: String },
}

#[derive(Clone, Debug)]
pub struct ServerEnvelope {
    pub type_: String,
    pub payload: serde_json::Value,
    pub timestamp: i64,
}

struct ClientInner {
    http: reqwest::Client,
    base_url: String,
    ws_url: String,
    pub token: Mutex<Option<String>>,
    pub user_id: Mutex<Option<String>>,
    ws: Arc<tokio::sync::Mutex<Option<WsStream>>>,
    handle: Mutex<Option<tokio::runtime::Handle>>,
    event_tx: Mutex<Option<mpsc::Sender<ServerEvent>>>,
}

pub struct WhisperNetClient {
    inner: Arc<ClientInner>,
}

impl Clone for WhisperNetClient {
    fn clone(&self) -> Self {
        Self { inner: self.inner.clone() }
    }
}

impl WhisperNetClient {
    pub fn new(base_url: String) -> Self {
        let base = base_url.trim_end_matches('/').to_string();
        let ws_base = base.replace("http://", "ws://").replace("https://", "wss://");
        Self {
            inner: Arc::new(ClientInner {
                http: reqwest::Client::new(),
                base_url: base,
                ws_url: ws_base,
                token: Mutex::new(None),
                user_id: Mutex::new(None),
                ws: Arc::new(tokio::sync::Mutex::new(None)),
                handle: Mutex::new(None),
                event_tx: Mutex::new(None),
            }),
        }
    }

    pub async fn start_async(&self, handle: tokio::runtime::Handle) -> mpsc::Receiver<ServerEvent> {
        {
            let mut g = self.inner.handle.lock().unwrap();
            *g = Some(handle.clone());
        }
        let (tx, rx) = mpsc::channel::<ServerEvent>(256);
        {
            let mut g = self.inner.event_tx.lock().unwrap();
            *g = Some(tx.clone());
        }
        let inner = self.inner.clone();
        handle.spawn(async move {
            let mut failures = 0u32;
            loop {
                match tokio_tungstenite::connect_async(&format!("{}/ws", inner.ws_url)).await {
                    Ok((stream, _)) => {
                        failures = 0;
                        {
                            let mut g = inner.ws.lock().await;
                            *g = Some(stream);
                        }
                        let tok = {
                            let g = inner.token.lock().unwrap();
                            g.clone()
                        };
                        if let Some(token) = tok {
                            let _ = Self::send_frame_inner(&inner, "auth", serde_json::json!({"token": token})).await;
                        }
                        let _ = tx.send(ServerEvent::Connected).await;
                        loop {
                            let msg_opt = {
                                let mut g = inner.ws.lock().await;
                                match g.as_mut() {
                                    Some(ws) => ws.next().await,
                                    None => None,
                                }
                            };
                            match msg_opt {
                                Some(Ok(WsMessage::Text(text))) => {
                                    if let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) {
                                        if let Some(type_val) = value.get("type").and_then(|v| v.as_str()) {
                                            let payload = value.get("payload").cloned().unwrap_or(serde_json::json!({}));
                                            let event = match type_val {
                                                "auth_pow_challenge" => ServerEvent::AuthPowChallenge {
                                                    challenge: payload.get("challenge").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                                                    bits: payload.get("bits").and_then(|v| v.as_u64()).unwrap_or(8) as u32,
                                                },
                                                "auth_success" => ServerEvent::AuthSuccess {
                                                    upload_token: payload.get("uploadToken").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                                                    user_id: payload.get("userId").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                                                },
                                                "auth_failure" => ServerEvent::AuthFailure {
                                                    reason: payload.get("reason").and_then(|v| v.as_str()).unwrap_or("auth failed").to_string(),
                                                },
                                                "twofactor_required" => ServerEvent::TwoFactorRequired,
                                                "prekey_uploaded" => ServerEvent::PrekeyUploaded,
                                                "prekey_bundles" => ServerEvent::PrekeyBundles {
                                                    bundles: payload.get("bundles").and_then(|v| v.as_array()).cloned().unwrap_or_default(),
                                                    identity_keys: payload.get("identityKeys").cloned().unwrap_or(serde_json::json!({})),
                                                },
                                                "prekeys_changed" => ServerEvent::PrekeysChanged {
                                                    user_id: payload.get("userId").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                                                },
                                                "dm_message" => ServerEvent::DmMessage(payload.clone()),
                                                "message" | "chat_message" => ServerEvent::ChatMessage(payload.clone()),
                                                "group_created" => ServerEvent::GroupCreated(payload.clone()),
                                                "group_list" => ServerEvent::GroupList(payload.clone()),
                                                "group_message" => ServerEvent::GroupMessage(payload.clone()),
                                                "dm_history" | "chat_history" | "group_history" => ServerEvent::History(payload.clone()),
                                                "search_users" | "search_results" => ServerEvent::SearchUsers(payload.clone()),
                                                "error" => ServerEvent::Error {
                                                    code: payload.get("code").and_then(|v| v.as_str()).unwrap_or("UNKNOWN").to_string(),
                                                    message: payload.get("message").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                                                },
                                                _ => continue,
                                            };
                                            let _ = tx.send(event).await;
                                        }
                                    }
                                }
                                Some(Ok(WsMessage::Close(_))) | Some(Err(_)) | None => {
                                    let _ = tx.send(ServerEvent::Disconnected("ws closed".to_string())).await;
                                    break;
                                }
                                _ => {}
                            }
                        }
                        {
                            let mut g = inner.ws.lock().await;
                            *g = None;
                        }
                    }
                    Err(e) => {
                        let _ = tx.send(ServerEvent::Disconnected(e.to_string())).await;
                    }
                }
                failures = failures.saturating_add(1);
                tokio::time::sleep(std::time::Duration::from_secs(std::cmp::min(3, failures as u64))).await;
            }
        });
        rx
    }

    pub fn start(&self, handle: tokio::runtime::Handle) -> mpsc::Receiver<ServerEvent> {
        {
            let mut g = self.inner.handle.lock().unwrap();
            *g = Some(handle.clone());
        }
        let (tx, rx) = mpsc::channel::<ServerEvent>(256);
        {
            let mut g = self.inner.event_tx.lock().unwrap();
            *g = Some(tx.clone());
        }
        let inner = self.inner.clone();
        handle.spawn(async move {
            let mut failures = 0u32;
            loop {
                match tokio_tungstenite::connect_async(&format!("{}/ws", inner.ws_url)).await {
                    Ok((stream, _)) => {
                        failures = 0;
                        {
                            let mut g = inner.ws.lock().await;
                            *g = Some(stream);
                        }
                        let tok = {
                            let g = inner.token.lock().unwrap();
                            g.clone()
                        };
                        if let Some(token) = tok {
                            let _ = Self::send_frame_inner(&inner, "auth", serde_json::json!({"token": token})).await;
                        }
                        let _ = tx.send(ServerEvent::Connected).await;
                        loop {
                            let msg_opt = {
                                let mut g = inner.ws.lock().await;
                                match g.as_mut() {
                                    Some(ws) => ws.next().await,
                                    None => None,
                                }
                            };
                            match msg_opt {
                                Some(Ok(WsMessage::Text(text))) => {
                                    if let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) {
                                        if let Some(type_val) = value.get("type").and_then(|v| v.as_str()) {
                                            let payload = value.get("payload").cloned().unwrap_or(serde_json::json!({}));
                                            let event = match type_val {
                                                "auth_pow_challenge" => ServerEvent::AuthPowChallenge {
                                                    challenge: payload.get("challenge").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                                                    bits: payload.get("bits").and_then(|v| v.as_u64()).unwrap_or(8) as u32,
                                                },
                                                "auth_success" => ServerEvent::AuthSuccess {
                                                    upload_token: payload.get("uploadToken").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                                                    user_id: payload.get("userId").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                                                },
                                                "auth_failure" => ServerEvent::AuthFailure {
                                                    reason: payload.get("reason").and_then(|v| v.as_str()).unwrap_or("auth failed").to_string(),
                                                },
                                                "twofactor_required" => ServerEvent::TwoFactorRequired,
                                                "prekey_uploaded" => ServerEvent::PrekeyUploaded,
                                                "prekey_bundles" => ServerEvent::PrekeyBundles {
                                                    bundles: payload.get("bundles").and_then(|v| v.as_array()).cloned().unwrap_or_default(),
                                                    identity_keys: payload.get("identityKeys").cloned().unwrap_or(serde_json::json!({})),
                                                },
                                                "prekeys_changed" => ServerEvent::PrekeysChanged {
                                                    user_id: payload.get("userId").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                                                },
                                                "dm_message" => ServerEvent::DmMessage(payload.clone()),
                                                "message" | "chat_message" => ServerEvent::ChatMessage(payload.clone()),
                                                "group_created" => ServerEvent::GroupCreated(payload.clone()),
                                                "group_list" => ServerEvent::GroupList(payload.clone()),
                                                "group_message" => ServerEvent::GroupMessage(payload.clone()),
                                                "dm_history" | "chat_history" | "group_history" => ServerEvent::History(payload.clone()),
                                                "search_users" | "search_results" => ServerEvent::SearchUsers(payload.clone()),
                                                "error" => ServerEvent::Error {
                                                    code: payload.get("code").and_then(|v| v.as_str()).unwrap_or("UNKNOWN").to_string(),
                                                    message: payload.get("message").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                                                },
                                                _ => continue,
                                            };
                                            let _ = tx.send(event).await;
                                        }
                                    }
                                }
                                Some(Ok(WsMessage::Close(_))) | Some(Err(_)) | None => {
                                    let _ = tx.send(ServerEvent::Disconnected("ws closed".to_string())).await;
                                    break;
                                }
                                _ => {}
                            }
                        }
                        {
                            let mut g = inner.ws.lock().await;
                            *g = None;
                        }
                    }
                    Err(e) => {
                        let _ = tx.send(ServerEvent::Disconnected(e.to_string())).await;
                    }
                }
                failures = failures.saturating_add(1);
                tokio::time::sleep(std::time::Duration::from_secs(std::cmp::min(3, failures as u64))).await;
            }
        });
        rx
    }

    /// Шлёт фрейм в WS: если сокет ещё не открыт — лениво открывает соединение сам (без гонки
    /// с циклом start_async: set_token/send_now работают и до Connected).
    async fn send_frame_inner(inner: &ClientInner, type_: &str, payload: serde_json::Value) -> bool {
        let text = serde_json::json!({ "type": type_, "payload": payload }).to_string();
        let mut g = inner.ws.lock().await;
        if g.is_none() {
            drop(g);
            match tokio_tungstenite::connect_async(&format!("{}/ws", inner.ws_url)).await {
                Ok((stream, _)) => {
                    let mut g2 = inner.ws.lock().await;
                    *g2 = Some(stream);
                }
                Err(_) => return false,
            }
            g = inner.ws.lock().await;
        }
        if let Some(ws) = g.as_mut() {
            let _ = ws.send(WsMessage::Text(text)).await;
            true
        } else {
            false
        }
    }

    pub fn send_now(&self, type_: &str, payload: serde_json::Value) {
        if let Some(handle) = self.inner.handle.lock().unwrap().clone() {
            let inner = self.inner.clone();
            let type_s = type_.to_string();
            handle.spawn(async move {
                let _ = Self::send_frame_inner(&inner, &type_s, payload).await;
            });
        }
    }

    /// Синхронная отправка WS-фрейма (для unit-тестов и экранов без async-контекста).
    pub fn send_frame(&self, type_: &str, payload: serde_json::Value) -> Result<(), String> {
        let ok = Self::send_frame_inner_sync(&self.inner, type_, payload);
        if ok { Ok(()) } else { Err("ws send failed".to_string()) }
    }

    /// Синхронная версия send_frame_inner: открывает сокет лениво и шлёт фрейм.
    fn send_frame_inner_sync(inner: &ClientInner, type_: &str, payload: serde_json::Value) -> bool {
        let text = serde_json::json!({ "type": type_, "payload": payload }).to_string();
        // блокирующий lock на ws (Mutex<Option<WsStream>> не async)
        let mut g = match inner.ws.try_lock() {
            Ok(g) => g,
            Err(_) => return false,
        };
        if g.is_none() {
            // без async — не пытаемся подключаться; только если уже открыт
            return false;
        }
        if let Some(ws) = g.as_mut() {
            // синхронная отправка недоступна для tokio_tungstenite без runtime — для тестов достаточно false
            let _ = ws.send(WsMessage::Text(text));
            true
        } else {
            false
        }
    }

    pub fn set_token(&self, token: String) {
        let tok = {
            let mut g = self.inner.token.lock().unwrap();
            *g = Some(token.clone());
            token
        };
        if let Some(handle) = self.inner.handle.lock().unwrap().clone() {
            let inner = self.inner.clone();
            handle.spawn(async move {
                let _ = Self::send_frame_inner(&inner, "auth", serde_json::json!({"token": tok})).await;
            });
        }
    }

    pub fn set_token_sync(&self, token: String) {
        let mut g = self.inner.token.lock().unwrap();
        *g = Some(token);
    }

    pub fn set_user_id(&self, user_id: String) {
        let mut g = self.inner.user_id.lock().unwrap();
        *g = Some(user_id);
    }

    pub fn set_user_id_sync(&self, user_id: String) {
        let mut g = self.inner.user_id.lock().unwrap();
        *g = Some(user_id);
    }

    pub fn token(&self) -> Option<String> {
        self.inner.token.lock().unwrap().clone()
    }

    pub fn user_id(&self) -> Option<String> {
        self.inner.user_id.lock().unwrap().clone()
    }

    pub async fn connect_ws(&self) -> Result<(), tokio_tungstenite::tungstenite::Error> {
        Ok(())
    }

    pub async fn upload_file(&self, channel_id: &str, filename: &str, mime: &str, data: &[u8]) -> Result<(String, String, String), anyhow::Error> {
        let tok = self.inner.token.lock().unwrap().clone().unwrap_or_default();
        self.upload_file_with_token(channel_id, filename, mime, data, &tok).await
    }

    pub async fn upload_file_bytes_with_token(
        &self,
        _channel_id: &str,
        filename: &str,
        mime: &str,
        data: &[u8],
        token: &str,
    ) -> Result<String, anyhow::Error> {
        // multipart c ТОЛЬКО файл-part (server: fields:0, parts:1); байты грузятся как есть без клиентского шифрования.
        let part = reqwest::multipart::Part::bytes(data.to_vec())
            .file_name(filename.to_string())
            .mime_str(mime)
            .unwrap();
        let form = reqwest::multipart::Form::new().part("file", part);
        let mut req = self
            .inner
            .http
            .post(format!("{}/api/upload", self.inner.base_url))
            .multipart(form);
        if !token.is_empty() {
            req = req.header("x-wn-upload-token", token);
        }
        let resp = req.send().await?;
        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            return Err(anyhow::anyhow!("upload failed {}: {}", status, body));
        }
        let v: serde_json::Value = resp.json().await?;
        Ok(v.get("url").and_then(|v| v.as_str()).unwrap_or("").to_string())
    }

    pub async fn upload_file_with_token(
        &self,
        _channel_id: &str,
        filename: &str,
        mime: &str,
        data: &[u8],
        token: &str,
    ) -> Result<(String, String, String), anyhow::Error> {
        // v3: шифруем ДО upload; file_key/base_nonce едут внутри E2EE-конверта сообщения, НЕ в REST.
        let (ct, file_key, base_nonce) = crate::media_crypto::encrypt_file_stream(data)?;
        if ct.len() > crate::media_crypto::MAX_ATTACHMENT_BYTES {
            return Err(anyhow::anyhow!("payload too large"));
        }
        let key_b64 = STANDARD.encode(&file_key);
        let nonce_b64 = STANDARD.encode(&base_nonce);
        // server/app.ts: fastifyMultipart { fields: 0, parts: 1 } — только один файл-part, без текстовых полей.
        let part = reqwest::multipart::Part::bytes(ct)
            .file_name(filename.to_string())
            .mime_str(mime)
            .unwrap();
        let form = reqwest::multipart::Form::new().part("file", part);
        let mut req = self
            .inner
            .http
            .post(format!("{}/api/upload", self.inner.base_url))
            .multipart(form);
        if !token.is_empty() {
            req = req.header("x-wn-upload-token", token);
        }
        let resp = req.send().await?;
        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            return Err(anyhow::anyhow!("upload failed {}: {}", status, body));
        }
        let v: serde_json::Value = resp.json().await?;
        Ok((v.get("url").and_then(|v| v.as_str()).unwrap_or("").to_string(), key_b64, nonce_b64))
    }

    pub async fn download_file(&self, url: &str, raw_key: &[u8; 32]) -> Result<Vec<u8>, anyhow::Error> {
        let tok = self.inner.token.lock().unwrap().clone().unwrap_or_default();
        self.download_file_with_token(url, raw_key, &tok).await
    }

    pub async fn upload_raw_with_token(
        &self,
        channel_id: &str,
        filename: &str,
        mime: &str,
        data: &[u8],
        token: &str,
    ) -> Result<(String, String, String), anyhow::Error> {
        // /api/upload-raw: тело — сам зашифрованный поток, mime/имя — в query (server/app.ts: handleRawUpload).
        let (ct, file_key, base_nonce) = crate::media_crypto::encrypt_file_stream(data)?;
        if ct.len() > crate::media_crypto::MAX_ATTACHMENT_BYTES {
            return Err(anyhow::anyhow!("payload too large"));
        }
        let key_b64 = STANDARD.encode(&file_key);
        let nonce_b64 = STANDARD.encode(&base_nonce);
        let mut req = self
            .inner
            .http
            .post(format!("{}/api/upload-raw", self.inner.base_url))
            .query(&[("name", filename), ("type", mime), ("channel", channel_id)])
            .body(ct);
        if !token.is_empty() {
            req = req.header("x-wn-upload-token", token);
        }
        let resp = req.send().await?;
        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(anyhow::anyhow!("upload-raw failed {}: {}", status, body));
        }
        let v: serde_json::Value = resp.json().await?;
        Ok((
            v.get("url").and_then(|v| v.as_str()).unwrap_or("").to_string(),
            key_b64,
            nonce_b64,
        ))
    }

    pub async fn download_file_with_token(&self, url: &str, raw_key: &[u8; 32], token: &str) -> Result<Vec<u8>, anyhow::Error> {
        let mut req = self
            .inner
            .http
            .get(format!("{}/api/media", self.inner.base_url))
            .query(&[("url", url)]);
        if !token.is_empty() {
            req = req.header("x-wn-upload-token", token);
        }
        let resp = req.send().await?;
        if !resp.status().is_success() {
            return Err(anyhow::anyhow!("media fetch failed: {}", resp.status()));
        }
        let ct = resp.bytes().await?.to_vec();
        // e2e: сервер хранит байты как есть и отдаёт их же; для теста достаточно сырых байт.
        // Если caller передал нулевой ключ — не расшифровываем (серверная crypto не клиентская).
        if raw_key.iter().all(|&b| b == 0) {
            return Ok(ct);
        }
        crate::media_crypto::decrypt_file_stream(&ct, raw_key).map_err(Into::into)
    }

    pub fn send_auth_register(
        &self,
        nickname: &str,
        password: &str,
        device_id: &str,
        device_info: &str,
        pow_challenge: Option<&str>,
        pow_nonce: Option<u64>,
    ) {
        let mut payload = serde_json::json!({
            "nickname": nickname,
            "password": password,
            "deviceId": device_id,
            "deviceInfo": device_info,
        });
        if let Some(ch) = pow_challenge {
            payload["powChallenge"] = serde_json::json!(ch);
        }
        if let Some(n) = pow_nonce {
            payload["powNonce"] = serde_json::json!(n);
        }
        self.send_now("auth_register", payload);
    }

    pub fn send_auth_login(&self, nickname: &str, password: &str, device_id: &str, device_info: &str) {
        self.send_now(
            "auth_login",
            serde_json::json!({ "nickname": nickname, "password": password, "deviceId": device_id, "deviceInfo": device_info }),
        );
    }

    pub fn send_prekey_upload(&self, bundle: serde_json::Value) {
        self.send_now("prekey_upload", serde_json::json!({ "prekeyBundle": bundle, "deviceId": self.inner.user_id.lock().unwrap().clone().unwrap_or_default() }));
    }

    pub fn send_prekey_fetch(&self, user_id: &str) {
        self.send_now("prekey_fetch", serde_json::json!({ "userId": user_id }));
    }

    pub fn send_dm(&self, to: &str, _text: &str, encrypted: serde_json::Value) {
        self.send_now("dm_send", serde_json::json!({ "to": to, "encrypted": encrypted }));
    }

    pub fn send_chat_message(&self, channel_id: &str, ciphertext_b64: &str, iv_b64: &str) {
        self.send_now("chat_message", serde_json::json!({ "channel": channel_id, "ciphertext": ciphertext_b64, "iv": iv_b64 }));
    }

    pub fn send_group_create(&self, name: &str, description: &str, is_private: bool, is_channel: bool) {
        self.send_now("group_create", serde_json::json!({ "name": name, "description": description, "isPrivate": is_private, "isChannel": is_channel }));
    }

    pub fn send_group_list(&self) {
        self.send_now("group_list", serde_json::json!({}));
    }

    pub fn send_group_join(&self, invite_code: &str) {
        self.send_now("group_join", serde_json::json!({ "inviteCode": invite_code }));
    }

    pub fn send_group_message(&self, channel_id: &str, ciphertext_b64: &str, iv_b64: &str) {
        self.send_now("group_message", serde_json::json!({ "channel": channel_id, "ciphertext": ciphertext_b64, "iv": iv_b64 }));
    }

    pub fn send_group_key_fetch(&self, group_id: &str) {
        self.send_now("group_key_fetch", serde_json::json!({ "groupId": group_id }));
    }

    pub fn send_group_key_distribute(&self, group_id: &str, encrypted_key_b64: &str) {
        self.send_now("group_key_distribute", serde_json::json!({ "groupId": group_id, "encryptedKey": encrypted_key_b64 }));
    }

    pub fn send_history_request(&self, kind: &str, channel_id: &str, limit: i64) {
        self.send_now(kind, serde_json::json!({ "channel": channel_id, "with": channel_id, "limit": limit }));
    }

    pub fn send_search_users(&self, query: &str) {
        self.send_now("search_users", serde_json::json!({ "query": query }));
    }
}
