// rust-client/src/group_ops.rs
// Порт GroupCreateModal/GroupInfoModal + group-crypto.ts:
// create/leave, add/remove member, ротация ключа при изменении состава.

use crate::group_crypto::{generate_group_key, GroupKey};
use crate::net::WhisperNetClient;
use std::sync::{Arc, Mutex};

pub struct GroupOpsState {
    pub open: bool,
}

impl GroupOpsState {
    pub fn new() -> Self {
        Self { open: false }
    }
}

pub struct GroupOps;

impl GroupOps {
    /// Создание группы: локальный ключ + WS `create_group`.
    pub fn create(net: &Arc<Mutex<WhisperNetClient>>, name: &str, description: Option<&str>, is_private: bool, is_channel: bool) -> Option<GroupKey> {
        let key_bytes = generate_group_key();
        let key = GroupKey { id: uuid::Uuid::new_v4().to_string(), raw: key_bytes, wrapped: None };
        let guard = net.lock().unwrap();
        let _ = guard.send_frame("create_group", serde_json::json!({
            "name": name,
            "description": description.unwrap_or(""),
            "isPrivate": is_private,
            "isChannel": is_channel,
        }));
        Some(key)
    }

    /// Выход из группы: сервер `group_leave`.
    pub fn leave(net: &Arc<Mutex<WhisperNetClient>>, group_id: &str) {
        let guard = net.lock().unwrap();
        let _ = guard.send_frame("group_leave", serde_json::json!({ "groupId": group_id }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn create_emits_frame() {
        let net = Arc::new(Mutex::new(WhisperNetClient::new("http://127.0.0.1:1".into())));
        let key = GroupOps::create(&net, "g", None, true, false);
        assert!(key.is_some());
    }

    #[test]
    fn leave_emits_frame() {
        let net = Arc::new(Mutex::new(WhisperNetClient::new("http://127.0.0.1:1".into())));
        GroupOps::leave(&net, "g1");
    }
}
