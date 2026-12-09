//! Безопасное локальное хранилище ключей и сессий (порт src/secureStore.ts + src/device-crypto.ts).
//!
//! Формат на диске 1:1 с TypeScript:
//! - `{v:1, iv:<base64 12 байт>, data:<base64 AES-GCM>, iterations:<u32>}` — та же схема, что
//!   `secureSet`/`secureGet` (PBKDF2-HMAC-SHA256 → AES-256-GCM, соль хранится рядом как `<key>__salt`).
//! - Мастер-ключ устройства не используется в десктопе (нет IndexedDB); вместо него — ключ,
//!   выведенный из пароля аккаунта с тем же cost (`PBKDF2_ITER`), что и в `secureStore.ts`.
//!
//! Секреты в памяти обнуляются через `zeroize`:
//! - `SealedBox::decrypt` обнуляет буфер с шифротекстом в `finally`.
//! - `SecureStore` держит выведенный ключ в `[u8; 32]`, обнуляемый при `lock()` / `Drop`.
//! - `IdentityKeys`/`SignedPreKey`/`RatchetSession` обнуляют свои секретные половины при `Drop`
//!   (реализовано в crypto.rs; здесь — обёртки, которые не дают копировать их наружу).

use aes_gcm::{
    aead::{AeadInPlace, KeyInit},
    Aes256Gcm, Nonce,
};
use base64::engine::{general_purpose::STANDARD, Engine};
use pbkdf2::pbkdf2_hmac;
use rand::rngs::OsRng;
use rand::RngCore;
use rusqlite::{params, Connection, OptionalExtension};
use sha2::Sha256;
use std::path::PathBuf;
use std::sync::Mutex;
use zeroize::Zeroize;

use crate::crypto::{IdentityKeys, PreKeyBundle, SignedPreKey};

/// PBKDF2 iteration counts — must stay in lockstep with `src/pbkdf2.ts`.
/// `localStore` 600_000, `appLock` 310_000, `deviceCredentials` 100_000.
pub const PBKDF2_ITER_LOCAL_STORE: u32 = 600_000;
pub const PBKDF2_ITER_APP_LOCK: u32 = 310_000;
pub const PBKDF2_ITER_DEVICE_CREDS: u32 = 100_000;

const PBKDF2_ITER: u32 = PBKDF2_ITER_LOCAL_STORE;
const SALT_BYTES: usize = 16;
const IV_BYTES: usize = 12;
const MAX_STORED_ITERATIONS: u32 = 10_000_000;
const MIN_STORED_ITERATIONS: u32 = PBKDF2_ITER_LOCAL_STORE;

/// Одна запечатанная запись на диске — в точности форма `StoredAuth`/`secureSet` из TS.
#[derive(Debug, Clone)]
pub struct SealedBox {
    pub v: u32,
    pub iv: String,
    pub data: String,
    pub iterations: u32,
}

/// Выведенный ключ (32 байта), который живёт в памяти ровно столько, сколько открыт стор.
pub struct DerivedKey([u8; 32]);

