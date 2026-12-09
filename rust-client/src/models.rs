use serde::{Deserialize, Serialize};
use std::fmt;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct User {
    pub id: String,
    pub nickname: String,
    pub public_key: Option<String>,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct Message {
    pub id: String,
    pub sender_id: String,
    pub sender_nickname: String,
    pub text: String,
    pub encrypted: Option<String>,
    pub timestamp: i64,
    pub is_own: bool,
    pub file_key: Option<String>,
    pub expires_at: Option<i64>,
    pub quoted_message_id: Option<String>,
    pub quoted_message_text: Option<String>,
    pub quoted_message_sender: Option<String>,
    pub chat_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum ChatType {
    Direct,
    Group,
    Channel,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Chat {
    pub id: String,
    pub name: String,
    pub chat_type: ChatType,
    pub created_by: String,
    pub created_at: i64,
    pub description: Option<String>,
    pub is_private: bool,
    pub is_channel: bool,
    pub invite_code: Option<String>,
    pub my_role: String,
    pub member_count: i32,
}

impl Chat {
    pub fn display_name(&self) -> String {
        format!("@{}", self.name)
    }

    pub fn is_general(&self) -> bool {
        self.id == "general"
    }
}

impl From<DirectMessage> for Message {
    fn from(dm: DirectMessage) -> Self {
        Message {
            id: dm.id,
            sender_id: dm.sender_id,
            sender_nickname: dm.sender_nickname,
            text: dm.text,
            encrypted: dm.encrypted,
            timestamp: dm.timestamp,
            is_own: dm.is_own,
            file_key: dm.file_key,
            expires_at: dm.expires_at,
            quoted_message_id: dm.quoted_message_id,
            quoted_message_text: dm.quoted_message_text,
            quoted_message_sender: dm.quoted_message_sender,
            chat_id: dm.channel_id,
        }
    }
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DirectMessage {
    pub id: String,
    pub channel_id: String,
    pub sender_id: String,
    pub sender_nickname: String,
    pub text: String,
    pub encrypted: Option<String>,
    pub timestamp: i64,
    pub is_own: bool,
    pub file_key: Option<String>,
    pub expires_at: Option<i64>,
    pub quoted_message_id: Option<String>,
    pub quoted_message_text: Option<String>,
    pub quoted_message_sender: Option<String>,
}

/// Канал личной переписки (двое)
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DmChannel {
    pub id: String,
    pub user_id_a: String,
    pub user_id_b: String,
    pub created_at: i64,
}

/// Медиафайл (изображение, видео, аудио) — локальная запись в db.rs.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct MediaFile {
    pub id: String,
    pub channel_id: String,
    pub sender_id: String,
    pub filename: String,
    pub content_type: String,
    pub size: i64,
    pub file_path: String,
    pub thumbnail_path: Option<String>,
    pub timestamp: i64,
    pub message_id: Option<String>,
}

/// Стикерпак (1:1 с `src/stickers.ts`: DEFAULT_PACKS + `/api/sticker/packs`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct StickerPack {
    pub id: String,
    pub name: String,
    pub emoji: String,
    pub stickers: Vec<String>,
}

/// Дефолтные паки — зеркально `src/stickers.ts` (classic + reactions).
/// Функция (не const): построение требует `to_string()` в рантайме.
pub fn default_sticker_packs() -> Vec<StickerPack> {
    vec![
        StickerPack {
            id: "classic".to_string(),
            name: "Classic".to_string(),
            emoji: "😀".to_string(),
            stickers: vec![
                "smile.png".to_string(), "laugh.png".to_string(), "love.png".to_string(), "wow.png".to_string(),
                "sad.png".to_string(), "angry.png".to_string(), "cool.png".to_string(), "party.png".to_string(),
            ],
        },
        StickerPack {
            id: "reactions".to_string(),
            name: "Reactions".to_string(),
            emoji: "👍".to_string(),
            stickers: vec![
                "thumbsup.png".to_string(), "thumbsdown.png".to_string(), "clap.png".to_string(), "fire.png".to_string(),
                "heart.png".to_string(), "laugh.png".to_string(), "surprised.png".to_string(), "sad.png".to_string(),
            ],
        },
    ]
}

/// Стикер для отправки: `stickerUrl(pack, file)` → `/api/sticker/:pack/*`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct StickerRef {
    pub pack_id: String,
    pub file: String,
}

impl StickerRef {
    pub fn url(&self) -> String {
        format!("/api/sticker/{}/{}", self.pack_id, encode_uri_component(&self.file))
    }
}

fn encode_uri_component(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            'A'..='Z' | 'a'..='z' | '0'..='9' | '-' | '_' | '.' | '~' => c.to_string(),
            _ => format!("%{:02X}", c as u32),
        })
        .collect()
}

/// Медиавложение в сообщении (url + v3-ключ/nonce внутри E2EE-конверта).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AttachmentRef {
    pub url: String,
    pub file_key_b64: String,
    pub base_nonce_b64: String,
    pub mime: String,
    pub filename: String,
    pub size: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    Auth,
    RegisterPow,
    ChatList,
    CreateGroup,
    ChatView,
    DmList,
    DmView,
    MediaPicker,
    MediaView,
    Profile,
    Settings,
    ChangePassword,
}

impl fmt::Display for Screen {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Screen::Auth => write!(f, "auth"),
            Screen::RegisterPow => write!(f, "register_pow"),
            Screen::ChatList => write!(f, "chats"),
            Screen::ChatView => write!(f, "chat"),
            Screen::DmList => write!(f, "dms"),
            Screen::DmView => write!(f, "dm"),
            Screen::CreateGroup => write!(f, "create_group"),
            Screen::MediaPicker => write!(f, "media_picker"),
            Screen::MediaView => write!(f, "media_view"),
            Screen::Profile => write!(f, "profile"),
            Screen::Settings => write!(f, "settings"),
            Screen::ChangePassword => write!(f, "change_password"),
        }
    }
}
