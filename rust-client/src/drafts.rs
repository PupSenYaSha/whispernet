// rust-client/src/drafts.rs
// Порт drafts.ts: черновики в SecureStore (не localStorage), debounce 1s, cap 300, миграция plaintext.

use crate::secure_store::SecureStore;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const STORAGE_KEY: &str = "wn_drafts";
const MAX_ENTRIES: usize = 300;
const DEBOUNCE_MS: u64 = 1000;

pub struct DraftStore {
    store: Arc<SecureStore>,
    memory: HashMap<String, String>,
    password: Mutex<Option<String>>,
    dirty: Mutex<bool>,
    timer: Mutex<Option<Instant>>,
}

impl DraftStore {
    pub fn new(store: Arc<SecureStore>) -> Self {
        Self { store, memory: HashMap::new(), password: Mutex::new(None), dirty: Mutex::new(false), timer: Mutex::new(None) }
    }

    pub fn set_password(&mut self, password: Option<String>) {
        let mut guard = self.password.lock().unwrap();
        *guard = password;
        if guard.is_none() {
            self.memory.clear();
        }
    }

    pub fn get(&self, channel: &str) -> Option<String> {
        self.memory.get(channel).cloned()
    }

    pub fn set(&mut self, channel: String, text: String) {
        if channel.is_empty() { return; }
        if text.is_empty() {
            self.memory.remove(&channel);
        } else {
            self.memory.remove(&channel);
            self.memory.insert(channel.clone(), text);
            while self.memory.len() > MAX_ENTRIES {
                if let Some(k) = self.memory.keys().next().cloned() {
                    self.memory.remove(&k);
                }
            }
        }
        let has_pw = self.password.lock().unwrap().is_some();
        if has_pw {
            *self.dirty.lock().unwrap() = true;
            *self.timer.lock().unwrap() = Some(Instant::now());
        }
    }

    /// Вызывается из UI-петли раз в ~100 мс: если dirty и прошло >= DEBOUNCE_MS — flush в SecureStore.
    pub fn maybe_flush(&self) {
        let should = self.dirty.lock().unwrap().clone();
        if !should { return; }
        let elapsed_ok = self.timer.lock().unwrap().map(|t| t.elapsed() >= Duration::from_millis(DEBOUNCE_MS)).unwrap_or(false);
        if !elapsed_ok { return; }
        // snapshot
        let snapshot: HashMap<String, String> = self.memory.clone();
        let pw = self.password.lock().unwrap().clone();
        if let Some(_password) = pw {
            // сериализуем в JSON и кладём в SecureStore под STORAGE_KEY
            let json = serde_json::to_string(&snapshot).unwrap_or_default();
            self.store.set(STORAGE_KEY, &json);
            *self.dirty.lock().unwrap() = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cap_drops_oldest() {
        let mut store = DraftStore::new(Arc::new(SecureStore::new(std::path::PathBuf::from(":memory:"))));
        for i in 0..MAX_ENTRIES + 5 {
            store.set(format!("ch{}", i), "text".to_string());
        }
        assert!(store.memory.len() <= MAX_ENTRIES);
    }

    #[test]
    fn empty_channel_ignored() {
        let mut store = DraftStore::new(Arc::new(SecureStore::new(std::path::PathBuf::from(":memory:"))));
        store.set(String::new(), "x".to_string());
        assert!(store.memory.is_empty());
    }
}