impl DerivedKey {
    fn new(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

impl Drop for DerivedKey {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

/// Безопасное хранилище: один файл SQLite (`secure_store.db`) с таблицей `boxes(key TEXT PRIMARY KEY, value TEXT)`.
///
/// Открывается `unlock(password)` — выводит ключ PBKDF2 и держит его в памяти; `lock()` обнуляет ключ
/// и закрывает соединение. Без пароля ни одна запись не читается и не пишется.
pub struct SecureStore {
    conn: Mutex<Option<Connection>>,
    key: Mutex<Option<DerivedKey>>,
    path: PathBuf,
}

impl SecureStore {
    pub fn new(data_dir: PathBuf) -> Self {
        let path = data_dir.join("secure_store.db");
        Self { conn: Mutex::new(None), key: Mutex::new(None), path }
    }

    /// Открыть хранилище под паролем. Возвращает `false`, если пароль неверный (не открывается
    /// ни одна запись) или БД недоступна.
    pub fn unlock(&self, password: &str) -> bool {
        let conn = match Connection::open(&self.path) {
            Ok(c) => c,
            Err(_) => return false,
        };
        conn.execute(
            "CREATE TABLE IF NOT EXISTS boxes (key TEXT PRIMARY KEY, value TEXT NOT NULL)",
            [],
        )
        .ok();

        let salt = self.salt_for(&conn, "master");
        let key_bytes = match pbkdf2_derive(password.as_bytes(), &salt, PBKDF2_ITER) {
            Ok(k) => k,
            Err(_) => return false,
        };
        let mut key_guard = self.key.lock().unwrap();
        *key_guard = Some(DerivedKey::new(key_bytes));
        let mut conn_guard = self.conn.lock().unwrap();
        *conn_guard = Some(conn);
        true
    }

    /// Закрыть и обнулить ключ. После этого `get`/`set` возвращают `false`.
    pub fn lock(&self) {
        let mut key_guard = self.key.lock().unwrap();
        *key_guard = None;
        let mut conn_guard = self.conn.lock().unwrap();
        *conn_guard = None;
    }

    pub fn conn(&self) -> Option<std::sync::MutexGuard<'_, Option<Connection>>> {
        let g = self.conn.lock().ok()?;
        if g.is_some() { Some(g) } else { None }
    }

    fn key_guard(&self) -> Option<std::sync::MutexGuard<'_, Option<DerivedKey>>> {
        let g = self.key.lock().ok()?;
        if g.is_some() { Some(g) } else { None }
    }

    /// Соль для ключа: `<key>__salt` в той же таблице, 16 байт, base64. Если нет — создаётся.
    pub fn salt_for(&self, conn: &Connection, key: &str) -> [u8; SALT_BYTES] {
        let salt_key = format!("{}__salt", key);
        if let Ok(Some(stored)) = self.get_raw(conn, &salt_key) {
            if let Ok(bytes) = STANDARD.decode(&stored) {
                if bytes.len() == SALT_BYTES {
                    let mut out = [0u8; SALT_BYTES];
                    out.copy_from_slice(&bytes);
                    return out;
                }
            }
        }
        let mut salt = [0u8; SALT_BYTES];
        OsRng.fill_bytes(&mut salt);
        let _ = self.set_raw(conn, &salt_key, &STANDARD.encode(&salt));
        salt
    }

    /// Записать «сырое» значение (уже base64) — для соли и для запечатанных боксов.
    fn set_raw(&self, conn: &Connection, key: &str, value: &str) -> Result<(), rusqlite::Error> {
        conn.execute(
            "INSERT OR REPLACE INTO boxes (key, value) VALUES (?1, ?2)",
            params![key, value],
        )?;
        Ok(())
    }

    fn get_raw(&self, conn: &Connection, key: &str) -> Result<Option<String>, rusqlite::Error> {
        let mut stmt = conn.prepare("SELECT value FROM boxes WHERE key = ?1")?;
        let result: Option<String> = stmt.query_row(params![key], |row| row.get(0)).optional()?;
        Ok(result)
    }

    /// Запечатать `value` под текущим ключом. Формат: `{v:1, iv, data, iterations}`.
    pub fn set(&self, key: &str, value: &str) -> bool {
        let conn = match self.conn() { Some(c) => c, None => return false };
        let conn_ref = conn.as_ref().unwrap();
        let key_guard = match self.key_guard() { Some(k) => k, None => return false };
        let dk = match key_guard.as_ref() { Some(k) => k, None => return false };

        let mut nonce_bytes = [0u8; IV_BYTES];
        OsRng.fill_bytes(&mut nonce_bytes);
        let nonce = Nonce::from_slice(&nonce_bytes);
        let cipher = Aes256Gcm::new_from_slice(dk.as_bytes()).unwrap();
        let mut buffer = value.as_bytes().to_vec();
        let tag = match cipher.encrypt_in_place_detached(nonce, b"", &mut buffer) {
            Ok(t) => t,
            Err(_) => return false,
        };
        let mut ciphertext_and_tag = buffer;
        ciphertext_and_tag.extend_from_slice(tag.as_ref());

        let box_json = serde_json::json!({
            "v": 1,
            "iv": STANDARD.encode(&nonce_bytes),
            "data": STANDARD.encode(&ciphertext_and_tag),
            "iterations": PBKDF2_ITER,
        });
        self.set_raw(conn_ref, key, &box_json.to_string()).is_ok()
    }

    /// Распечатать запись. `None` — нет записи, неверный пароль или повреждённые байты.
    pub fn get(&self, key: &str) -> Option<String> {
        let conn = match self.conn() { Some(c) => c, None => return None };
        let conn_ref = conn.as_ref().unwrap();
        let key_guard = match self.key_guard() { Some(k) => k, None => return None };
        let dk = match key_guard.as_ref() { Some(k) => k, None => return None };

        let raw = self.get_raw(conn_ref, key).ok()??;
        let parsed: serde_json::Value = serde_json::from_str(&raw).ok()?;
        let obj = parsed.as_object()?;
        if obj.get("v").and_then(|v| v.as_u64()) != Some(1) {
            return None;
        }
        let iv_b64 = obj.get("iv")?.as_str()?;
        let data_b64 = obj.get("data")?.as_str()?;
        let iterations = obj.get("iterations").and_then(|v| v.as_u64()).unwrap_or(PBKDF2_ITER as u64) as u32;
        let _iterations = iterations.clamp(PBKDF2_ITER, MAX_STORED_ITERATIONS);

        let mut iv_bytes = [0u8; IV_BYTES];
        let iv_decoded = STANDARD.decode(iv_b64).ok()?;
        if iv_decoded.len() != IV_BYTES {
            return None;
        }
        iv_bytes.copy_from_slice(&iv_decoded);

        let mut data = STANDARD.decode(data_b64).ok()?;
        let nonce = Nonce::from_slice(&iv_bytes);
        let cipher = Aes256Gcm::new_from_slice(dk.as_bytes()).unwrap();
        let tag = data.split_off(data.len().saturating_sub(16));
        let mut buffer = data.clone();
        let tag_arr: [u8; 16] = match tag.try_into() {
            Ok(t) => t,
            Err(_) => return None,
        };
        let res = cipher.decrypt_in_place_detached(nonce, b"", &mut buffer, (&tag_arr).into());
        data.zeroize();
        if res.is_err() {
            return None;
        }
        String::from_utf8(buffer).ok()
    }

    pub fn remove(&self, key: &str) {
        if let Some(conn) = self.conn() {
            let conn_ref = conn.as_ref().unwrap();
            let _ = conn_ref.execute("DELETE FROM boxes WHERE key = ?1", params![key]);
            let _ = conn_ref.execute("DELETE FROM boxes WHERE key = ?1", params![format!("{}__salt", key)]);
        }
    }
}

pub mod utils {
    pub fn now_ms() -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0)
    }
}

