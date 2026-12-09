//! Сквозное шифрование личных сообщений (DM): X3DH + Double Ratchet.
//!
//! Совместимый с сервером формат тела (`isValidDmEncryptedPayload` в `server/handlers.ts`):
//! - ratchet: `{ciphertext: base64, iv: base64, ratchetPublicKey: base64(32), messageNumber: int}`
//! - envelope (фолбэк, без forward secrecy): `{ciphertext, iv, encryptedKeys: {peerId: base64(key)}}`
//!
//! Входящее событие сервера `dm_message` несёт `payload.encrypted` именно этой формы;
//! `open_dm_value` принимает `serde_json::Value` напрямую.

use aes_gcm::aead::KeyInit;
use base64::engine::{general_purpose::STANDARD, Engine};
use rand::rngs::OsRng;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::collections::HashMap;
use std::sync::Mutex;

use crate::crypto::{aes_gcm_decrypt_unbound, b64_decode, b64_encode, DoubleRatchet, IdentityKeys, RatchetHeader};
use crate::db::Database;
use crate::secure_store::SecureStore;

/// Тело ratchet (первый и последующие DM). Хранится как Value при отправке,
/// но строки совпадают с полями серверной валидации.
#[derive(Clone, Serialize, Deserialize)]
pub struct RatchetBody {
    #[serde(rename = "kind")]
    pub kind: String, // "ratchet"
    pub ciphertext: String,
    pub ratchet_public_key: String,
    pub message_number: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub x3dh: Option<serde_json::Value>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct EnvelopeBody {
    #[serde(rename = "kind")]
    pub kind: String, // "envelope"
    pub ciphertext: String,
    pub iv: String,
    pub encrypted_keys: BTreeMap<String, String>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum DmBody {
    Ratchet(RatchetBody),
    Envelope(EnvelopeBody),
}

#[derive(Clone, Serialize, Deserialize)]
pub struct DeviceBodies {
    #[serde(rename = "kind")]
    pub kind: String, // "devices"
    pub bodies: Vec<DeviceBodyEntry>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct DeviceBodyEntry {
    pub device_id: String,
    #[serde(flatten)]
    pub body: DmBody,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum DmPayload {
    Body(DmBody),
    Devices(DeviceBodies),
}

#[derive(Clone, Serialize, Deserialize)]
pub struct SenderEnvelope {
    pub sender_key: String,
    pub sender_nickname: Option<String>,
    pub text: String,
}

struct RatchetSession {
    ratchet: DoubleRatchet,
    chain_key: [u8; 32],
    root_key: Option<[u8; 32]>,
    message_number: u64,
    remote_identity_public: [u8; 32],
}

pub struct DmCrypto {
    identity: IdentityKeys,
    store: SecureStore,
    sessions: Mutex<HashMap<String, RatchetSession>>,
    own_device_id: String,
    my_id: String,
}

impl DmCrypto {
    pub fn new(identity: IdentityKeys, store: SecureStore, my_id: String, own_device_id: String) -> Self {
        Self { identity, store, sessions: Mutex::new(HashMap::new()), own_device_id, my_id }
    }

    /// Создать сессию из бандла, полученного сервером (`prekey_bundles` → bundles[i] + identityKeys).
    pub fn ensure_session_from_bundle(&self, peer_id: &str, bundle: &serde_json::Value, _db: &Database) -> bool {
        let identity_key_b64 = match bundle.get("identityKey").and_then(|v| v.as_str()) {
            Some(s) if !s.is_empty() => s,
            _ => return false,
        };
        let spk_obj = match bundle.get("signedPrekey").and_then(|v| v.as_object()) {
            Some(o) => o,
            None => return false,
        };
        let spk_pub_b64 = match spk_obj.get("publicKey").and_then(|v| v.as_str()) {
            Some(s) if !s.is_empty() => s,
            _ => return false,
        };
        let signature_arr = match spk_obj.get("signature").and_then(|v| v.as_array()) {
            Some(a) if a.len() == 64 => a,
            _ => return false,
        };
        let identity_bytes = match STANDARD.decode(identity_key_b64).ok() {
            Some(b) if b.len() == 32 => b,
            _ => return false,
        };
        let spk_bytes = match STANDARD.decode(spk_pub_b64).ok() {
            Some(b) if b.len() == 32 => b,
            _ => return false,
        };
        let mut sig = [0u8; 64];
        let sig_vec: Vec<u8> = signature_arr.iter().filter_map(|v| v.as_u64().map(|n| n as u8)).collect();
        if sig_vec.len() != 64 {
            return false;
        }
        sig.copy_from_slice(&sig_vec[..64]);
        let mut identity_public = [0u8; 32];
        identity_public.copy_from_slice(&identity_bytes[..32]);
        let mut spk_public = [0u8; 32];
        spk_public.copy_from_slice(&spk_bytes[..32]);

        let peer_bundle = crate::crypto::PreKeyBundle {
            signed_prekey: crate::crypto::SignedPreKey { public: x25519_dalek::PublicKey::from(spk_public), signature: sig, secret: [0u8; 32] },
            identity_public,
        };

        let mut sessions = self.sessions.lock().unwrap();
        if sessions.contains_key(peer_id) {
            return true;
        }
        let (init, shared) = crate::crypto::x3dh_initiate(&self.identity, &peer_bundle, &mut OsRng);
        let ratchet = DoubleRatchet::init_alice(shared, peer_bundle.signed_prekey.public_bytes());
        let chain_key = [0u8; 32];
        let root_key = None;
        sessions.insert(
            peer_id.to_string(),
            RatchetSession { ratchet, chain_key, root_key, message_number: 0, remote_identity_public: identity_public },
        );
        let _ = self.store.save_ratchet_session(peer_id, &chain_key, root_key.as_ref(), 0, &identity_public);
        let _ = init;
        true
    }

    /// Запечатать DM для `peer_id` в объект, валидный для `isValidDmEncryptedPayload`.
    pub fn seal_dm_json(&self, peer_id: &str, plaintext: &str) -> (serde_json::Value, bool) {
        let sender_key_b64 = self.identity.identity_public_base64();
        let wrapped = wrap_sender_plaintext(plaintext, &sender_key_b64, &self.my_id);

        let mut sessions = self.sessions.lock().unwrap();
        if let Some(session) = sessions.get_mut(peer_id) {
            match session.ratchet.encrypt(wrapped.as_bytes()) {
                Ok((header, payload)) => {
                    let iv_b64 = b64_encode(&payload[..12]);
                    let ct_b64 = b64_encode(&payload[12..]);
                    let obj = serde_json::json!({
                        "ciphertext": ct_b64,
                        "iv": iv_b64,
                        "ratchetPublicKey": b64_encode(&header.ratchet_public),
                        "messageNumber": header.message_number,
                    });
                    return (obj, true);
                }
                Err(_) => {}
            }
        }
        let key = crate::crypto::aes_gcm_generate_key();
        let (nonce, ct) = crate::crypto::aes_gcm_encrypt_unbound(&key, wrapped.as_bytes()).unwrap();
        let mut encrypted_keys = BTreeMap::new();
        encrypted_keys.insert(peer_id.to_string(), b64_encode(&key));
        let obj = serde_json::json!({
            "ciphertext": b64_encode(&ct),
            "iv": b64_encode(&nonce),
            "encryptedKeys": encrypted_keys,
        });
        (obj, false)
    }

    /// Открыть входящее `payload.encrypted` (Value) для `peer_id`.
    pub fn open_dm_value(&self, peer_id: &str, encrypted: &serde_json::Value, db: &Database, _my_id: &str) -> Option<String> {
        let is_envelope = encrypted.get("encryptedKeys").is_some();
        if is_envelope {
            let my_id = self.my_id.clone();
            let key_b64 = encrypted.get("encryptedKeys").and_then(|o| o.get(&my_id)).and_then(|v| v.as_str())?;
            let key_bytes = b64_decode(key_b64).ok()?;
            if key_bytes.len() != 32 {
                return None;
            }
            let mut key = [0u8; 32];
            key.copy_from_slice(&key_bytes[..32]);
            let iv = b64_decode(encrypted.get("iv").and_then(|v| v.as_str()).unwrap_or("")).ok()?;
            let ct = b64_decode(encrypted.get("ciphertext").and_then(|v| v.as_str()).unwrap_or("")).ok()?;
            let plain = aes_gcm_decrypt_unbound(&key, &iv, &ct).ok()?;
            let text = String::from_utf8(plain).ok()?;
            let unwrapped = unwrap_sender_plaintext(&text);
            let msg = crate::models::DirectMessage {
                id: uuid::Uuid::new_v4().to_string(),
                channel_id: format!("dm:{}:{}", self.my_id, peer_id),
                sender_id: peer_id.to_string(),
                sender_nickname: unwrapped.sender_nickname.clone().unwrap_or_default(),
                text: unwrapped.text.clone(),
                encrypted: None,
                timestamp: chrono::Utc::now().timestamp(),
                is_own: false,
                file_key: None,
                expires_at: None,
                quoted_message_id: None,
                quoted_message_text: None,
                quoted_message_sender: None,
            };
            let _ = db.save_dm_message(&msg);
            Some(unwrapped.text)
        } else {
            let mut sessions = self.sessions.lock().unwrap();
            if sessions.get_mut(peer_id).is_none() {
                // Нет сессии — пропускаем (X3DH-ответ из x3dh-поля не реализован в мини-клиенте).
                return None;
            }
            let session = sessions.get_mut(peer_id)?;
            let ct_b64 = encrypted.get("ciphertext").and_then(|v| v.as_str()).unwrap_or("");
            let _iv_b64 = encrypted.get("iv").and_then(|v| v.as_str()).unwrap_or("");
            let rpk_b64 = encrypted.get("ratchetPublicKey").and_then(|v| v.as_str()).unwrap_or("");
            let message_number = encrypted.get("messageNumber").and_then(|v| v.as_u64()).unwrap_or(0);
            let ct = b64_decode(ct_b64).ok()?;
            if ct.len() < 12 {
                return None;
            }
            let (_nonce, ciphertext) = ct.split_at(12);
            let header_bytes = STANDARD.decode(rpk_b64).unwrap_or_default();
            let mut ratchet_public = [0u8; 32];
            if header_bytes.len() >= 32 {
                ratchet_public.copy_from_slice(&header_bytes[..32]);
            }
            let header = RatchetHeader { ratchet_public, message_number, prev_chain_count: 0 };
            let plain = session.ratchet.decrypt(&header, ciphertext).ok()?;
            let text = String::from_utf8(plain).ok()?;
            let unwrapped = unwrap_sender_plaintext(&text);
            let msg = crate::models::DirectMessage {
                id: uuid::Uuid::new_v4().to_string(),
                channel_id: format!("dm:{}:{}", self.my_id, peer_id),
                sender_id: peer_id.to_string(),
                sender_nickname: unwrapped.sender_nickname.clone().unwrap_or_default(),
                text: unwrapped.text.clone(),
                encrypted: None,
                timestamp: chrono::Utc::now().timestamp(),
                is_own: false,
                file_key: None,
                expires_at: None,
                quoted_message_id: None,
                quoted_message_text: None,
                quoted_message_sender: None,
            };
            let _ = db.save_dm_message(&msg);
            Some(unwrapped.text)
        }
    }

    /// Обработать входящий `dm_message` сервера: канал вида `dm:<me>:<peer>`.
    pub fn handle_incoming(&self, channel: &str, encrypted: &serde_json::Value, db: &Database, my_id: &str) -> Option<String> {
        let parts: Vec<&str> = channel.split(':').collect();
        if parts.len() < 3 || parts[0] != "dm" {
            return None;
        }
        let peer = if parts[1] == my_id { parts[2] } else { parts[1] };
        self.open_dm_value(peer, encrypted, db, my_id)
    }
}

pub fn wrap_sender_plaintext(text: &str, sender_key_b64: &str, sender_nickname: &str) -> String {
    let envelope = SenderEnvelope { sender_key: sender_key_b64.to_string(), sender_nickname: Some(sender_nickname.to_string()), text: text.to_string() };
    serde_json::to_string(&envelope).unwrap()
}

pub fn unwrap_sender_plaintext(decrypted: &str) -> SenderEnvelope {
    if let Ok(parsed) = serde_json::from_str::<SenderEnvelope>(decrypted) {
        parsed
    } else {
        SenderEnvelope { sender_key: String::new(), sender_nickname: Some(String::new()), text: decrypted.to_string() }
    }
}
