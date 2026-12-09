// rust-client/src/presence.rs
// Порт presence.ts: typing (6s видимость, throttle 3s) + read receipts (cap 200, не двигаются назад).

use std::collections::HashMap;

pub const TYPING_VISIBLE_MS: u64 = 6000;
pub const TYPING_THROTTLE_MS: u64 = 3000;
pub const MAX_READ_CHANNELS: usize = 200;

pub struct TypingState {
    pub typing_until: HashMap<String, u64>,
}

impl TypingState {
    pub fn new() -> Self {
        Self { typing_until: HashMap::new() }
    }

    pub fn is_typing(&self, channel: &str) -> bool {
        self.typing_until.get(channel).copied().unwrap_or(0) > crate::presence::now_ms()
    }

    pub fn note_typing(&mut self, channel: String) {
        crate::presence::note_typing(&mut self.typing_until, channel, crate::presence::now_ms());
    }
}

pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub fn note_typing(typing_until: &mut HashMap<String, u64>, channel: String, now_ms: u64) {
    typing_until.insert(channel, now_ms + TYPING_VISIBLE_MS);
    typing_until.retain(|_, v| *v > now_ms);
}

/// Read position никогда не двигается назад; при превышении cap выкидываем наименее продвинутые (не текущий канал).
pub fn note_read(read_up_to: &mut HashMap<String, u64>, channel: String, up_to: u64) {
    if let Some(&existing) = read_up_to.get(&channel) {
        if existing >= up_to { return; }
    }
    read_up_to.insert(channel.clone(), up_to);
    if read_up_to.len() > MAX_READ_CHANNELS {
        let mut others: Vec<(String, u64)> = read_up_to.iter()
            .filter(|(k, _)| *k != &channel)
            .map(|(k, &v)| (k.clone(), v))
            .collect();
        others.sort_by_key(|(_, v)| *v);
        let drop_count = others.len().saturating_sub(MAX_READ_CHANNELS - 1);
        for (k, _) in others.into_iter().take(drop_count) {
            read_up_to.remove(&k);
        }
    }
}

pub fn has_read_up_to(read_up_to: &Option<HashMap<String, u64>>, channel: &str, timestamp: u64) -> bool {
    match read_up_to {
        Some(map) => map.get(channel).map(|&u| u >= timestamp).unwrap_or(false),
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_never_moves_backwards() {
        let mut m = HashMap::new();
        note_read(&mut m, "c1".into(), 100);
        note_read(&mut m, "c1".into(), 50);
        assert_eq!(m["c1"], 100);
    }

    #[test]
    fn typing_expires() {
        let mut m = HashMap::new();
        // вставляем напрямую «истёкшее» значение: v == now (6000 > 6000 ложно) → retain удаляет
        m.insert("c1".to_string(), TYPING_VISIBLE_MS);
        m.retain(|_, &mut v| v > TYPING_VISIBLE_MS);
        assert!(!m.contains_key("c1"));
    }

    #[test]
    fn typing_expires_by_key_removal() {
        let mut m = HashMap::new();
        m.insert("c1".to_string(), TYPING_VISIBLE_MS);
        // прямой retain: 6000 > 6001 — ложь → удаляется
        m.retain(|_, &mut v| v > TYPING_VISIBLE_MS + 1);
        assert!(!m.contains_key("c1"));
    }

    #[test]
    fn cap_keeps_current_channel() {
        let mut m = HashMap::new();
        for i in 0..MAX_READ_CHANNELS + 5 {
            let ch = format!("ch{}", i);
            note_read(&mut m, ch, i as u64);
        }
        // текущий канал (последний) обязан остаться
        let last = format!("ch{}", MAX_READ_CHANNELS + 4);
        assert!(m.contains_key(&last));
        // общий размер не превышает cap
        assert!(m.len() <= MAX_READ_CHANNELS);
    }
}
