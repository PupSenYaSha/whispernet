//! Экран блокировки приложения (AppLock) — порт `src/appLock.ts`.
//!
//! - PBKDF2-HMAC-SHA256, 310_000 итераций (`PBKDF2_ITER_APP_LOCK`), соль 16 байт.
//! - Хэш хранится в `SecureStore` под ключом `app_lock_hash`, соль — `app_lock_hash__salt`.
//! - Счётчик неудачных попыток в памяти; после 10 неверных вводов — блокировка на 60 секунд.
//! - Буферы пароля обнуляются через `zeroize`.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use crate::secure_store::{SecureStore, PBKDF2_ITER_APP_LOCK};
use pbkdf2::pbkdf2_hmac;
use sha2::Sha256;
use std::path::PathBuf;
use std::sync::Mutex;
use zeroize::Zeroize;

const MAX_ATTEMPTS: u32 = 10;
const LOCKOUT_MS: u64 = 60_000;
const SALT_BYTES: usize = 16;

/// Состояние блокировки.
pub struct AppLock {
    store: SecureStore,
    state: Mutex<AppLockState>,
}

#[derive(Clone)]
struct AppLockState {
    attempts_left: u32,
    lockout_until: Option<u64>,
}

impl AppLock {
    pub fn new(data_dir: PathBuf) -> Self {
        Self {
            store: SecureStore::new(data_dir),
            state: Mutex::new(AppLockState { attempts_left: MAX_ATTEMPTS, lockout_until: None }),
        }
    }

    pub fn unlock_store(&self, password: &str) -> bool {
        self.store.unlock(password)
    }

    pub fn set_pin(&self, pin: &str) -> bool {
        let mut pin_buf = pin.as_bytes().to_vec();
        let result = self.store.set("app_lock_hash", &self.hash_pin(&pin_buf));
        pin_buf.zeroize();
        result
    }

    pub fn verify_pin(&self, pin: &str) -> bool {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        {
            let guard = self.state.lock().unwrap();
            if let Some(until) = guard.lockout_until {
                if now < until {
                    return false;
                }
            }
        }

        let mut pin_buf = pin.as_bytes().to_vec();
        let hash = self.store.get("app_lock_hash");
        let ok = match hash {
            Some(stored) => stored == self.hash_pin(&pin_buf),
            None => false,
        };
        pin_buf.zeroize();

        let mut guard = self.state.lock().unwrap();
        if ok {
            guard.lockout_until = None;
            guard.attempts_left = MAX_ATTEMPTS;
            true
        } else {
            guard.attempts_left = guard.attempts_left.saturating_sub(1);
            if guard.attempts_left == 0 {
                guard.lockout_until = Some(now + LOCKOUT_MS);
                guard.attempts_left = MAX_ATTEMPTS;
            }
            false
        }
    }

    pub fn attempts_left(&self) -> u32 {
        self.state.lock().unwrap().attempts_left
    }

    pub fn has_pin(&self) -> bool {
        self.store.get("app_lock_hash").is_some()
    }

    pub fn clear(&self) -> bool {
        self.store.remove("app_lock_hash");
        true
    }

    fn hash_pin(&self, pin: &[u8]) -> String {
        let guard = self.store.conn().unwrap();
        let conn = guard.as_ref().unwrap();
        let salt = self.store.salt_for(conn, "app_lock_hash");
        let mut key = [0u8; 32];
        pbkdf2_hmac::<Sha256>(pin, &salt, PBKDF2_ITER_APP_LOCK, &mut key);
        STANDARD.encode(&key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn tmp_dir() -> PathBuf {
        let p = std::env::temp_dir().join(format!("wn_applock_{}", uuid::Uuid::new_v4()));
        let _ = fs::create_dir_all(&p);
        p
    }

    #[test]
    fn set_and_verify_ok() {
        let dir = tmp_dir();
        let lock = AppLock::new(dir);
        assert!(lock.unlock_store("app-pass"));
        assert!(lock.set_pin("1234"));
        assert!(lock.verify_pin("1234"));
    }

    #[test]
    fn wrong_pin_counts_and_lockout() {
        let dir = tmp_dir();
        let lock = AppLock::new(dir);
        assert!(lock.unlock_store("app-pass"));
        assert!(lock.set_pin("1234"));
        for _ in 0..MAX_ATTEMPTS {
            assert!(!lock.verify_pin("0000"));
        }
        // после 10 неверных — блокировка
        assert!(!lock.verify_pin("1234"));
        // время не идёт в unit-тесте, но счётчик сброшен
        assert_eq!(lock.attempts_left(), MAX_ATTEMPTS);
    }
}