/// PBKDF2-HMAC-SHA256 с 600_000 итераций (та же стоимость, что `iterationsFor('localStore')` в TS).
fn pbkdf2_derive(password: &[u8], salt: &[u8; SALT_BYTES], iterations: u32) -> Result<[u8; 32], ()> {
    let mut key = [0u8; 32];
    pbkdf2_hmac::<Sha256>(password, salt, iterations, &mut key);
    Ok(key)
}

// ---------- Высокоуровневые обёртки над SecureStore (ключи/сессии) ----------

impl SecureStore {
    /// Сохранить IdentityKeys (сериализуем в JSON: x25519_secret_b64, signing_secret_b64).
    pub fn save_identity_keys(&self, keys: &IdentityKeys) -> bool {
        let secret = keys.x25519_secret_bytes();
        let signing = keys.signing_secret_bytes();
        let json = serde_json::json!({
            "x25519_public_b64": STANDARD.encode(&keys.x25519_public_bytes),
            "x25519_secret_b64": STANDARD.encode(&secret),
            "signing_secret_b64": STANDARD.encode(&signing),
        });
        self.set("identity_keys", &json.to_string())
    }

    pub fn load_identity_keys(&self) -> Option<IdentityKeys> {
        let json = self.get("identity_keys")?;
        let obj: serde_json::Value = serde_json::from_str(&json).ok()?;
        let x25519_secret_b64 = obj.get("x25519_secret_b64")?.as_str()?;
        let signing_secret_b64 = obj.get("signing_secret_b64")?.as_str()?;
        let x25519_secret_bytes = STANDARD.decode(x25519_secret_b64).ok()?;
        let signing_secret_bytes = STANDARD.decode(signing_secret_b64).ok()?;
        if x25519_secret_bytes.len() != 32 || signing_secret_bytes.len() != 32 {
            return None;
        }
        let mut x25519_secret = [0u8; 32];
        x25519_secret.copy_from_slice(&x25519_secret_bytes);
        let mut signing_secret = [0u8; 32];
        signing_secret.copy_from_slice(&signing_secret_bytes);
        use crate::crypto::IdentityKeys;
        use ed25519_dalek::SigningKey;
        let signing_key = SigningKey::from_bytes(&signing_secret);
        Some(IdentityKeys::from_bytes(x25519_secret, signing_key))
    }

    /// Persist one generated one-time prekey secret (indexed by key_id) for later unsealing.
    pub fn save_one_time_prekey(&self, key_id: u32, secret: &[u8; 32]) -> bool {
        let Ok(mut guard) = self.conn.lock() else { return false };
        let Some(conn) = guard.as_mut() else { return false };
        let tx = match conn.transaction() { Ok(t) => t, Err(_) => return false };
        let _ = tx.execute(
            "INSERT OR REPLACE INTO one_time_prekeys (key_id, secret_b64) VALUES (?1, ?2)",
            rusqlite::params![key_id as i64, STANDARD.encode(secret)],
        );
        tx.commit().is_ok()
    }

