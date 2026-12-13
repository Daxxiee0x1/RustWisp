use crate::types::{
    AppLockTimeout, AppSettings, AppTheme, BlurStrength, BusinessLabel, CallLogEntry, ChannelItem,
    ContactNote, CustomChatList, DisappearingTimer, Jid, MediaAttachment, MediaKind,
    MessageDirection, MessageId, MessageReaction, MessageReceiptEntry, MessageStatus,
    PaletteStyle, PollVoteRecord, PrivacyAudience, PrivacyBlurConfig, QuickReply, ReplyQuote,
    RichMessagePayload, ScheduledMessage, StatusUpdateItem, WallpaperPreset,
};
use rusqlite::{params, Connection, Result};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct ChatRow {
    pub jid: Jid,
    pub name: String,
    pub unread: i64,
    pub last_preview: String,
    pub last_ts: i64,
    pub pinned: bool,
    pub archived: bool,
    pub muted_until: i64,
    pub favorite: bool,
    pub last_from_me: bool,
    pub last_status: MessageStatus,
    pub locked: bool,
    pub theme_id: String,
    pub disappearing_secs: u32,
}

#[derive(Debug, Clone)]
pub struct MessageRow {
    pub id: MessageId,
    pub chat_jid: Jid,
    pub sender: String,
    pub direction: MessageDirection,
    pub body: String,
    pub ts: i64,
    pub media: Option<MediaAttachment>,
    pub starred: bool,
    pub status: MessageStatus,
    pub reply_to: Option<ReplyQuote>,
    pub reactions: Vec<MessageReaction>,
    pub edited: bool,
    pub deleted: bool,
    pub forwarded: bool,
    pub rich: RichMessagePayload,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchMediaFilter {
    All,
    Photos,
    Videos,
    Links,
    Documents,
    Audio,
    Polls,
}

pub struct LocalStore {
    conn: Connection,
}

/// Rewrites legacy `wa-native-rust` absolute media/thumb/wallpaper paths stored in SQLite
/// after automatic migration to `RustWisp` (Windows/macOS) or `rustwisp` (Linux).
fn migrate_legacy_media_paths(conn: &Connection, db_path: &Path) {
    let Some(data_dir) = db_path.parent() else {
        return;
    };
    let dir_str = data_dir.to_string_lossy();
    let (old_seg, new_seg) = if dir_str.contains("\\RustWisp") {
        ("\\wa-native-rust\\", "\\RustWisp\\")
    } else if dir_str.contains("/Library/Application Support/RustWisp") {
        ("/.local/share/wa-native-rust/", "/Library/Application Support/RustWisp/")
    } else if dir_str.contains("/rustwisp") {
        ("/wa-native-rust/", "/rustwisp/")
    } else {
        return;
    };
    let pattern = format!("%{old_seg}%");
    let _ = conn.execute(
        "UPDATE messages SET media_path = REPLACE(media_path, ?1, ?2) WHERE media_path LIKE ?3",
        params![old_seg, new_seg, &pattern],
    );
    let _ = conn.execute(
        "UPDATE messages SET thumb_path = REPLACE(thumb_path, ?1, ?2) WHERE thumb_path LIKE ?3",
        params![old_seg, new_seg, &pattern],
    );
    let _ = conn.execute(
        "UPDATE status_updates SET media_path = REPLACE(media_path, ?1, ?2) WHERE media_path LIKE ?3",
        params![old_seg, new_seg, &pattern],
    );
    let _ = conn.execute(
        "UPDATE status_updates SET thumb_path = REPLACE(thumb_path, ?1, ?2) WHERE thumb_path LIKE ?3",
        params![old_seg, new_seg, &pattern],
    );
    let _ = conn.execute(
        "UPDATE app_settings SET value = REPLACE(value, ?1, ?2) WHERE value LIKE ?3",
        params![old_seg, new_seg, &pattern],
    );
}

impl LocalStore {
    pub fn open(path: &Path) -> Result<Self> {
        let conn = Connection::open(path)?;
        // Cap SQLite page cache at 2 MiB, disable mmap, and keep temp tables on disk to keep RSS minimal.
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA cache_size = -2000;
             PRAGMA mmap_size = 0;
             PRAGMA temp_store = FILE;",
        )?;
        const SCHEMA_VERSION: i64 = 4;
        let cur_ver: i64 = conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap_or(0);
        if cur_ver >= SCHEMA_VERSION {
            // Purge any Channel (@newsletter) or Status broadcast rows that previously leaked into Chats.
            let _ = conn.execute(
                "DELETE FROM chats WHERE jid LIKE '%@newsletter' OR jid = 'status@broadcast'",
                [],
            );
            migrate_legacy_media_paths(&conn, path);
            return Ok(Self { conn });
        }
        conn.execute_batch(
            "
             CREATE TABLE IF NOT EXISTS chats (
                 jid TEXT PRIMARY KEY,
                 name TEXT NOT NULL,
                 unread INTEGER NOT NULL DEFAULT 0,
                 last_preview TEXT NOT NULL DEFAULT '',
                 last_ts INTEGER NOT NULL DEFAULT 0,
                 pinned INTEGER NOT NULL DEFAULT 0,
                 archived INTEGER NOT NULL DEFAULT 0,
                 muted_until INTEGER NOT NULL DEFAULT 0,
                 favorite INTEGER NOT NULL DEFAULT 0,
                 last_from_me INTEGER NOT NULL DEFAULT 0,
                 last_status INTEGER NOT NULL DEFAULT 1,
                 locked INTEGER NOT NULL DEFAULT 0,
                 theme_id TEXT NOT NULL DEFAULT '',
                 disappearing_secs INTEGER NOT NULL DEFAULT 0
             );
             CREATE TABLE IF NOT EXISTS messages (
                 id TEXT PRIMARY KEY,
                 chat_jid TEXT NOT NULL,
                 sender TEXT NOT NULL,
                 from_me INTEGER NOT NULL,
                 body TEXT NOT NULL,
                 ts INTEGER NOT NULL,
                 media_kind TEXT NOT NULL DEFAULT '',
                 media_path TEXT,
                 thumb_path TEXT,
                 media_name TEXT,
                 media_mime TEXT,
                 media_size INTEGER NOT NULL DEFAULT 0,
                 media_width INTEGER,
                 media_height INTEGER,
                 starred INTEGER NOT NULL DEFAULT 0,
                 status INTEGER NOT NULL DEFAULT 1,
                 reply_to_id TEXT,
                 reply_to_sender TEXT,
                 reply_to_preview TEXT,
                 reactions_json TEXT NOT NULL DEFAULT '[]',
                 edited INTEGER NOT NULL DEFAULT 0,
                 deleted INTEGER NOT NULL DEFAULT 0,
                 forwarded INTEGER NOT NULL DEFAULT 0,
                 rich_json TEXT NOT NULL DEFAULT '{}'
             );
            CREATE TABLE IF NOT EXISTS app_settings (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS quick_replies (
                shortcut TEXT PRIMARY KEY,
                message TEXT NOT NULL,
                qr_id TEXT NOT NULL DEFAULT ''
            );
             CREATE TABLE IF NOT EXISTS labels (
                 id TEXT PRIMARY KEY,
                 name TEXT NOT NULL,
                 color INTEGER NOT NULL DEFAULT 0
             );
             CREATE TABLE IF NOT EXISTS chat_labels (
                 chat_jid TEXT NOT NULL,
                 label_id TEXT NOT NULL,
                 PRIMARY KEY (chat_jid, label_id)
             );
             CREATE TABLE IF NOT EXISTS call_logs (
                 call_id TEXT PRIMARY KEY,
                 peer_jid TEXT NOT NULL,
                 peer_name TEXT NOT NULL,
                 is_video INTEGER NOT NULL DEFAULT 0,
                 from_me INTEGER NOT NULL DEFAULT 0,
                 missed INTEGER NOT NULL DEFAULT 0,
                 ts INTEGER NOT NULL DEFAULT 0,
                 duration_secs INTEGER NOT NULL DEFAULT 0
             );
             CREATE TABLE IF NOT EXISTS status_updates (
                 id TEXT PRIMARY KEY,
                 sender_jid TEXT NOT NULL,
                 sender_name TEXT NOT NULL,
                 body TEXT NOT NULL,
                 ts INTEGER NOT NULL,
                 media_kind TEXT NOT NULL DEFAULT '',
                 media_path TEXT,
                 thumb_path TEXT
             );
             CREATE TABLE IF NOT EXISTS chat_drafts (
                 chat_jid TEXT PRIMARY KEY,
                 draft TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS pinned_messages (
                 chat_jid TEXT PRIMARY KEY,
                 message_id TEXT NOT NULL,
                 preview TEXT NOT NULL
             );
             CREATE TABLE IF NOT EXISTS contact_directory (
                 key TEXT PRIMARY KEY,
                 phone_digits TEXT NOT NULL DEFAULT '',
                 display_name TEXT NOT NULL DEFAULT ''
             );
            CREATE TABLE IF NOT EXISTS channels (
                jid TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                description TEXT NOT NULL DEFAULT '',
                subscribers INTEGER NOT NULL DEFAULT 0,
                muted INTEGER NOT NULL DEFAULT 0,
                verified INTEGER NOT NULL DEFAULT 0,
                invite_code TEXT
            );
            CREATE TABLE IF NOT EXISTS scheduled_messages (
                id TEXT PRIMARY KEY,
                chat_jid TEXT NOT NULL,
                body TEXT NOT NULL,
                send_at INTEGER NOT NULL,
                reveal_key_id TEXT NOT NULL DEFAULT ''
            );
            CREATE TABLE IF NOT EXISTS message_receipts (
                message_id TEXT NOT NULL,
                participant_jid TEXT NOT NULL,
                status INTEGER NOT NULL DEFAULT 2,
                ts INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (message_id, participant_jid)
            );
            CREATE TABLE IF NOT EXISTS contact_notes (
                id TEXT PRIMARY KEY,
                chat_jid TEXT NOT NULL,
                content TEXT NOT NULL,
                updated_at INTEGER NOT NULL DEFAULT 0
            );
            CREATE TABLE IF NOT EXISTS custom_lists (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                created_at INTEGER NOT NULL DEFAULT 0
            );
            CREATE TABLE IF NOT EXISTS custom_list_members (
                list_id TEXT NOT NULL,
                chat_jid TEXT NOT NULL,
                PRIMARY KEY (list_id, chat_jid)
            );
            CREATE TABLE IF NOT EXISTS message_transcripts (
                message_id TEXT PRIMARY KEY,
                transcript TEXT NOT NULL,
                updated_at INTEGER NOT NULL DEFAULT 0
            );
            CREATE TABLE IF NOT EXISTS status_viewers (
                status_id TEXT NOT NULL,
                viewer_jid TEXT NOT NULL,
                ts INTEGER NOT NULL DEFAULT 0,
                PRIMARY KEY (status_id, viewer_jid)
            );
             CREATE INDEX IF NOT EXISTS idx_messages_chat_ts ON messages(chat_jid, ts DESC);",
        )?;
        // Upgrade older databases in place without losing chat history.
        let migrations = [
            "ALTER TABLE messages ADD COLUMN media_kind TEXT NOT NULL DEFAULT ''",
            "ALTER TABLE messages ADD COLUMN media_path TEXT",
            "ALTER TABLE messages ADD COLUMN thumb_path TEXT",
            "ALTER TABLE messages ADD COLUMN media_name TEXT",
            "ALTER TABLE messages ADD COLUMN media_mime TEXT",
            "ALTER TABLE messages ADD COLUMN media_size INTEGER NOT NULL DEFAULT 0",
            "ALTER TABLE messages ADD COLUMN media_width INTEGER",
            "ALTER TABLE messages ADD COLUMN media_height INTEGER",
            "ALTER TABLE messages ADD COLUMN starred INTEGER NOT NULL DEFAULT 0",
            "ALTER TABLE messages ADD COLUMN status INTEGER NOT NULL DEFAULT 1",
            "ALTER TABLE messages ADD COLUMN reply_to_id TEXT",
            "ALTER TABLE messages ADD COLUMN reply_to_sender TEXT",
            "ALTER TABLE messages ADD COLUMN reply_to_preview TEXT",
            "ALTER TABLE messages ADD COLUMN reactions_json TEXT NOT NULL DEFAULT '[]'",
            "ALTER TABLE messages ADD COLUMN edited INTEGER NOT NULL DEFAULT 0",
            "ALTER TABLE messages ADD COLUMN deleted INTEGER NOT NULL DEFAULT 0",
            "ALTER TABLE messages ADD COLUMN forwarded INTEGER NOT NULL DEFAULT 0",
            "ALTER TABLE messages ADD COLUMN rich_json TEXT NOT NULL DEFAULT '{}'",
            "ALTER TABLE chats ADD COLUMN pinned INTEGER NOT NULL DEFAULT 0",
            "ALTER TABLE chats ADD COLUMN archived INTEGER NOT NULL DEFAULT 0",
            "ALTER TABLE chats ADD COLUMN muted_until INTEGER NOT NULL DEFAULT 0",
            "ALTER TABLE chats ADD COLUMN favorite INTEGER NOT NULL DEFAULT 0",
            "ALTER TABLE chats ADD COLUMN last_from_me INTEGER NOT NULL DEFAULT 0",
            "ALTER TABLE chats ADD COLUMN last_status INTEGER NOT NULL DEFAULT 1",
            "ALTER TABLE chats ADD COLUMN locked INTEGER NOT NULL DEFAULT 0",
            "ALTER TABLE chats ADD COLUMN theme_id TEXT NOT NULL DEFAULT ''",
            "ALTER TABLE chats ADD COLUMN disappearing_secs INTEGER NOT NULL DEFAULT 0",
            "ALTER TABLE quick_replies ADD COLUMN qr_id TEXT NOT NULL DEFAULT ''",
            "ALTER TABLE scheduled_messages ADD COLUMN reveal_key_id TEXT NOT NULL DEFAULT ''",
            "ALTER TABLE channels ADD COLUMN is_admin INTEGER NOT NULL DEFAULT 0",
            "ALTER TABLE contact_directory ADD COLUMN saved_name TEXT NOT NULL DEFAULT ''",
        ];
        for sql in migrations {
            let _ = conn.execute(sql, []);
        }
        let _ = conn.execute_batch("PRAGMA user_version = 4;");
        migrate_legacy_media_paths(&conn, path);
        Ok(Self { conn })
    }

    pub fn list_chats(&self) -> Result<Vec<ChatRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT jid, name, unread, last_preview, last_ts, pinned, archived, muted_until,
                    favorite, last_from_me, last_status, locked, theme_id, disappearing_secs
             FROM chats
             WHERE jid NOT LIKE '%@newsletter' AND jid != 'status@broadcast'
             ORDER BY pinned DESC, last_ts DESC
             LIMIT 500",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(ChatRow {
                jid: Jid::new(row.get::<_, String>(0)?),
                name: row.get(1)?,
                unread: row.get(2)?,
                last_preview: row.get(3)?,
                last_ts: row.get(4)?,
                pinned: row.get::<_, i64>(5).unwrap_or(0) != 0,
                archived: row.get::<_, i64>(6).unwrap_or(0) != 0,
                muted_until: row.get::<_, i64>(7).unwrap_or(0),
                favorite: row.get::<_, i64>(8).unwrap_or(0) != 0,
                last_from_me: row.get::<_, i64>(9).unwrap_or(0) != 0,
                last_status: MessageStatus::from_i64(row.get::<_, i64>(10).unwrap_or(1)),
                locked: row.get::<_, i64>(11).unwrap_or(0) != 0,
                theme_id: row.get::<_, String>(12).unwrap_or_default(),
                disappearing_secs: row.get::<_, i64>(13).unwrap_or(0).max(0) as u32,
            })
        })?;
        rows.collect()
    }

    pub fn load_messages(&self, chat_jid: &Jid, limit: usize) -> Result<Vec<MessageRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, chat_jid, sender, from_me, body, ts,
                    media_kind, media_path, thumb_path, media_name, media_mime,
                    media_size, media_width, media_height, starred, status,
                    reply_to_id, reply_to_sender, reply_to_preview,
                    reactions_json, edited, deleted, forwarded, rich_json
             FROM (
                 SELECT id, chat_jid, sender, from_me, body, ts,
                        media_kind, media_path, thumb_path, media_name, media_mime,
                        media_size, media_width, media_height, starred, status,
                        reply_to_id, reply_to_sender, reply_to_preview,
                        reactions_json, edited, deleted, forwarded, rich_json
                 FROM messages
                 WHERE chat_jid = ?1
                 ORDER BY ts DESC
                 LIMIT ?2
             )
             ORDER BY ts ASC",
        )?;
        let rows = stmt.query_map(params![chat_jid.as_str(), limit as i64], row_to_message)?;
        rows.collect()
    }

    pub fn load_messages_before(
        &self,
        chat_jid: &Jid,
        before_ts: i64,
        limit: usize,
    ) -> Result<Vec<MessageRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, chat_jid, sender, from_me, body, ts,
                    media_kind, media_path, thumb_path, media_name, media_mime,
                    media_size, media_width, media_height, starred, status,
                    reply_to_id, reply_to_sender, reply_to_preview,
                    reactions_json, edited, deleted, forwarded, rich_json
             FROM (
                 SELECT id, chat_jid, sender, from_me, body, ts,
                        media_kind, media_path, thumb_path, media_name, media_mime,
                        media_size, media_width, media_height, starred, status,
                        reply_to_id, reply_to_sender, reply_to_preview,
                        reactions_json, edited, deleted, forwarded, rich_json
                 FROM messages
                 WHERE chat_jid = ?1 AND ts < ?2
                 ORDER BY ts DESC
                 LIMIT ?3
             )
             ORDER BY ts ASC",
        )?;
        let rows = stmt.query_map(
            params![chat_jid.as_str(), before_ts, limit as i64],
            row_to_message,
        )?;
        rows.collect()
    }

    pub fn count_chat_messages(&self, chat_jid: &Jid) -> usize {
        self.conn
            .query_row(
                "SELECT COUNT(*) FROM messages WHERE chat_jid = ?1",
                params![chat_jid.as_str()],
                |r| r.get::<_, i64>(0),
            )
            .unwrap_or(0)
            .max(0) as usize
    }

    pub fn insert_message(&self, msg: &MessageRow, increment_unread: bool) -> Result<()> {
        if msg.chat_jid.as_str().ends_with("@newsletter")
            || msg.chat_jid.as_str() == "status@broadcast"
        {
            return Ok(());
        }
        let chat_preview = if msg.deleted {
            "This message was deleted".to_string()
        } else if let Some(poll) = &msg.rich.poll {
            format!("Poll: {}", poll.question)
        } else if let Some(ev) = &msg.rich.event {
            format!("Event: {}", ev.name)
        } else if let Some(ct) = &msg.rich.contact {
            format!("Contact: {}", ct.display_name)
        } else if let Some(loc) = &msg.rich.location {
            format!(
                "Location: {}",
                loc.name.as_deref().unwrap_or("Pinned location")
            )
        } else {
            match &msg.media {
                Some(att) => att.sidebar_preview(&msg.body),
                None => msg.body.clone(),
            }
        };
        let unread_delta = if increment_unread && matches!(msg.direction, MessageDirection::Incoming)
        {
            1i64
        } else {
            0i64
        };
        let from_me_flag = msg.direction.as_i64();
        let status_val = msg.status.as_i64();
        self.conn.execute(
            "INSERT INTO chats (jid, name, unread, last_preview, last_ts, last_from_me, last_status)
             VALUES (?1, ?2, ?5, ?3, ?4, ?6, ?7)
             ON CONFLICT(jid) DO UPDATE SET
                 unread = chats.unread + ?5,
                 last_preview = CASE
                     WHEN excluded.last_ts >= chats.last_ts THEN excluded.last_preview
                     ELSE chats.last_preview
                 END,
                 last_from_me = CASE
                     WHEN excluded.last_ts >= chats.last_ts THEN excluded.last_from_me
                     ELSE chats.last_from_me
                 END,
                 last_status = CASE
                     WHEN excluded.last_ts >= chats.last_ts THEN excluded.last_status
                     ELSE chats.last_status
                 END,
                 last_ts = MAX(chats.last_ts, excluded.last_ts)",
            params![
                msg.chat_jid.as_str(),
                msg.sender,
                chat_preview,
                msg.ts,
                unread_delta,
                from_me_flag,
                status_val
            ],
        )?;
        let (kind, local_path, thumb_path, file_name, mime_type, file_size, width, height) =
            match &msg.media {
                Some(att) => (
                    att.kind.as_str(),
                    att.local_path.as_ref().map(|p| p.to_string_lossy().to_string()),
                    att.thumb_path.as_ref().map(|p| p.to_string_lossy().to_string()),
                    att.file_name.clone(),
                    att.mime_type.clone(),
                    att.file_size as i64,
                    att.width.map(i64::from),
                    att.height.map(i64::from),
                ),
                None => ("", None, None, None, None, 0, None, None),
            };
        let (reply_id, reply_sender, reply_preview) = match &msg.reply_to {
            Some(q) => (
                Some(q.message_id.as_str()),
                Some(q.sender.as_str()),
                Some(q.preview.as_str()),
            ),
            None => (None, None, None),
        };
        let reactions_json =
            serde_json::to_string(&msg.reactions).unwrap_or_else(|_| "[]".to_string());
        let rich_json = serde_json::to_string(&msg.rich).unwrap_or_else(|_| "{}".to_string());
        self.conn.execute(
            "INSERT INTO messages (
                 id, chat_jid, sender, from_me, body, ts,
                 media_kind, media_path, thumb_path, media_name, media_mime,
                 media_size, media_width, media_height, starred, status,
                 reply_to_id, reply_to_sender, reply_to_preview,
                 reactions_json, edited, deleted, forwarded, rich_json
             )
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24)
             ON CONFLICT(id) DO UPDATE SET
                 sender = CASE
                     WHEN excluded.sender != ''
                          AND excluded.sender != 'Group member'
                          AND (messages.sender = ''
                               OR messages.sender = 'Group member'
                               OR messages.sender = (SELECT name FROM chats WHERE jid = messages.chat_jid LIMIT 1))
                     THEN excluded.sender
                     ELSE messages.sender
                 END",
            params![
                msg.id.as_str(),
                msg.chat_jid.as_str(),
                msg.sender,
                from_me_flag,
                msg.body,
                msg.ts,
                kind,
                local_path,
                thumb_path,
                file_name,
                mime_type,
                file_size,
                width,
                height,
                if msg.starred { 1i64 } else { 0i64 },
                status_val,
                reply_id,
                reply_sender,
                reply_preview,
                reactions_json,
                if msg.edited { 1i64 } else { 0i64 },
                if msg.deleted { 1i64 } else { 0i64 },
                if msg.forwarded { 1i64 } else { 0i64 },
                rich_json,
            ],
        )?;
        Ok(())
    }

    pub fn replace_message_id_with_status(
        &self,
        old_id: &MessageId,
        new_id: &MessageId,
        status: MessageStatus,
    ) -> Result<()> {
        let st = status.as_i64().max(1);
        self.conn.execute(
            "UPDATE messages SET id = ?2, status = MAX(status, ?3) WHERE id = ?1",
            params![old_id.as_str(), new_id.as_str(), st],
        )?;
        self.conn.execute(
            "UPDATE chats SET last_status = MAX(last_status, ?2)
             WHERE jid = (SELECT chat_jid FROM messages WHERE id = ?1 LIMIT 1)
               AND last_from_me = 1",
            params![new_id.as_str(), st],
        )?;
        Ok(())
    }

    pub fn update_message_status(&self, msg_id: &MessageId, status: MessageStatus) -> Result<()> {
        let st = status.as_i64();
        self.conn.execute(
            "UPDATE messages SET status = MAX(status, ?2) WHERE id = ?1",
            params![msg_id.as_str(), st],
        )?;
        self.conn.execute(
            "UPDATE chats SET last_status = MAX(last_status, ?2)
             WHERE jid = (SELECT chat_jid FROM messages WHERE id = ?1 LIMIT 1)
               AND last_from_me = 1",
            params![msg_id.as_str(), st],
        )?;
        Ok(())
    }

    pub fn apply_message_edit(&self, msg_id: &MessageId, new_body: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE messages SET body = ?2, edited = 1 WHERE id = ?1",
            params![msg_id.as_str(), new_body],
        )?;
        Ok(())
    }

    pub fn mark_message_deleted(&self, msg_id: &MessageId) -> Result<()> {
        self.conn.execute(
            "UPDATE messages SET body = '', deleted = 1, media_kind = '', media_path = NULL, thumb_path = NULL WHERE id = ?1",
            params![msg_id.as_str()],
        )?;
        Ok(())
    }

    pub fn delete_message_local(&self, msg_id: &MessageId) -> Result<()> {
        self.conn.execute(
            "DELETE FROM messages WHERE id = ?1",
            params![msg_id.as_str()],
        )?;
        Ok(())
    }

    pub fn upsert_reaction(&self, msg_id: &MessageId, sender_jid: &str, emoji: &str) -> Result<Vec<MessageReaction>> {
        let raw: String = self
            .conn
            .query_row(
                "SELECT reactions_json FROM messages WHERE id = ?1",
                params![msg_id.as_str()],
                |r| r.get(0),
            )
            .unwrap_or_else(|_| "[]".to_string());
        let mut list: Vec<MessageReaction> = serde_json::from_str(&raw).unwrap_or_default();
        list.retain(|r| r.sender_jid != sender_jid);
        if !emoji.trim().is_empty() {
            list.push(MessageReaction {
                sender_jid: sender_jid.to_string(),
                emoji: emoji.to_string(),
            });
        }
        let updated = serde_json::to_string(&list).unwrap_or_else(|_| "[]".to_string());
        self.conn.execute(
            "UPDATE messages SET reactions_json = ?2 WHERE id = ?1",
            params![msg_id.as_str(), updated],
        )?;
        Ok(list)
    }

    pub fn update_message_media(
        &self,
        msg_id: &MessageId,
        local_path: &Path,
        thumb_path: Option<&Path>,
        width: Option<u32>,
        height: Option<u32>,
    ) -> Result<()> {
        self.conn.execute(
            "UPDATE messages
             SET media_path = ?2,
                 thumb_path = COALESCE(?3, thumb_path),
                 media_width = COALESCE(?4, media_width),
                 media_height = COALESCE(?5, media_height)
             WHERE id = ?1",
            params![
                msg_id.as_str(),
                local_path.to_string_lossy().to_string(),
                thumb_path.map(|p| p.to_string_lossy().to_string()),
                width.map(i64::from),
                height.map(i64::from),
            ],
        )?;
        Ok(())
    }

    pub fn update_message_rich(&self, msg_id: &MessageId, rich: &RichMessagePayload) -> Result<()> {
        let rich_json = serde_json::to_string(rich).unwrap_or_else(|_| "{}".to_string());
        self.conn.execute(
            "UPDATE messages SET rich_json = ?2 WHERE id = ?1",
            params![msg_id.as_str(), rich_json],
        )?;
        Ok(())
    }

    pub fn purge_view_once_media(&self, msg_id: &MessageId) -> Result<()> {
        self.conn.execute(
            "UPDATE messages SET media_path = NULL, thumb_path = NULL WHERE id = ?1",
            params![msg_id.as_str()],
        )?;
        Ok(())
    }

    pub fn toggle_star_message(&self, msg_id: &MessageId) -> Result<bool> {
        self.conn.execute(
            "UPDATE messages SET starred = CASE WHEN starred = 0 THEN 1 ELSE 0 END WHERE id = ?1",
            params![msg_id.as_str()],
        )?;
        let starred: i64 = self.conn.query_row(
            "SELECT starred FROM messages WHERE id = ?1",
            params![msg_id.as_str()],
            |r| r.get(0),
        )?;
        Ok(starred != 0)
    }

    pub fn list_starred_messages(&self) -> Result<Vec<MessageRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, chat_jid, sender, from_me, body, ts,
                    media_kind, media_path, thumb_path, media_name, media_mime,
                    media_size, media_width, media_height, starred, status,
                    reply_to_id, reply_to_sender, reply_to_preview,
                    reactions_json, edited, deleted, forwarded, rich_json
             FROM messages
             WHERE starred = 1
             ORDER BY ts DESC
             LIMIT 100",
        )?;
        let rows = stmt.query_map([], row_to_message)?;
        rows.collect()
    }

    pub fn set_message_starred(&self, msg_id: &MessageId, starred: bool) -> Result<()> {
        self.conn.execute(
            "UPDATE messages SET starred = ?2 WHERE id = ?1",
            params![msg_id.as_str(), if starred { 1i64 } else { 0i64 }],
        )?;
        Ok(())
    }

    pub fn search_messages_global(
        &self,
        query: &str,
        filter: SearchMediaFilter,
        limit: usize,
    ) -> Result<Vec<MessageRow>> {
        let like_pat = format!("%{}%", query.trim());
        let where_filter = match filter {
            SearchMediaFilter::All => "1 = 1",
            SearchMediaFilter::Photos => "media_kind = 'image'",
            SearchMediaFilter::Videos => "media_kind IN ('video', 'gif')",
            SearchMediaFilter::Links => "(body LIKE '%http://%' OR body LIKE '%https://%')",
            SearchMediaFilter::Documents => "media_kind = 'document'",
            SearchMediaFilter::Audio => "media_kind = 'audio'",
            SearchMediaFilter::Polls => "rich_json LIKE '%\"poll\":{%'",
        };
        let sql = format!(
            "SELECT id, chat_jid, sender, from_me, body, ts,
                    media_kind, media_path, thumb_path, media_name, media_mime,
                    media_size, media_width, media_height, starred, status,
                    reply_to_id, reply_to_sender, reply_to_preview,
                    reactions_json, edited, deleted, forwarded, rich_json
             FROM messages
             WHERE deleted = 0
               AND ({where_filter})
               AND (?1 = '%%' OR body LIKE ?1 OR COALESCE(media_name, '') LIKE ?1)
             ORDER BY ts DESC
             LIMIT ?2"
        );
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map(params![like_pat, limit as i64], row_to_message)?;
        rows.collect()
    }

    pub fn list_chat_media(&self, chat_jid: &Jid, limit: usize) -> Result<Vec<MessageRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, chat_jid, sender, from_me, body, ts,
                    media_kind, media_path, thumb_path, media_name, media_mime,
                    media_size, media_width, media_height, starred, status,
                    reply_to_id, reply_to_sender, reply_to_preview,
                    reactions_json, edited, deleted, forwarded, rich_json
             FROM messages
             WHERE chat_jid = ?1 AND deleted = 0
               AND (media_kind != '' OR body LIKE '%http://%' OR body LIKE '%https://%')
             ORDER BY ts DESC
             LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![chat_jid.as_str(), limit as i64], row_to_message)?;
        rows.collect()
    }

    pub fn set_chat_pinned(&self, jid: &Jid, pinned: bool) -> Result<()> {
        self.conn.execute(
            "UPDATE chats SET pinned = ?2 WHERE jid = ?1",
            params![jid.as_str(), if pinned { 1i64 } else { 0i64 }],
        )?;
        Ok(())
    }

    pub fn set_chat_archived(&self, jid: &Jid, archived: bool) -> Result<()> {
        self.conn.execute(
            "UPDATE chats SET archived = ?2 WHERE jid = ?1",
            params![jid.as_str(), if archived { 1i64 } else { 0i64 }],
        )?;
        Ok(())
    }

    pub fn set_chat_muted_until(&self, jid: &Jid, muted_until: i64) -> Result<()> {
        self.conn.execute(
            "UPDATE chats SET muted_until = ?2 WHERE jid = ?1",
            params![jid.as_str(), muted_until],
        )?;
        Ok(())
    }

    pub fn set_chat_favorite(&self, jid: &Jid, favorite: bool) -> Result<()> {
        self.conn.execute(
            "UPDATE chats SET favorite = ?2 WHERE jid = ?1",
            params![jid.as_str(), if favorite { 1i64 } else { 0i64 }],
        )?;
        Ok(())
    }

    pub fn set_chat_locked(&self, jid: &Jid, locked: bool) -> Result<()> {
        self.conn.execute(
            "UPDATE chats SET locked = ?2 WHERE jid = ?1",
            params![jid.as_str(), if locked { 1i64 } else { 0i64 }],
        )?;
        Ok(())
    }

    pub fn set_chat_theme(&self, jid: &Jid, theme_id: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE chats SET theme_id = ?2 WHERE jid = ?1",
            params![jid.as_str(), theme_id],
        )?;
        Ok(())
    }

    pub fn set_chat_disappearing(&self, jid: &Jid, secs: u32) -> Result<()> {
        self.conn.execute(
            "UPDATE chats SET disappearing_secs = ?2 WHERE jid = ?1",
            params![jid.as_str(), i64::from(secs)],
        )?;
        Ok(())
    }

    pub fn apply_favorites_sync(&self, favorite_jids: &[String]) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute("UPDATE chats SET favorite = 0", [])?;
        for j in favorite_jids {
            tx.execute("UPDATE chats SET favorite = 1 WHERE jid = ?1", params![j])?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn prune_expired_statuses(&self, now_secs: i64) -> Result<()> {
        let cutoff = now_secs - 86_400;
        self.conn.execute(
            "DELETE FROM status_updates WHERE ts > 0 AND ts < ?1",
            params![cutoff],
        )?;
        Ok(())
    }

    pub fn delete_status_update(&self, id: &str) -> Result<()> {
        self.conn.execute("DELETE FROM status_updates WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn run_in_transaction<F>(&self, f: F) -> Result<()>
    where
        F: FnOnce(&Self) -> Result<()>,
    {
        let tx = self.conn.unchecked_transaction()?;
        let res = f(self);
        if res.is_ok() {
            tx.commit()?;
        }
        res
    }

    pub fn set_chat_unread(&self, jid: &Jid, unread: i64) -> Result<()> {
        self.conn.execute(
            "UPDATE chats SET unread = ?2 WHERE jid = ?1",
            params![jid.as_str(), unread],
        )?;
        Ok(())
    }

    pub fn load_pinned_messages(&self) -> HashMap<String, (String, String)> {
        let mut map = HashMap::new();
        if let Ok(mut stmt) = self
            .conn
            .prepare("SELECT chat_jid, message_id, preview FROM pinned_messages")
        {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            }) {
                for (jid, mid, prev) in rows.flatten() {
                    map.insert(jid, (mid, prev));
                }
            }
        }
        map
    }

    pub fn set_pinned_message(&self, chat_jid: &Jid, msg_id: &MessageId, preview: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO pinned_messages (chat_jid, message_id, preview) VALUES (?1, ?2, ?3)
             ON CONFLICT(chat_jid) DO UPDATE SET message_id = excluded.message_id, preview = excluded.preview",
            params![chat_jid.as_str(), msg_id.as_str(), preview],
        )?;
        Ok(())
    }

    pub fn clear_pinned_message(&self, chat_jid: &Jid) -> Result<()> {
        self.conn.execute(
            "DELETE FROM pinned_messages WHERE chat_jid = ?1",
            params![chat_jid.as_str()],
        )?;
        Ok(())
    }

    pub fn load_drafts(&self) -> HashMap<String, String> {
        let mut map = HashMap::new();
        if let Ok(mut stmt) = self.conn.prepare("SELECT chat_jid, draft FROM chat_drafts") {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            }) {
                for (k, v) in rows.flatten() {
                    if !v.is_empty() {
                        map.insert(k, v);
                    }
                }
            }
        }
        map
    }

    pub fn save_draft(&self, chat_jid: &Jid, draft: &str) -> Result<()> {
        if draft.is_empty() {
            self.conn.execute(
                "DELETE FROM chat_drafts WHERE chat_jid = ?1",
                params![chat_jid.as_str()],
            )?;
        } else {
            self.conn.execute(
                "INSERT INTO chat_drafts (chat_jid, draft) VALUES (?1, ?2)
                 ON CONFLICT(chat_jid) DO UPDATE SET draft = excluded.draft",
                params![chat_jid.as_str(), draft],
            )?;
        }
        Ok(())
    }

    pub fn list_labels(&self) -> Vec<BusinessLabel> {
        let mut out = Vec::new();
        if let Ok(mut stmt) = self
            .conn
            .prepare("SELECT id, name, color FROM labels ORDER BY name ASC")
        {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok(BusinessLabel {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    color: r.get(2)?,
                })
            }) {
                out.extend(rows.flatten());
            }
        }
        out
    }

    pub fn upsert_label(&self, label: &BusinessLabel) -> Result<()> {
        self.conn.execute(
            "INSERT INTO labels (id, name, color) VALUES (?1, ?2, ?3)
             ON CONFLICT(id) DO UPDATE SET name = excluded.name, color = excluded.color",
            params![label.id, label.name, label.color],
        )?;
        Ok(())
    }

    pub fn delete_label(&self, id: &str) -> Result<()> {
        self.conn.execute("DELETE FROM chat_labels WHERE label_id = ?1", params![id])?;
        self.conn.execute("DELETE FROM labels WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn list_chat_labels(&self) -> HashMap<String, Vec<String>> {
        let mut map: HashMap<String, Vec<String>> = HashMap::new();
        if let Ok(mut stmt) = self
            .conn
            .prepare("SELECT chat_jid, label_id FROM chat_labels")
        {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            }) {
                for (jid, lid) in rows.flatten() {
                    map.entry(jid).or_default().push(lid);
                }
            }
        }
        map
    }

    pub fn set_chat_label(&self, chat_jid: &str, label_id: &str, attached: bool) -> Result<()> {
        if attached {
            self.conn.execute(
                "INSERT OR IGNORE INTO chat_labels (chat_jid, label_id) VALUES (?1, ?2)",
                params![chat_jid, label_id],
            )?;
        } else {
            self.conn.execute(
                "DELETE FROM chat_labels WHERE chat_jid = ?1 AND label_id = ?2",
                params![chat_jid, label_id],
            )?;
        }
        Ok(())
    }

    pub fn upsert_call_log(&self, entry: &CallLogEntry) -> Result<()> {
        self.conn.execute(
            "INSERT INTO call_logs (call_id, peer_jid, peer_name, is_video, from_me, missed, ts, duration_secs)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(call_id) DO UPDATE SET
                 missed = excluded.missed,
                 duration_secs = MAX(call_logs.duration_secs, excluded.duration_secs)",
            params![
                entry.call_id,
                entry.peer_jid,
                entry.peer_name,
                if entry.is_video { 1i64 } else { 0i64 },
                if entry.from_me { 1i64 } else { 0i64 },
                if entry.missed { 1i64 } else { 0i64 },
                entry.ts,
                entry.duration_secs as i64,
            ],
        )?;
        Ok(())
    }

    pub fn list_call_logs(&self) -> Vec<CallLogEntry> {
        let mut out = Vec::new();
        if let Ok(mut stmt) = self.conn.prepare(
            "SELECT call_id, peer_jid, peer_name, is_video, from_me, missed, ts, duration_secs
             FROM call_logs ORDER BY ts DESC LIMIT 100",
        ) {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok(CallLogEntry {
                    call_id: r.get(0)?,
                    peer_jid: r.get(1)?,
                    peer_name: r.get(2)?,
                    is_video: r.get::<_, i64>(3)? != 0,
                    from_me: r.get::<_, i64>(4)? != 0,
                    missed: r.get::<_, i64>(5)? != 0,
                    ts: r.get(6)?,
                    duration_secs: r.get::<_, i64>(7).unwrap_or(0).max(0) as u64,
                    outcome: String::new(),
                })
            }) {
                out.extend(rows.flatten());
            }
        }
        out
    }

    pub fn insert_status_update(&self, item: &StatusUpdateItem) -> Result<()> {
        let (kind, path, thumb) = match &item.media {
            Some(a) => (
                a.kind.as_str(),
                a.local_path.as_ref().map(|p| p.to_string_lossy().to_string()),
                a.thumb_path.as_ref().map(|p| p.to_string_lossy().to_string()),
            ),
            None => ("", None, None),
        };
        self.conn.execute(
            "INSERT OR REPLACE INTO status_updates (id, sender_jid, sender_name, body, ts, media_kind, media_path, thumb_path)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                item.id,
                item.sender_jid,
                item.sender_name,
                item.body,
                item.ts,
                kind,
                path,
                thumb
            ],
        )?;
        Ok(())
    }

    pub fn list_status_updates(&self) -> Vec<StatusUpdateItem> {
        let mut out = Vec::new();
        if let Ok(mut stmt) = self.conn.prepare(
            "SELECT id, sender_jid, sender_name, body, ts, media_kind, media_path, thumb_path
             FROM status_updates ORDER BY ts DESC LIMIT 80",
        ) {
            if let Ok(rows) = stmt.query_map([], |r| {
                let mk: String = r.get(5)?;
                let media = MediaKind::parse(&mk).map(|kind| MediaAttachment {
                    kind,
                    local_path: r.get::<_, Option<String>>(6).ok().flatten().map(PathBuf::from),
                    thumb_path: r.get::<_, Option<String>>(7).ok().flatten().map(PathBuf::from),
                    file_name: None,
                    mime_type: None,
                    file_size: 0,
                    width: None,
                    height: None,
                });
                Ok(StatusUpdateItem {
                    id: r.get(0)?,
                    sender_jid: r.get(1)?,
                    sender_name: r.get(2)?,
                    body: r.get(3)?,
                    ts: r.get(4)?,
                    media,
                    background_argb: None,
                })
            }) {
                out.extend(rows.flatten());
            }
        }
        out
    }

    pub fn upsert_channels(&self, items: &[ChannelItem]) -> Result<()> {
        for ch in items {
            self.conn.execute(
                "INSERT INTO channels (jid, name, description, subscribers, muted, verified, invite_code, is_admin)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                 ON CONFLICT(jid) DO UPDATE SET
                     name = CASE WHEN excluded.name != '' THEN excluded.name ELSE channels.name END,
                     description = CASE WHEN excluded.description != '' THEN excluded.description ELSE channels.description END,
                     subscribers = MAX(channels.subscribers, excluded.subscribers),
                     muted = excluded.muted,
                     verified = MAX(channels.verified, excluded.verified),
                     invite_code = COALESCE(excluded.invite_code, channels.invite_code),
                     is_admin = excluded.is_admin",
                params![
                    ch.jid,
                    ch.name,
                    ch.description,
                    ch.subscribers as i64,
                    if ch.muted { 1i64 } else { 0i64 },
                    if ch.verified { 1i64 } else { 0i64 },
                    ch.invite_code,
                    if ch.is_admin { 1i64 } else { 0i64 },
                ],
            )?;
        }
        Ok(())
    }

    pub fn list_channels(&self) -> Vec<ChannelItem> {
        let mut out = Vec::new();
        if let Ok(mut stmt) = self.conn.prepare(
            "SELECT jid, name, description, subscribers, muted, verified, invite_code, is_admin
             FROM channels ORDER BY name ASC LIMIT 120",
        ) {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok(ChannelItem {
                    jid: r.get(0)?,
                    name: r.get(1)?,
                    description: r.get(2)?,
                    subscribers: r.get::<_, i64>(3).unwrap_or(0).max(0) as u64,
                    muted: r.get::<_, i64>(4).unwrap_or(0) != 0,
                    verified: r.get::<_, i64>(5).unwrap_or(0) != 0,
                    invite_code: r.get(6)?,
                    is_admin: r.get::<_, i64>(7).unwrap_or(0) != 0,
                })
            }) {
                out.extend(rows.flatten());
            }
        }
        out
    }

    pub fn delete_channel(&self, jid: &str) -> Result<()> {
        self.conn.execute("DELETE FROM channels WHERE jid = ?1", params![jid])?;
        Ok(())
    }

    pub fn insert_scheduled_message(&self, item: &ScheduledMessage) -> Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO scheduled_messages (id, chat_jid, body, send_at, reveal_key_id)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![item.id, item.chat_jid, item.body, item.send_at, item.reveal_key_id],
        )?;
        Ok(())
    }

    pub fn list_scheduled_messages(&self) -> Vec<ScheduledMessage> {
        let mut out = Vec::new();
        if let Ok(mut stmt) = self.conn.prepare(
            "SELECT id, chat_jid, body, send_at, reveal_key_id FROM scheduled_messages ORDER BY send_at ASC LIMIT 100",
        ) {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok(ScheduledMessage {
                    id: r.get(0)?,
                    chat_jid: r.get(1)?,
                    body: r.get(2)?,
                    send_at: r.get(3)?,
                    reveal_key_id: r.get::<_, String>(4).unwrap_or_default(),
                })
            }) {
                out.extend(rows.flatten());
            }
        }
        out
    }

    pub fn delete_scheduled_message(&self, id: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM scheduled_messages WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn upsert_contact_alias(&self, key: &str, phone_digits: &str, display_name: &str) -> Result<()> {
        let clean_key = key
            .split('@')
            .next()
            .unwrap_or(key)
            .split(':')
            .next()
            .unwrap_or(key)
            .trim();
        if clean_key.is_empty() {
            return Ok(());
        }
        let clean_phone: String = phone_digits
            .split('@')
            .next()
            .unwrap_or(phone_digits)
            .split(':')
            .next()
            .unwrap_or(phone_digits)
            .chars()
            .filter(|c| c.is_ascii_digit())
            .collect();
        let clean_name = display_name.trim();
        // Never store WhatsApp redacted phone masks (e.g. "+62 ·········· 81") as a contact name.
        let clean_name = if clean_name.contains('·') || clean_name.contains('•') {
            ""
        } else {
            clean_name
        };
        if clean_phone.is_empty() && clean_name.is_empty() {
            return Ok(());
        }
        self.conn.execute(
            "INSERT INTO contact_directory (key, phone_digits, display_name)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(key) DO UPDATE SET
                 phone_digits = CASE WHEN excluded.phone_digits != '' THEN excluded.phone_digits ELSE contact_directory.phone_digits END,
                 display_name = CASE WHEN excluded.display_name != '' THEN excluded.display_name ELSE contact_directory.display_name END",
            params![clean_key, clean_phone, clean_name],
        )?;
        if !clean_phone.is_empty() && !clean_name.is_empty() && clean_phone != clean_key {
            self.conn.execute(
                "INSERT INTO contact_directory (key, phone_digits, display_name)
                 VALUES (?1, ?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET
                     display_name = CASE WHEN excluded.display_name != '' THEN excluded.display_name ELSE contact_directory.display_name END",
                params![clean_phone, clean_name],
            )?;
        }
        Ok(())
    }

    /// Stores an address-book saved contact name (from App State ContactUpdate or SaveContact).
    /// Saved names always outrank peer push names and also refresh matching chat titles.
    pub fn upsert_saved_contact(&self, key: &str, phone_digits: &str, saved_name: &str) -> Result<()> {
        let clean_key = key
            .split('@')
            .next()
            .unwrap_or(key)
            .split(':')
            .next()
            .unwrap_or(key)
            .trim();
        let clean_phone: String = phone_digits
            .split('@')
            .next()
            .unwrap_or(phone_digits)
            .split(':')
            .next()
            .unwrap_or(phone_digits)
            .chars()
            .filter(|c| c.is_ascii_digit())
            .collect();
        let clean_saved = saved_name.trim();
        if clean_saved.is_empty() || clean_saved.contains('·') || clean_saved.contains('•') {
            return self.upsert_contact_alias(key, phone_digits, "");
        }
        if !clean_key.is_empty() {
            self.conn.execute(
                "INSERT INTO contact_directory (key, phone_digits, display_name, saved_name)
                 VALUES (?1, ?2, ?3, ?3)
                 ON CONFLICT(key) DO UPDATE SET
                     phone_digits = CASE WHEN excluded.phone_digits != '' THEN excluded.phone_digits ELSE contact_directory.phone_digits END,
                     saved_name = excluded.saved_name",
                params![clean_key, clean_phone, clean_saved],
            )?;
            let _ = self.conn.execute(
                "UPDATE chats SET name = ?1 WHERE jid = ?2 OR jid = ?3",
                params![
                    clean_saved,
                    format!("{clean_key}@s.whatsapp.net"),
                    format!("{clean_key}@lid"),
                ],
            );
        }
        if !clean_phone.is_empty() && clean_phone != clean_key {
            self.conn.execute(
                "INSERT INTO contact_directory (key, phone_digits, display_name, saved_name)
                 VALUES (?1, ?1, ?2, ?2)
                 ON CONFLICT(key) DO UPDATE SET
                     saved_name = excluded.saved_name",
                params![clean_phone, clean_saved],
            )?;
            let _ = self.conn.execute(
                "UPDATE chats SET name = ?1 WHERE jid = ?2",
                params![clean_saved, format!("{clean_phone}@s.whatsapp.net")],
            );
        }
        Ok(())
    }

    pub fn load_saved_contacts(&self) -> HashMap<String, String> {
        let mut map = HashMap::new();
        if let Ok(mut stmt) = self
            .conn
            .prepare("SELECT key, saved_name FROM contact_directory WHERE saved_name != ''")
        {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            }) {
                for (k, name) in rows.flatten() {
                    map.insert(k, name);
                }
            }
        }
        map
    }

    pub fn load_contact_directory(&self) -> HashMap<String, (String, String)> {
        let mut map = HashMap::new();
        if let Ok(mut stmt) = self
            .conn
            .prepare("SELECT key, phone_digits, display_name FROM contact_directory")
        {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                ))
            }) {
                for (k, pn, name) in rows.flatten() {
                    map.insert(k, (pn, name));
                }
            }
        }
        map
    }

    pub fn load_settings(&self) -> AppSettings {
        let mut map = HashMap::new();
        if let Ok(mut stmt) = self.conn.prepare("SELECT key, value FROM app_settings") {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            }) {
                for pair in rows.flatten() {
                    map.insert(pair.0, pair.1);
                }
            }
        }
        let mut s = AppSettings::default();
        let get_bool = |k: &str, default: bool| -> bool {
            map.get(k).map(|v| v == "1" || v == "true").unwrap_or(default)
        };
        s.start_at_login = get_bool("start_at_login", s.start_at_login);
        s.replace_text_with_emoji = get_bool("replace_text_with_emoji", s.replace_text_with_emoji);
        s.security_notifications = get_bool("security_notifications", s.security_notifications);
        s.read_receipts = get_bool("read_receipts", s.read_receipts);
        s.app_lock_enabled = get_bool("app_lock_enabled", s.app_lock_enabled);
        if let Some(v) = map.get("app_lock_hash") {
            s.app_lock_hash = v.clone();
        }
        if let Some(v) = map.get("app_lock_timeout") {
            s.app_lock_timeout = AppLockTimeout::parse(v);
        }
        if let Some(v) = map.get("last_seen") {
            s.last_seen = PrivacyAudience::parse(v);
        }
        if let Some(v) = map.get("profile_photo_visibility") {
            s.profile_photo_visibility = PrivacyAudience::parse(v);
        }
        if let Some(v) = map.get("about_visibility") {
            s.about_visibility = PrivacyAudience::parse(v);
        }
        s.online_visibility_everyone =
            get_bool("online_visibility_everyone", s.online_visibility_everyone);
        if let Some(v) = map.get("group_add_visibility") {
            s.group_add_visibility = PrivacyAudience::parse(v);
        }
        s.call_add_known_only = get_bool("call_add_known_only", s.call_add_known_only);
        s.messages_contacts_only = get_bool("messages_contacts_only", s.messages_contacts_only);
        s.defense_mode_enabled = get_bool("defense_mode_enabled", s.defense_mode_enabled);
        s.time_format_24h = get_bool("time_format_24h", s.time_format_24h);
        s.keep_chats_archived = get_bool("keep_chats_archived", s.keep_chats_archived);
        if let Some(v) = map.get("link_platform_mode") {
            s.link_platform_mode = crate::types::LinkPlatformMode::parse(v);
        }
        if let Some(v) = map.get("disappearing_timer") {
            s.disappearing_timer = DisappearingTimer::parse(v);
        }
        if let Some(v) = map.get("theme") {
            s.theme = AppTheme::parse(v);
        }
        if let Some(v) = map.get("palette_style") {
            s.palette_style = PaletteStyle::parse(v);
        }
        if let Some(v) = map.get("wallpaper") {
            s.wallpaper = WallpaperPreset::parse(v);
        }
        s.show_doodles = get_bool("show_doodles", s.show_doodles);
        s.enter_is_send = get_bool("enter_is_send", s.enter_is_send);
        s.auto_download_photos = get_bool("auto_download_photos", s.auto_download_photos);
        s.auto_download_documents = get_bool("auto_download_documents", s.auto_download_documents);
        s.auto_download_audio = get_bool("auto_download_audio", s.auto_download_audio);
        s.auto_download_videos = get_bool("auto_download_videos", s.auto_download_videos);
        s.tenor_gifs_enabled = get_bool("tenor_gifs_enabled", s.tenor_gifs_enabled);
        if let Some(v) = map.get("gif_api_key") {
            s.gif_api_key = v.clone();
        }
        if let Some(v) = map.get("recent_emojis") {
            if let Ok(parsed) = serde_json::from_str::<Vec<String>>(v) {
                if !parsed.is_empty() {
                    s.recent_emojis = parsed;
                }
            }
        }
        s.notify_messages = get_bool("notify_messages", s.notify_messages);
        s.notify_groups = get_bool("notify_groups", s.notify_groups);
        s.notify_calls = get_bool("notify_calls", s.notify_calls);
        s.notify_previews = get_bool("notify_previews", s.notify_previews);
        s.notify_reactions = get_bool("notify_reactions", s.notify_reactions);
        s.incoming_sounds = get_bool("incoming_sounds", s.incoming_sounds);
        s.outgoing_sounds = get_bool("outgoing_sounds", s.outgoing_sounds);
        s.disable_link_previews = get_bool("disable_link_previews", s.disable_link_previews);
        s.reduced_motion = get_bool("reduced_motion", s.reduced_motion);
        if let Some(v) = map.get("custom_bg_path") {
            s.custom_bg_path = v.clone();
        }
        if let Some(v) = map.get("custom_bg_color") {
            s.custom_bg_color = v.clone();
        }
        if let Some(v) = map.get("custom_bg_dim") {
            if let Ok(d) = v.parse::<u8>() {
                s.custom_bg_dim = d.min(85);
            }
        }
        s.minimize_to_tray = get_bool("minimize_to_tray", s.minimize_to_tray);
        if let Some(v) = map.get("audio_input_device") {
            s.audio_input_device = v.clone();
        }
        if let Some(v) = map.get("audio_output_device") {
            s.audio_output_device = v.clone();
        }
        if let Some(v) = map.get("sidebar_width") {
            if let Ok(w) = v.parse::<u16>() {
                s.sidebar_width = w.clamp(280, 520);
            }
        }
        s.protect_ip_in_calls = get_bool("protect_ip_in_calls", s.protect_ip_in_calls);
        s.chat_lock_hide_chats = get_bool("chat_lock_hide_chats", s.chat_lock_hide_chats);
        s.away_message_enabled = get_bool("away_message_enabled", s.away_message_enabled);
        if let Some(v) = map.get("away_message_text") {
            s.away_message_text = v.clone();
        }
        s.greeting_message_enabled = get_bool("greeting_message_enabled", s.greeting_message_enabled);
        if let Some(v) = map.get("greeting_message_text") {
            s.greeting_message_text = v.clone();
        }
        if let Some(v) = map.get("whisper_cli_path") {
            s.whisper_cli_path = v.clone();
        }
        s
    }

    pub fn save_setting(&self, key: &str, value: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO app_settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    pub fn load_privacy_blur(&self) -> PrivacyBlurConfig {
        let mut map = HashMap::new();
        if let Ok(mut stmt) = self
            .conn
            .prepare("SELECT key, value FROM app_settings WHERE key LIKE 'privacy_blur_%'")
        {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            }) {
                for pair in rows.flatten() {
                    map.insert(pair.0, pair.1);
                }
            }
        }
        let mut cfg = PrivacyBlurConfig::default();
        let get_bool = |k: &str, def: bool| -> bool {
            map.get(k).map(|v| v == "1" || v == "true").unwrap_or(def)
        };
        cfg.enabled = get_bool("privacy_blur_enabled", cfg.enabled);
        cfg.blur_messages = get_bool("privacy_blur_messages", cfg.blur_messages);
        cfg.blur_previews = get_bool("privacy_blur_previews", cfg.blur_previews);
        cfg.blur_contacts = get_bool("privacy_blur_contacts", cfg.blur_contacts);
        cfg.blur_media = get_bool("privacy_blur_media", cfg.blur_media);
        cfg.blur_composer = get_bool("privacy_blur_composer", cfg.blur_composer);
        if let Some(v) = map.get("privacy_blur_strength") {
            cfg.strength = BlurStrength::parse(v);
        }
        cfg
    }

    pub fn save_privacy_blur(&self, cfg: PrivacyBlurConfig) -> Result<()> {
        let b = |v: bool| if v { "1" } else { "0" };
        self.save_setting("privacy_blur_enabled", b(cfg.enabled))?;
        self.save_setting("privacy_blur_messages", b(cfg.blur_messages))?;
        self.save_setting("privacy_blur_previews", b(cfg.blur_previews))?;
        self.save_setting("privacy_blur_contacts", b(cfg.blur_contacts))?;
        self.save_setting("privacy_blur_media", b(cfg.blur_media))?;
        self.save_setting("privacy_blur_composer", b(cfg.blur_composer))?;
        self.save_setting("privacy_blur_strength", cfg.strength.as_str())?;
        Ok(())
    }

    pub fn list_quick_replies(&self) -> Vec<QuickReply> {
        let mut out = Vec::new();
        if let Ok(mut stmt) = self
            .conn
            .prepare("SELECT qr_id, shortcut, message FROM quick_replies ORDER BY shortcut ASC")
        {
            if let Ok(rows) = stmt.query_map([], |r| {
                let id: String = r.get(0)?;
                let shortcut: String = r.get(1)?;
                Ok(QuickReply {
                    id: if id.is_empty() { shortcut.clone() } else { id },
                    shortcut,
                    message: r.get(2)?,
                })
            }) {
                out.extend(rows.flatten());
            }
        }
        out
    }

    pub fn upsert_quick_reply(&self, id: &str, shortcut: &str, message: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO quick_replies (shortcut, message, qr_id) VALUES (?1, ?2, ?3)
             ON CONFLICT(shortcut) DO UPDATE SET message = excluded.message, qr_id = excluded.qr_id",
            params![shortcut, message, id],
        )?;
        Ok(())
    }

    pub fn delete_quick_reply(&self, shortcut: &str) -> Result<()> {
        self.conn.execute(
            "DELETE FROM quick_replies WHERE shortcut = ?1",
            params![shortcut],
        )?;
        Ok(())
    }

    pub fn upsert_history_chat(
        &self,
        jid: &Jid,
        name: &str,
        unread: i64,
        last_preview: &str,
        last_ts: i64,
        pinned: bool,
        archived: bool,
        muted_until: i64,
    ) -> Result<()> {
        self.conn.execute(
            "INSERT INTO chats (jid, name, unread, last_preview, last_ts, pinned, archived, muted_until)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(jid) DO UPDATE SET
                 name = CASE WHEN excluded.name != '' THEN excluded.name ELSE chats.name END,
                 unread = excluded.unread,
                 last_preview = CASE WHEN excluded.last_preview != '' THEN excluded.last_preview ELSE chats.last_preview END,
                 last_ts = MAX(chats.last_ts, excluded.last_ts),
                 pinned = MAX(chats.pinned, excluded.pinned),
                 archived = MAX(chats.archived, excluded.archived),
                 muted_until = MAX(chats.muted_until, excluded.muted_until)",
            params![
                jid.as_str(),
                name,
                unread,
                last_preview,
                last_ts,
                if pinned { 1i64 } else { 0i64 },
                if archived { 1i64 } else { 0i64 },
                muted_until
            ],
        )?;
        Ok(())
    }

    pub fn mark_chat_read(&self, chat_jid: &Jid) -> Result<()> {
        self.conn.execute(
            "UPDATE chats SET unread = 0 WHERE jid = ?1",
            params![chat_jid.as_str()],
        )?;
        Ok(())
    }

    pub fn mark_all_read(&self) -> Result<()> {
        self.conn.execute("UPDATE chats SET unread = 0", [])?;
        Ok(())
    }

    pub fn clear_chat_messages(&self, chat_jid: &Jid) -> Result<()> {
        self.conn.execute(
            "DELETE FROM messages WHERE chat_jid = ?1",
            params![chat_jid.as_str()],
        )?;
        self.conn.execute(
            "UPDATE chats SET last_preview = '' WHERE jid = ?1",
            params![chat_jid.as_str()],
        )?;
        Ok(())
    }

    pub fn delete_chat(&self, chat_jid: &Jid) -> Result<()> {
        self.conn.execute(
            "DELETE FROM messages WHERE chat_jid = ?1",
            params![chat_jid.as_str()],
        )?;
        self.conn.execute(
            "DELETE FROM chats WHERE jid = ?1",
            params![chat_jid.as_str()],
        )?;
        Ok(())
    }

    pub fn clear_all(&self) -> Result<()> {
        self.conn
            .execute_batch("DELETE FROM messages; DELETE FROM chats; DELETE FROM pinned_messages; DELETE FROM chat_drafts; DELETE FROM chat_labels; DELETE FROM message_receipts; DELETE FROM contact_notes; VACUUM;")
    }

    /// Reclaims transient SQLite page-cache buffers back to the OS allocator immediately.
    pub fn shrink_memory(&self) {
        let _ = self.conn.execute_batch("PRAGMA shrink_memory;");
    }

    pub fn upsert_message_receipt(
        &self,
        message_id: &str,
        participant_jid: &str,
        status: MessageStatus,
        ts: i64,
    ) -> Result<()> {
        let st = status.as_i64();
        self.conn.execute(
            "INSERT INTO message_receipts (message_id, participant_jid, status, ts)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(message_id, participant_jid) DO UPDATE SET
                 status = MAX(message_receipts.status, excluded.status),
                 ts = CASE WHEN excluded.status >= message_receipts.status THEN excluded.ts ELSE message_receipts.ts END",
            params![message_id, participant_jid, st, ts],
        )?;
        Ok(())
    }

    pub fn list_message_receipts(&self, message_id: &str) -> Vec<MessageReceiptEntry> {
        let Ok(mut stmt) = self.conn.prepare(
            "SELECT participant_jid, status, ts FROM message_receipts WHERE message_id = ?1 ORDER BY status DESC, ts DESC",
        ) else {
            return Vec::new();
        };
        let Ok(rows) = stmt.query_map(params![message_id], |r| {
            Ok(MessageReceiptEntry {
                participant_jid: r.get(0)?,
                status: MessageStatus::from_i64(r.get::<_, i64>(1).unwrap_or(2)),
                ts: r.get(2)?,
            })
        }) else {
            return Vec::new();
        };
        rows.flatten().collect()
    }

    pub fn list_custom_lists(&self) -> Vec<CustomChatList> {
        let Ok(mut stmt) = self
            .conn
            .prepare("SELECT id, name FROM custom_lists ORDER BY created_at ASC, name ASC")
        else {
            return Vec::new();
        };
        let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
        else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for (id, name) in rows.flatten() {
            let mut jids = Vec::new();
            if let Ok(mut mstmt) = self
                .conn
                .prepare("SELECT chat_jid FROM custom_list_members WHERE list_id = ?1")
            {
                if let Ok(mrows) = mstmt.query_map(params![&id], |r| r.get::<_, String>(0)) {
                    jids = mrows.flatten().collect();
                }
            }
            out.push(CustomChatList {
                id,
                name,
                chat_jids: jids,
            });
        }
        out
    }

    pub fn upsert_custom_list(&self, id: &str, name: &str, created_at: i64) -> Result<()> {
        self.conn.execute(
            "INSERT INTO custom_lists (id, name, created_at) VALUES (?1, ?2, ?3)
             ON CONFLICT(id) DO UPDATE SET name = excluded.name",
            params![id, name, created_at],
        )?;
        Ok(())
    }

    pub fn delete_custom_list(&self, id: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM custom_list_members WHERE list_id = ?1", params![id])?;
        self.conn
            .execute("DELETE FROM custom_lists WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn set_custom_list_member(&self, list_id: &str, chat_jid: &str, member: bool) -> Result<()> {
        if member {
            self.conn.execute(
                "INSERT OR IGNORE INTO custom_list_members (list_id, chat_jid) VALUES (?1, ?2)",
                params![list_id, chat_jid],
            )?;
        } else {
            self.conn.execute(
                "DELETE FROM custom_list_members WHERE list_id = ?1 AND chat_jid = ?2",
                params![list_id, chat_jid],
            )?;
        }
        Ok(())
    }

    pub fn list_favorites(&self) -> Vec<String> {
        let Ok(mut stmt) = self
            .conn
            .prepare("SELECT jid FROM chats WHERE favorite = 1 ORDER BY last_ts DESC")
        else {
            return Vec::new();
        };
        let Ok(rows) = stmt.query_map([], |r| r.get::<_, String>(0)) else {
            return Vec::new();
        };
        rows.flatten().collect()
    }

    pub fn upsert_contact_note(&self, note: &ContactNote) -> Result<()> {
        self.conn.execute(
            "INSERT INTO contact_notes (id, chat_jid, content, updated_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(id) DO UPDATE SET
                 chat_jid = excluded.chat_jid,
                 content = excluded.content,
                 updated_at = excluded.updated_at",
            params![note.id, note.chat_jid, note.content, note.updated_at],
        )?;
        Ok(())
    }

    pub fn delete_contact_note(&self, id: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM contact_notes WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn list_contact_notes(&self, chat_jid: &str) -> Vec<ContactNote> {
        let Ok(mut stmt) = self.conn.prepare(
            "SELECT id, chat_jid, content, updated_at FROM contact_notes WHERE chat_jid = ?1 ORDER BY updated_at DESC",
        ) else {
            return Vec::new();
        };
        let Ok(rows) = stmt.query_map(params![chat_jid], |r| {
            Ok(ContactNote {
                id: r.get(0)?,
                chat_jid: r.get(1)?,
                content: r.get(2)?,
                updated_at: r.get(3)?,
            })
        }) else {
            return Vec::new();
        };
        rows.flatten().collect()
    }

    pub fn save_message_transcript(&self, msg_id: &str, transcript: &str, ts: i64) -> Result<()> {
        self.conn.execute(
            "INSERT INTO message_transcripts (message_id, transcript, updated_at)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(message_id) DO UPDATE SET
                 transcript = excluded.transcript,
                 updated_at = excluded.updated_at",
            params![msg_id, transcript, ts],
        )?;
        Ok(())
    }

    pub fn list_all_transcripts(&self) -> HashMap<String, String> {
        let mut out = HashMap::new();
        if let Ok(mut stmt) = self
            .conn
            .prepare("SELECT message_id, transcript FROM message_transcripts")
        {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?))
            }) {
                for (k, v) in rows.flatten() {
                    out.insert(k, v);
                }
            }
        }
        out
    }

    pub fn record_status_viewer(&self, status_id: &str, viewer_jid: &str, ts: i64) -> Result<()> {
        self.conn.execute(
            "INSERT INTO status_viewers (status_id, viewer_jid, ts)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(status_id, viewer_jid) DO UPDATE SET
                 ts = MAX(status_viewers.ts, excluded.ts)",
            params![status_id, viewer_jid, ts],
        )?;
        Ok(())
    }

    pub fn list_status_viewers(&self, status_id: &str) -> Vec<crate::types::StatusViewerRow> {
        let Ok(mut stmt) = self.conn.prepare(
            "SELECT viewer_jid, ts FROM status_viewers WHERE status_id = ?1 ORDER BY ts DESC",
        ) else {
            return Vec::new();
        };
        let Ok(rows) = stmt.query_map(params![status_id], |r| {
            Ok(crate::types::StatusViewerRow {
                viewer_jid: r.get(0)?,
                ts: r.get(1)?,
            })
        }) else {
            return Vec::new();
        };
        rows.flatten().collect()
    }

    pub fn list_all_messages_for_export(&self, chat_jid: &Jid) -> Result<Vec<(i64, String, bool, String, Option<String>)>> {
        let mut stmt = self.conn.prepare(
            "SELECT ts, sender, direction, body, media_name
             FROM messages
             WHERE chat_jid = ?1 AND deleted = 0
             ORDER BY ts ASC, rowid ASC
             LIMIT 25000",
        )?;
        let rows = stmt.query_map(params![chat_jid.as_str()], |r| {
            let dir: i64 = r.get(2)?;
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                dir == 1,
                r.get::<_, String>(3)?,
                r.get::<_, Option<String>>(4)?,
            ))
        })?;
        Ok(rows.flatten().collect())
    }

    /// Recovers `(poll_msg_id, creator_jid, message_secret, option_names)` for live poll vote decryption.
    pub fn load_poll_secrets(&self) -> Vec<(String, String, Vec<u8>, Vec<String>)> {
        let Ok(mut stmt) = self.conn.prepare(
            "SELECT id, rich_json FROM messages WHERE rich_json LIKE '%\"poll\"%' ORDER BY ts DESC LIMIT 200",
        ) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        if let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
        {
            for (id, rj) in rows.flatten() {
                if let Ok(rich) = serde_json::from_str::<RichMessagePayload>(&rj) {
                    if let Some(poll) = rich.poll {
                        if !poll.message_secret.is_empty() && !poll.creator_jid.is_empty() {
                            let opts = poll.options.into_iter().map(|o| o.name).collect();
                            out.push((id, poll.creator_jid, poll.message_secret, opts));
                        }
                    }
                }
            }
        }
        out
    }

    /// Applies a live decrypted peer vote to a poll message and recalculates every option's vote tally.
    pub fn apply_poll_vote(
        &self,
        poll_msg_id: &MessageId,
        voter_jid: &str,
        selected_options: &[String],
        ts: i64,
    ) -> Result<Option<RichMessagePayload>> {
        let raw: Option<String> = self
            .conn
            .query_row(
                "SELECT rich_json FROM messages WHERE id = ?1",
                params![poll_msg_id.as_str()],
                |r| r.get(0),
            )
            .ok();
        let Some(rj) = raw else {
            return Ok(None);
        };
        let Ok(mut rich) = serde_json::from_str::<RichMessagePayload>(&rj) else {
            return Ok(None);
        };
        let Some(ref mut poll) = rich.poll else {
            return Ok(None);
        };
        poll.voter_records.retain(|v| v.voter_jid != voter_jid);
        if !selected_options.is_empty() {
            poll.voter_records.push(PollVoteRecord {
                voter_jid: voter_jid.to_string(),
                selected_options: selected_options.to_vec(),
                ts,
            });
        }
        // Recompute exact vote counts per option from voter records + own local selection
        for (idx, opt) in poll.options.iter_mut().enumerate() {
            let peer_votes = poll
                .voter_records
                .iter()
                .filter(|vr| vr.selected_options.iter().any(|name| name == &opt.name))
                .count() as u32;
            let my_extra = if poll.my_selected.contains(&idx)
                && !poll
                    .voter_records
                    .iter()
                    .any(|vr| vr.voter_jid == "me" && vr.selected_options.iter().any(|n| n == &opt.name))
            {
                1
            } else {
                0
            };
            opt.votes = peer_votes + my_extra;
        }
        let new_json = serde_json::to_string(&rich).unwrap_or_else(|_| "{}".to_string());
        self.conn.execute(
            "UPDATE messages SET rich_json = ?1 WHERE id = ?2",
            params![new_json, poll_msg_id.as_str()],
        )?;
        Ok(Some(rich))
    }

    pub fn toggle_message_label(
        &self,
        message_id: &str,
        label_id: &str,
        attached: bool,
    ) -> Result<()> {
        let raw: Option<String> = self
            .conn
            .query_row(
                "SELECT rich_json FROM messages WHERE id = ?1",
                params![message_id],
                |r| r.get(0),
            )
            .ok();
        let Some(rj) = raw else {
            return Ok(());
        };
        let Ok(mut rich) = serde_json::from_str::<RichMessagePayload>(&rj) else {
            return Ok(());
        };
        if attached {
            if !rich.label_ids.iter().any(|id| id == label_id) {
                rich.label_ids.push(label_id.to_string());
            }
        } else {
            rich.label_ids.retain(|id| id != label_id);
        }
        let new_json = serde_json::to_string(&rich).unwrap_or_else(|_| "{}".to_string());
        self.conn.execute(
            "UPDATE messages SET rich_json = ?1 WHERE id = ?2",
            params![new_json, message_id],
        )?;
        Ok(())
    }
}

