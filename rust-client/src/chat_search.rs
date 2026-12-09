// rust-client/src/chat_search.rs
// Порт ChatSearch.tsx: локальный поиск по сообщениям текущего чата (debounce, минимум 2 символа).

use crate::models::Message;
use std::time::Duration;

pub struct ChatSearch {
    pub query: String,
    pub results: Vec<Message>,
    pub loading: bool,
    pub is_dm: bool,
}

impl ChatSearch {
    pub fn new(is_dm: bool) -> Self {
        Self { query: String::new(), results: Vec::new(), loading: false, is_dm }
    }

    /// Вызывается по таймеру (350 мс) после изменения query; в UI — egui::Context::request_repaint + таймер.
    pub fn run(&mut self, query: &str, messages: &[Message]) {
        let trimmed = query.trim();
        if trimmed.len() < 2 {
            self.loading = false;
            self.results.clear();
            return;
        }
        self.loading = true;
        let needle = trimmed.to_lowercase();
        let out: Vec<Message> = messages
            .iter()
            .filter(|m| m.text.to_lowercase().contains(&needle))
            .cloned()
            .collect();
        self.results = out;
        self.loading = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(text: &str) -> Message {
        Message { text: text.to_string(), ..Default::default() }
    }

    #[test]
    fn requires_two_chars() {
        let mut s = ChatSearch::new(false);
        s.run("a", &[m("hello")]);
        assert!(s.results.is_empty());
    }

    #[test]
    fn filters_by_substring() {
        let mut s = ChatSearch::new(false);
        s.run("ell", &[m("hello"), m("world")]);
        assert_eq!(s.results.len(), 1);
        assert_eq!(s.results[0].text, "hello");
    }
}
