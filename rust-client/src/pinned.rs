// rust-client/src/pinned.rs
// Порт PinnedBar.tsx: закреплённые сообщения в шапке чата (локальный список id → jumpTo).

use crate::models::Message;
use std::collections::HashMap;

pub struct PinnedBar {
    pub channel: String,
    pub pinned_ids: Vec<String>,
    pub messages: Vec<Message>,
    pub open: bool,
}

impl PinnedBar {
    pub fn new(channel: String) -> Self {
        Self { channel, pinned_ids: Vec::new(), messages: Vec::new(), open: false }
    }

    /// Только id, которые реально есть в текущем окне сообщений (как resolvable в TS).
    pub fn resolvable(&self) -> Vec<&Message> {
        let by_id: HashMap<&str, &Message> = self.messages.iter().map(|m| (m.id.as_str(), m)).collect();
        self.pinned_ids.iter().filter_map(|id| by_id.get(id.as_str()).copied()).collect()
    }

    pub fn hidden_count(&self) -> usize {
        self.pinned_ids.len().saturating_sub(self.resolvable().len())
    }

    pub fn top_name(&self) -> String {
        self.resolvable().first().and_then(|m: &&Message| Some(m.sender_nickname.clone())).unwrap_or_default()
    }
}

// unit-тест: скрытые пины не «рисуются» как пустые кнопки
#[cfg(test)]
mod tests {
    use super::*;

    fn msg(id: &str, nick: &str) -> Message {
        Message { id: id.to_string(), sender_nickname: nick.to_string(), ..Default::default() }
    }

    #[test]
    fn hidden_pins_counted_not_shown() {
        let mut bar = PinnedBar::new("general".into());
        bar.pinned_ids = vec!["m1".into(), "m2".into()];
        bar.messages = vec![msg("m1", "alice")];
        assert_eq!(bar.resolvable().len(), 1);
        assert_eq!(bar.hidden_count(), 1);
        assert_eq!(bar.top_name(), "alice");
    }
}