fn row_to_message(row: &rusqlite::Row<'_>) -> Result<MessageRow> {
    let media_kind_raw: String = row.get(6)?;
    let media = MediaKind::parse(&media_kind_raw).map(|kind| MediaAttachment {
        kind,
        local_path: row.get::<_, Option<String>>(7).ok().flatten().map(PathBuf::from),
        thumb_path: row.get::<_, Option<String>>(8).ok().flatten().map(PathBuf::from),
        file_name: row.get::<_, Option<String>>(9).ok().flatten(),
        mime_type: row.get::<_, Option<String>>(10).ok().flatten(),
        file_size: row.get::<_, i64>(11).unwrap_or(0).max(0) as u64,
        width: row.get::<_, Option<i64>>(12).ok().flatten().and_then(|v| u32::try_from(v).ok()),
        height: row.get::<_, Option<i64>>(13).ok().flatten().and_then(|v| u32::try_from(v).ok()),
    });
    let reply_to = match (
        row.get::<_, Option<String>>(16).ok().flatten(),
        row.get::<_, Option<String>>(17).ok().flatten(),
        row.get::<_, Option<String>>(18).ok().flatten(),
    ) {
        (Some(mid), sender, preview) if !mid.is_empty() => Some(ReplyQuote {
            message_id: mid,
            sender: sender.unwrap_or_default(),
            preview: preview.unwrap_or_default(),
        }),
        _ => None,
    };
    let reactions_raw: String = row.get::<_, String>(19).unwrap_or_else(|_| "[]".to_string());
    let reactions: Vec<MessageReaction> = serde_json::from_str(&reactions_raw).unwrap_or_default();
    let rich_raw: String = row.get::<_, String>(23).unwrap_or_else(|_| "{}".to_string());
    let rich: RichMessagePayload = serde_json::from_str(&rich_raw).unwrap_or_default();
    Ok(MessageRow {
        id: MessageId::new(row.get::<_, String>(0)?),
        chat_jid: Jid::new(row.get::<_, String>(1)?),
        sender: row.get(2)?,
        direction: MessageDirection::from_i64(row.get::<_, i64>(3)?),
        body: row.get(4)?,
        ts: row.get(5)?,
        media,
        starred: row.get::<_, i64>(14).unwrap_or(0) != 0,
        status: MessageStatus::from_i64(row.get::<_, i64>(15).unwrap_or(1)),
        reply_to,
        reactions,
        edited: row.get::<_, i64>(20).unwrap_or(0) != 0,
        deleted: row.get::<_, i64>(21).unwrap_or(0) != 0,
        forwarded: row.get::<_, i64>(22).unwrap_or(0) != 0,
        rich,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn persists_media_metadata_and_settings() {
        let store = LocalStore::open(Path::new(":memory:")).expect("open in-memory db");
        let chat = Jid::new("628123456789@s.whatsapp.net");
        let msg = MessageRow {
            id: MessageId::new("m-1"),
            chat_jid: chat.clone(),
            sender: "You".to_string(),
            direction: MessageDirection::Outgoing,
            body: "Design deck".to_string(),
            ts: 1_700_000_000,
            media: Some(MediaAttachment {
                kind: MediaKind::Document,
                local_path: Some(PathBuf::from("/tmp/deck.pdf")),
                thumb_path: None,
                file_name: Some("deck.pdf".to_string()),
                mime_type: Some("application/pdf".to_string()),
                file_size: 245_760,
                width: None,
                height: None,
            }),
            starred: false,
            status: MessageStatus::Sent,
            reply_to: None,
            reactions: Vec::new(),
            edited: false,
            deleted: false,
            forwarded: false,
            rich: RichMessagePayload::default(),
        };
        store.insert_message(&msg, false).expect("insert media msg");

        let loaded = store.load_messages(&chat, 10).expect("load messages");
        assert_eq!(loaded.len(), 1);
        let media = loaded[0].media.as_ref().expect("media persisted");
        assert_eq!(media.kind, MediaKind::Document);
        assert_eq!(media.file_name.as_deref(), Some("deck.pdf"));
        assert_eq!(media.file_size, 245_760);

        let chats = store.list_chats().expect("list chats");
        assert_eq!(chats[0].last_preview, "Document: deck.pdf - Design deck");
        assert_eq!(chats[0].unread, 0);

        let incoming = MessageRow {
            id: MessageId::new("m-2"),
            chat_jid: chat.clone(),
            sender: "Alice".to_string(),
            direction: MessageDirection::Incoming,
            body: "Got it".to_string(),
            ts: 1_700_000_050,
            media: None,
            starred: false,
            status: MessageStatus::Delivered,
            reply_to: None,
            reactions: Vec::new(),
            edited: false,
            deleted: false,
            forwarded: false,
            rich: RichMessagePayload::default(),
        };
        store.insert_message(&incoming, true).expect("insert incoming");
        let chats_after = store.list_chats().expect("list chats");
        assert_eq!(chats_after[0].unread, 1);

        store.save_setting("theme", "light").expect("save theme");
        store.save_setting("read_receipts", "0").expect("save read receipts");
        let settings = store.load_settings();
        assert_eq!(settings.theme, AppTheme::Light);
        assert!(!settings.read_receipts);
    }
}
