use crate::models::{Chat, ChatType, DirectMessage, DmChannel, MediaFile, Message, User};
use rusqlite::{Connection, params, OptionalExtension};
use std::path::PathBuf;
use std::sync::Mutex;

pub struct Database {
    pub conn: Mutex<Connection>,
}

impl Database {
    pub fn new() -> rusqlite::Result<Self> {
        let data_dir = dirs::data_dir().unwrap_or_else(|| PathBuf::from("."));
        let db_path = data_dir.join("whispernet_rust.db");

        let conn = Connection::open(&db_path)?;

        // Таблица пользователей
        conn.execute(
            "CREATE TABLE IF NOT EXISTS users (
                id TEXT PRIMARY KEY,
                nickname TEXT NOT NULL UNIQUE,
                public_key TEXT,
                created_at INTEGER NOT NULL
            )",
            [],
        )?;

        // Таблица чатов (группы/каналы)
        conn.execute(
            "CREATE TABLE IF NOT EXISTS chats (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                chat_type TEXT NOT NULL,
                created_by TEXT NOT NULL,
                created_at INTEGER NOT NULL,
                description TEXT,
                is_private INTEGER NOT NULL DEFAULT 1,
                is_channel INTEGER NOT NULL DEFAULT 0,
                invite_code TEXT,
                my_role TEXT NOT NULL DEFAULT 'member',
                member_count INTEGER NOT NULL DEFAULT 1
            )",
            [],
        )?;

        // Таблица сообщений в чатах
        conn.execute(
            "CREATE TABLE IF NOT EXISTS messages (
                id TEXT PRIMARY KEY,
                sender_id TEXT NOT NULL,
                sender_nickname TEXT NOT NULL,
                text TEXT NOT NULL,
                encrypted TEXT,
                timestamp INTEGER NOT NULL,
                is_own INTEGER NOT NULL DEFAULT 0,
                file_key TEXT,
                expires_at INTEGER,
                quoted_message_id TEXT,
                quoted_message_text TEXT,
                quoted_message_sender TEXT,
                chat_id TEXT NOT NULL
            )",
            [],
        )?;

        // Таблица участников групп
        conn.execute(
            "CREATE TABLE IF NOT EXISTS chat_members (
                chat_id TEXT NOT NULL,
                user_id TEXT NOT NULL,
                role TEXT NOT NULL DEFAULT 'member',
                joined_at INTEGER NOT NULL,
                PRIMARY KEY (chat_id, user_id)
            )",
            [],
        )?;

        // Таблица личных каналов (DM)
        conn.execute(
            "CREATE TABLE IF NOT EXISTS dm_channels (
                id TEXT PRIMARY KEY,
                user_id_a TEXT NOT NULL,
                user_id_b TEXT NOT NULL,
                created_at INTEGER NOT NULL,
                UNIQUE(user_id_a, user_id_b)
            )",
            [],
        )?;

        // Таблица личных сообщений
        conn.execute(
            "CREATE TABLE IF NOT EXISTS dm_messages (
                id TEXT PRIMARY KEY,
                channel_id TEXT NOT NULL,
                sender_id TEXT NOT NULL,
                sender_nickname TEXT NOT NULL,
                text TEXT NOT NULL,
                encrypted TEXT,
                timestamp INTEGER NOT NULL,
                is_own INTEGER NOT NULL DEFAULT 0,
                file_key TEXT,
                expires_at INTEGER,
                quoted_message_id TEXT,
                quoted_message_text TEXT,
                quoted_message_sender TEXT
            )",
            [],
        )?;

        // Таблица предварительных ключей (prekeys) для X3DH
        conn.execute(
            "CREATE TABLE IF NOT EXISTS prekey_bundles (
                user_id TEXT PRIMARY KEY,
                public_key TEXT NOT NULL,
                prekey_id INTEGER NOT NULL,
                prekey_public TEXT NOT NULL,
                prekey_signature TEXT NOT NULL,
                updated_at INTEGER NOT NULL
            )",
            [],
        )?;

        // Таблица сессий Double Ratchet
        conn.execute(
            "CREATE TABLE IF NOT EXISTS ratchet_sessions (
                peer_user_id TEXT PRIMARY KEY,
                chain_key TEXT NOT NULL,
                root_key TEXT,
                message_number INTEGER NOT NULL DEFAULT 0,
                remote_identity_public TEXT NOT NULL,
                updated_at INTEGER NOT NULL
            )",
            [],
        )?;

        // Таблица медиафайлов
        conn.execute(
            "CREATE TABLE IF NOT EXISTS media_files (
                id TEXT PRIMARY KEY,
                channel_id TEXT NOT NULL,
                sender_id TEXT NOT NULL,
                filename TEXT NOT NULL,
                content_type TEXT NOT NULL,
                size INTEGER NOT NULL,
                file_path TEXT NOT NULL,
                thumbnail_path TEXT,
                timestamp INTEGER NOT NULL,
                message_id TEXT
            )",
            [],
        )?;

        // Создаём общий чат, если его нет
        let general_exists: bool = conn
            .prepare("SELECT COUNT(*) FROM chats WHERE id = ?1")?
            .query_row(params!["general"], |row| row.get(0))?;
        if !general_exists {
            let now = chrono::Utc::now().timestamp();
            conn.execute(
                "INSERT INTO chats (id, name, chat_type, created_by, created_at, description, is_private, is_channel, invite_code, my_role, member_count)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                params![
                    "general",
                    "General",
                    "channel",
                    "system",
                    now,
                    "Общий чат для всех участников",
                    0,
                    1,
                    None::<String>,
                    "admin",
                    1
                ],
            )?;
        }

        Ok(Self { conn: Mutex::new(conn) })
    }

    // ---------- Пользователи ----------

    pub fn get_user_by_nickname(&self, nickname: &str) -> rusqlite::Result<Option<User>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare("SELECT id, nickname, public_key, created_at FROM users WHERE nickname = ?1")?;
        let result: Option<User> = stmt.query_row(params![nickname], |row| {
            Ok(User {
                id: row.get(0)?,
                nickname: row.get(1)?,
                public_key: row.get(2)?,
                created_at: row.get(3)?,
            })
        }).optional()?;
        Ok(result)
    }

    pub fn create_user(&self, nickname: &str, public_key: Option<&str>) -> rusqlite::Result<User> {
        let conn = self.conn.lock().unwrap();
        let id = uuid::Uuid::new_v4().to_string();
        let now = chrono::Utc::now().timestamp();
        conn.execute(
            "INSERT INTO users (id, nickname, public_key, created_at) VALUES (?1, ?2, ?3, ?4)",
            params![id, nickname, public_key, now],
        )?;
        Ok(User {
            id,
            nickname: nickname.to_string(),
            public_key: public_key.map(|s| s.to_string()),
            created_at: now,
        })
    }

    pub fn get_current_user(&self) -> rusqlite::Result<Option<User>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare("SELECT id, nickname, public_key, created_at FROM users LIMIT 1")?;
        let result: Option<User> = stmt.query_row([], |row| {
            Ok(User {
                id: row.get(0)?,
                nickname: row.get(1)?,
                public_key: row.get(2)?,
                created_at: row.get(3)?,
            })
        }).optional()?;
        Ok(result)
    }

    pub fn save_current_user(&self, user: &User) -> rusqlite::Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT OR REPLACE INTO users (id, nickname, public_key, created_at) VALUES (?1, ?2, ?3, ?4)",
            params![user.id, user.nickname, user.public_key, user.created_at],
        )?;
        Ok(())
    }

    // ---------- Чats (группы/каналы) ----------

    pub fn get_chats(&self) -> rusqlite::Result<Vec<Chat>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, name, chat_type, created_by, created_at, description, is_private, is_channel, invite_code, my_role, member_count FROM chats ORDER BY created_at DESC"
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(Chat {
                id: row.get(0)?,
                name: row.get(1)?,
                chat_type: match row.get::<_, String>(2)?.as_str() {
                    "direct" => ChatType::Direct,
                    "group" => ChatType::Group,
                    "channel" => ChatType::Channel,
                    _ => ChatType::Channel,
                },
                created_by: row.get(3)?,
                created_at: row.get(4)?,
                description: row.get(5)?,
                is_private: row.get::<_, i64>(6)? != 0,
                is_channel: row.get::<_, i64>(7)? != 0,
                invite_code: row.get(8)?,
                my_role: row.get(9)?,
                member_count: row.get(10)?,
            })
        })?;
        let mut chats = Vec::new();
        for row in rows {
            chats.push(row?);
        }
        Ok(chats)
    }

    pub fn create_chat(&self, chat: &Chat) -> rusqlite::Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO chats (id, name, chat_type, created_by, created_at, description, is_private, is_channel, invite_code, my_role, member_count)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                chat.id,
                chat.name,
                match chat.chat_type {
                    ChatType::Direct => "direct",
                    ChatType::Group => "group",
                    ChatType::Channel => "channel",
                },
                chat.created_by,
                chat.created_at,
                chat.description,
                chat.is_private as i64,
                chat.is_channel as i64,
                chat.invite_code,
                chat.my_role,
                chat.member_count,
            ],
        )?;
        Ok(())
    }

    pub fn save_message(&self, msg: &Message) -> rusqlite::Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO messages (id, sender_id, sender_nickname, text, encrypted, timestamp, is_own, file_key, expires_at, quoted_message_id, quoted_message_text, quoted_message_sender, chat_id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            params![
                msg.id,
                msg.sender_id,
                msg.sender_nickname,
                msg.text,
                msg.encrypted,
                msg.timestamp,
                msg.is_own as i64,
                msg.file_key,
                msg.expires_at,
                msg.quoted_message_id,
                msg.quoted_message_text,
                msg.quoted_message_sender,
                msg.chat_id,
            ],
        )?;
        Ok(())
    }

    pub fn get_messages(&self, chat_id: &str, limit: i64) -> rusqlite::Result<Vec<Message>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, sender_id, sender_nickname, text, encrypted, timestamp, is_own, file_key, expires_at, quoted_message_id, quoted_message_text, quoted_message_sender, chat_id FROM messages WHERE chat_id = ?1 ORDER BY timestamp ASC LIMIT ?2"
        )?;
        let rows = stmt.query_map(params![chat_id, limit], |row| {
            Ok(Message {
                id: row.get(0)?,
                sender_id: row.get(1)?,
                sender_nickname: row.get(2)?,
                text: row.get(3)?,
                encrypted: row.get(4)?,
                timestamp: row.get(5)?,
                is_own: row.get::<_, i64>(6)? != 0,
                file_key: row.get(7)?,
                expires_at: row.get(8)?,
                quoted_message_id: row.get(9)?,
                quoted_message_text: row.get(10)?,
                quoted_message_sender: row.get(11)?,
                chat_id: row.get(12)?,
            })
        })?;
        let mut messages = Vec::new();
        for row in rows {
            messages.push(row?);
        }
        Ok(messages)
    }

    // ---------- Личные сообщения (DM) ----------

    pub fn get_dm_channels(&self, user_id: &str) -> rusqlite::Result<Vec<DmChannel>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, user_id_a, user_id_b, created_at FROM dm_channels WHERE user_id_a = ?1 OR user_id_b = ?1 ORDER BY created_at DESC"
        )?;
        let rows = stmt.query_map(params![user_id, user_id], |row| {
            Ok(DmChannel {
                id: row.get(0)?,
                user_id_a: row.get(1)?,
                user_id_b: row.get(2)?,
                created_at: row.get(3)?,
            })
        })?;
        let mut channels = Vec::new();
        for row in rows {
            channels.push(row?);
        }
        Ok(channels)
    }

    pub fn create_dm_channel(&self, user_id_a: &str, user_id_b: &str) -> rusqlite::Result<String> {
        let conn = self.conn.lock().unwrap();
        let id = format!("dm:{}:{}", user_id_a, user_id_b);
        let now = chrono::Utc::now().timestamp();
        conn.execute(
            "INSERT OR IGNORE INTO dm_channels (id, user_id_a, user_id_b, created_at) VALUES (?1, ?2, ?3, ?4)",
            params![id, user_id_a, user_id_b, now],
        )?;
        Ok(id)
    }

    pub fn get_dm_messages(&self, channel_id: &str, limit: i64) -> rusqlite::Result<Vec<DirectMessage>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare(
            "SELECT id, channel_id, sender_id, sender_nickname, text, encrypted, timestamp, is_own, file_key, expires_at, quoted_message_id, quoted_message_text, quoted_message_sender FROM dm_messages WHERE channel_id = ?1 ORDER BY timestamp ASC LIMIT ?2"
        )?;
        let rows = stmt.query_map(params![channel_id, limit], |row| {
            Ok(DirectMessage {
                id: row.get(0)?,
                channel_id: row.get(1)?,
                sender_id: row.get(2)?,
                sender_nickname: row.get(3)?,
                text: row.get(4)?,
                encrypted: row.get(5)?,
                timestamp: row.get(6)?,
                is_own: row.get::<_, i64>(7)? != 0,
                file_key: row.get(8)?,
                expires_at: row.get(9)?,
                quoted_message_id: row.get(10)?,
                quoted_message_text: row.get(11)?,
                quoted_message_sender: row.get(12)?,
            })
        })?;
        let mut messages = Vec::new();
        for row in rows {
            messages.push(row?);
        }
        Ok(messages)
    }

    pub fn save_dm_message(&self, msg: &DirectMessage) -> rusqlite::Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO dm_messages (id, channel_id, sender_id, sender_nickname, text, encrypted, timestamp, is_own, file_key, expires_at, quoted_message_id, quoted_message_text, quoted_message_sender)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            params![
                msg.id,
                msg.channel_id,
                msg.sender_id,
                msg.sender_nickname,
                msg.text,
                msg.encrypted,
                msg.timestamp,
                msg.is_own as i64,
                msg.file_key,
                msg.expires_at,
                msg.quoted_message_id,
                msg.quoted_message_text,
                msg.quoted_message_sender,
            ],
        )?;
        Ok(())
    }

    // ---------- PreKey bundles (X3DH) ----------

    pub fn save_prekey_bundle(&self, user_id: &str, identity_public: &str, prekey_id: i32, prekey_public: &str, prekey_signature: &str) -> rusqlite::Result<()> {
        let conn = self.conn.lock().unwrap();
        let now = chrono::Utc::now().timestamp();
        conn.execute(
            "INSERT OR REPLACE INTO prekey_bundles (user_id, public_key, prekey_id, prekey_public, prekey_signature, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![user_id, identity_public, prekey_id, prekey_public, prekey_signature, now],
        )?;
        Ok(())
    }

    pub fn get_prekey_bundle(&self, user_id: &str) -> rusqlite::Result<Option<(String, i32, String, String)>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare("SELECT public_key, prekey_id, prekey_public, prekey_signature FROM prekey_bundles WHERE user_id = ?1")?;
        let result: Option<(String, i32, String, String)> = stmt.query_row(params![user_id], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        }).optional()?;
        Ok(result)
    }

    // ---------- Ratchet сессии ----------

    pub fn save_ratchet_session(&self, peer_user_id: &str, chain_key: &str, root_key: Option<&str>, message_number: u64, remote_identity_public: &str) -> rusqlite::Result<()> {
        let conn = self.conn.lock().unwrap();
        let now = chrono::Utc::now().timestamp();
        conn.execute(
            "INSERT OR REPLACE INTO ratchet_sessions (peer_user_id, chain_key, root_key, message_number, remote_identity_public, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![peer_user_id, chain_key, root_key, message_number, remote_identity_public, now],
        )?;
        Ok(())
    }

    pub fn get_ratchet_session(&self, peer_user_id: &str) -> rusqlite::Result<Option<(String, Option<String>, u64, String)>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare("SELECT chain_key, root_key, message_number, remote_identity_public FROM ratchet_sessions WHERE peer_user_id = ?1")?;
        let result: Option<(String, Option<String>, u64, String)> = stmt.query_row(params![peer_user_id], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        }).optional()?;
        Ok(result)
    }

    pub fn save_media_file(&self, media: &MediaFile) -> rusqlite::Result<()> {
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO media_files (id, channel_id, sender_id, filename, content_type, size, file_path, thumbnail_path, timestamp, message_id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                media.id,
                media.channel_id,
                media.sender_id,
                media.filename,
                media.content_type,
                media.size,
                media.file_path,
                media.thumbnail_path,
                media.timestamp,
                media.message_id,
            ],
        )?;
        Ok(())
    }
}