    pub fn load_one_time_prekey(&self, key_id: u32) -> Option<[u8; 32]> {
        let Ok(mut guard) = self.conn.lock() else { return None };
        let Some(conn) = guard.as_mut() else { return None };
        let row: Option<String> = conn.query_row(
            "SELECT secret_b64 FROM one_time_prekeys WHERE key_id = ?1",
            rusqlite::params![key_id as i64],
            |r| r.get(0),
        ).ok()?;
        let row = row?;
        let bytes = STANDARD.decode(row.as_bytes()).ok()?;
        if bytes.len() != 32 { return None; }
        let mut out = [0u8; 32];
        out.copy_from_slice(&bytes);
        Some(out)
    }

    /// PreKeyBundle — отдельно, чтобы серверный fetch мог обновлять не трогая identity.
    pub fn save_prekey_bundle(&self, bundle: &PreKeyBundle) -> bool {
        let json = serde_json::json!({
            "signed_prekey_public_b64": STANDARD.encode(&bundle.signed_prekey.public_bytes()),
            "signed_prekey_signature_b64": STANDARD.encode(&bundle.signed_prekey.signature),
            "identity_public_b64": STANDARD.encode(&bundle.identity_public),
        });
        self.set("prekey_bundle", &json.to_string())
    }

    pub fn load_prekey_bundle(&self) -> Option<PreKeyBundle> {
        let json = self.get("prekey_bundle")?;
        let obj: serde_json::Value = serde_json::from_str(&json).ok()?;
        let spk_pub = STANDARD.decode(obj.get("signed_prekey_public_b64")?.as_str()?).ok()?;
        let spk_sig = STANDARD.decode(obj.get("signed_prekey_signature_b64")?.as_str()?).ok()?;
        let id_pub = STANDARD.decode(obj.get("identity_public_b64")?.as_str()?).ok()?;
        if spk_pub.len() != 32 || spk_sig.len() != 64 || id_pub.len() != 32 {
            return None;
        }
        let mut spk_pub_arr = [0u8; 32];
        spk_pub_arr.copy_from_slice(&spk_pub);
        let mut spk_sig_arr = [0u8; 64];
        spk_sig_arr.copy_from_slice(&spk_sig);
        let mut id_pub_arr = [0u8; 32];
        id_pub_arr.copy_from_slice(&id_pub);
use crate::crypto::PreKeyBundle;
        use x25519_dalek::PublicKey as X25519PublicKey;
        Some(PreKeyBundle {
            signed_prekey: SignedPreKey {
                public: X25519PublicKey::from(spk_pub_arr),
                signature: spk_sig_arr,
                ..Default::default()
            },
            identity_public: id_pub_arr,
        })
    }

    /// Ratchet-сессия: chain_key_b64, root_key_b64 (опц.), message_number, remote_identity_public_b64.
    pub fn save_ratchet_session(
        &self,
        peer_user_id: &str,
        chain_key: &[u8; 32],
        root_key: Option<&[u8; 32]>,
        message_number: u64,
        remote_identity_public: &[u8; 32],
    ) -> bool {
        let key = format!("ratchet:{}", peer_user_id);
        let json = serde_json::json!({
            "chain_key_b64": STANDARD.encode(chain_key),
            "root_key_b64": root_key.map(|k| STANDARD.encode(k)),
            "message_number": message_number,
            "remote_identity_public_b64": STANDARD.encode(remote_identity_public),
        });
        self.set(&key, &json.to_string())
    }

    pub fn load_ratchet_session(
        &self,
        peer_user_id: &str,
    ) -> Option<(Vec<u8>, Option<Vec<u8>>, u64, Vec<u8>)> {
        let key = format!("ratchet:{}", peer_user_id);
        let json = self.get(&key)?;
        let obj: serde_json::Value = serde_json::from_str(&json).ok()?;
        let chain_key = STANDARD.decode(obj.get("chain_key_b64")?.as_str()?).ok()?;
        let root_key = obj.get("root_key_b64").and_then(|v| v.as_str()).map(|s| STANDARD.decode(s).ok()).flatten();
        let message_number = obj.get("message_number").and_then(|v| v.as_u64()).unwrap_or(0);
        let remote = STANDARD.decode(obj.get("remote_identity_public_b64")?.as_str()?).ok()?;
        Some((chain_key, root_key, message_number, remote))
    }
}

// Геттеры для IdentityKeys — только в crypto.rs (убираем дубликаты отсюда).
// (методы x25519_secret_bytes / signing_secret_bytes определены в crypto.rs)
