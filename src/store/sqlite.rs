#![allow(dead_code)]
use crate::accounts::AccountRegistry;
use crate::types::{
    AppLockTimeout, AppSettings, AppTheme, AutoReplyAudience, AutoReplySchedule, BlurStrength,
    BroadcastCampaignItem, BusinessLabel, CallLogEntry, ChannelItem, ChatAssignmentItem,
    ContactNote, ContactRecord, CrmCustomerProfile, CustomChatList, DisappearingTimer, Jid,
    MediaAttachment, MediaKind, MessageDirection, MessageId, MessageReaction, MessageReceiptEntry,
    MessageStatus, PaletteStyle, PollVoteRecord, PrivacyAudience, PrivacyBlurConfig, QuickReply,
    ReplyQuote, RevokedArchiveEntry, RichMessagePayload, ScheduledMessage, SharableEventItem,
    StatusUpdateItem, SuperSearchHit, SyncedStickerItem, WallpaperPreset,
};
use rusqlite::{Connection, OptionalExtension, Result, params};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct ChatRow {
    pub jid: Jid,
    pub name: String,
    pub unread: i64,
    pub last_preview: String,
    pub last_sender: String,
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
pub struct UnifiedChatRow {
    pub account_id: String,
    pub account_label: String,
    pub is_business: bool,
    pub chat: ChatRow,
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
fn migrate_legacy_media_paths(conn: &Connection, db_path: &Path) -> Result<()> {
    let Some(data_dir) = db_path.parent() else {
        return Ok(());
    };
    let dir_str = data_dir.to_string_lossy();
    let (old_seg, new_seg) = if dir_str.contains("\\RustWisp") {
        ("\\wa-native-rust\\", "\\RustWisp\\")
    } else if dir_str.contains("/Library/Application Support/RustWisp") {
        (
            "/.local/share/wa-native-rust/",
            "/Library/Application Support/RustWisp/",
        )
    } else if dir_str.contains("/rustwisp") {
        ("/wa-native-rust/", "/rustwisp/")
    } else {
        return Ok(());
    };
    let pattern = format!("%{old_seg}%");
    conn.execute(
        "UPDATE messages SET media_path = REPLACE(media_path, ?1, ?2) WHERE media_path LIKE ?3",
        params![old_seg, new_seg, &pattern],
    )?;
    conn.execute(
        "UPDATE messages SET thumb_path = REPLACE(thumb_path, ?1, ?2) WHERE thumb_path LIKE ?3",
        params![old_seg, new_seg, &pattern],
    )?;
    conn.execute(
        "UPDATE status_updates SET media_path = REPLACE(media_path, ?1, ?2) WHERE media_path LIKE ?3",
        params![old_seg, new_seg, &pattern],
    )?;
    conn.execute(
        "UPDATE status_updates SET thumb_path = REPLACE(thumb_path, ?1, ?2) WHERE thumb_path LIKE ?3",
        params![old_seg, new_seg, &pattern],
    )?;
    conn.execute(
        "UPDATE app_settings SET value = REPLACE(value, ?1, ?2) WHERE value LIKE ?3",
        params![old_seg, new_seg, &pattern],
    )?;
    Ok(())
}

fn ensure_power_tables(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS anti_revoke_archive (
             msg_id TEXT PRIMARY KEY,
             chat_jid TEXT NOT NULL,
             sender TEXT NOT NULL,
             original_body TEXT NOT NULL,
             media_path TEXT,
             original_ts INTEGER NOT NULL,
             revoked_at INTEGER NOT NULL
         );
         CREATE INDEX IF NOT EXISTS idx_anti_revoke_ts ON anti_revoke_archive(revoked_at DESC);
         CREATE TABLE IF NOT EXISTS synced_stickers (
             filehash TEXT PRIMARY KEY,
             local_path TEXT NOT NULL,
             is_favorite INTEGER NOT NULL DEFAULT 0,
             updated_at INTEGER NOT NULL
         );
         CREATE INDEX IF NOT EXISTS idx_synced_stickers_fav ON synced_stickers(is_favorite DESC, updated_at DESC);",
    )?;
    conn.execute_batch(
        "CREATE VIRTUAL TABLE IF NOT EXISTS messages_fts USING fts5(
             msg_id UNINDEXED,
             chat_jid UNINDEXED,
             sender,
             body,
             transcript,
             ts UNINDEXED
         );",
    )?;
    Ok(())
}

fn prepare_timeline(conn: &Connection, path: &Path) -> Result<()> {
    // SQLite stores rowid ascending at the end of a non-unique index. A reverse
    // scan therefore yields both ts DESC and rowid DESC without a temp sort.
    conn.execute_batch(
        "CREATE INDEX IF NOT EXISTS messages_by_chat ON messages(chat_jid, ts);
        DROP INDEX IF EXISTS idx_messages_chat_ts;
        CREATE INDEX IF NOT EXISTS polls_by_time ON messages(ts DESC)
            WHERE CASE WHEN json_valid(rich_json) THEN json_type(rich_json,'$.poll')='object' END;
        CREATE INDEX IF NOT EXISTS starred_by_time ON messages(ts DESC) WHERE starred = 1;
        CREATE INDEX IF NOT EXISTS chats_by_time ON chats(pinned DESC, last_ts DESC, jid);",
    )?;
    migrate_legacy_media_paths(conn, path)?;
    conn.execute(
        "INSERT OR REPLACE INTO app_settings(key,value) VALUES ('timeline_index_v1','1')",
        [],
    )?;
    Ok(())
}

fn install_status_fields(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS status_viewers (
            status_id TEXT NOT NULL, viewer_jid TEXT NOT NULL,
            ts INTEGER NOT NULL DEFAULT 0, liked INTEGER NOT NULL DEFAULT 0,
            PRIMARY KEY (status_id, viewer_jid)
        );",
    )?;
    for (name, definition) in [
        ("background_argb", "INTEGER"),
        ("media_mime", "TEXT"),
        ("viewed", "INTEGER NOT NULL DEFAULT 0"),
        ("liked", "INTEGER NOT NULL DEFAULT 0"),
        ("recipients", "TEXT"),
    ] {
        if !conn.column_exists(None, "status_updates", name)? {
            conn.execute(
                &format!("ALTER TABLE status_updates ADD COLUMN {name} {definition}"),
                [],
            )?;
        }
    }
    if !conn.column_exists(None, "status_viewers", "liked")? {
        conn.execute(
            "ALTER TABLE status_viewers ADD COLUMN liked INTEGER NOT NULL DEFAULT 0",
            [],
        )?;
    }
    conn.execute_batch(
        "CREATE INDEX IF NOT EXISTS statuses_by_time ON status_updates(ts DESC);
         CREATE TRIGGER IF NOT EXISTS status_deleted AFTER DELETE ON status_updates BEGIN
             DELETE FROM status_viewers WHERE status_id=old.id;
         END;",
    )
}

fn install_reads(conn: &Connection) -> Result<()> {
    for (table, column, definition) in [
        ("messages", "local_unread", "INTEGER NOT NULL DEFAULT 0"),
        ("chats", "manual_unread", "INTEGER NOT NULL DEFAULT 0"),
        ("chats", "read_ts", "INTEGER NOT NULL DEFAULT -1"),
        ("chats", "read_id", "TEXT NOT NULL DEFAULT ''"),
    ] {
        if !conn.column_exists(None, table, column)? {
            conn.execute(&format!("ALTER TABLE {table} ADD COLUMN {column} {definition}"), [])?;
        }
    }
    conn.execute_batch(
        "CREATE INDEX IF NOT EXISTS unread_by_chat ON messages(chat_jid, ts) WHERE local_unread=1;
         CREATE INDEX IF NOT EXISTS unread_inbox ON chats(unread,manual_unread)
            WHERE archived=0 AND (unread>0 OR manual_unread>0);
         CREATE TRIGGER IF NOT EXISTS unread_deleted AFTER DELETE ON messages
         WHEN old.local_unread=1 BEGIN
             UPDATE chats SET unread=MAX(0,unread-1) WHERE jid=old.chat_jid;
         END;"
    )?;
    let mut query = conn.prepare("SELECT jid,unread FROM chats WHERE unread>0 AND read_ts<0")?;
    let rows = query.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))?;
    for row in rows {
        let (jid, count) = row?;
        seed_unread(conn, &jid, count)?;
    }
    Ok(())
}

fn seed_unread(conn: &Connection, jid: &str, count: i64) -> Result<()> {
    if count <= 0 { return Ok(()); }
    conn.prepare_cached(
        "UPDATE messages SET local_unread=1 WHERE local_unread=0 AND rowid IN (
            SELECT m.rowid FROM messages m JOIN chats c ON c.jid=m.chat_jid
            WHERE m.chat_jid=?1 AND m.from_me=0 AND m.deleted=0 AND m.id NOT GLOB 'rw-setting:*' AND
              (m.ts>c.read_ts OR (m.ts=c.read_ts AND m.rowid>
                 (SELECT rowid FROM messages WHERE id=c.read_id AND chat_jid=?1)))
            ORDER BY m.ts DESC,m.rowid DESC LIMIT ?2)"
    )?.execute(params![jid, count])?;
    Ok(())
}

impl LocalStore {
    pub fn open(path: &Path) -> Result<Self> {
        let _timer = crate::profile::Timer::new("sqlite_open");
        let conn = Connection::open(path)?;
        // Cap SQLite page cache at 2 MiB, disable mmap, and keep temp tables on disk to keep RSS minimal.
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA cache_size = -2000;
             PRAGMA mmap_size = 0;
             PRAGMA temp_store = FILE;",
        )?;
        const SCHEMA_VERSION: i64 = 9;
        let cur_ver: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if cur_ver >= 6 {
            if cur_ver <= SCHEMA_VERSION
                && !conn.query_row(
                    "SELECT EXISTS(SELECT 1 FROM app_settings WHERE key='timeline_index_v1')",
                    [],
                    |row| row.get::<_, bool>(0),
                )?
            {
                let tx = conn.unchecked_transaction()?;
                ensure_power_tables(&tx)?;
                prepare_timeline(&tx, path)?;
                tx.commit()?;
            }
            if cur_ver < SCHEMA_VERSION {
                let tx = conn.unchecked_transaction()?;
                if cur_ver < 7 {
                    install_reads(&tx)?;
                }
                install_status_fields(&tx)?;
                tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
                tx.commit()?;
            }
            return Ok(Self { conn });
        }
        let migration = conn.unchecked_transaction()?;
        migration.execute_batch(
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
            CREATE TABLE IF NOT EXISTS chat_assignments (
                chat_jid TEXT PRIMARY KEY,
                agent_id TEXT NOT NULL,
                agent_name TEXT NOT NULL DEFAULT '',
                opened INTEGER NOT NULL DEFAULT 0
            );
            CREATE TABLE IF NOT EXISTS crm_customers (
                jid TEXT PRIMARY KEY,
                name TEXT NOT NULL DEFAULT '',
                phone TEXT NOT NULL DEFAULT '',
                email TEXT NOT NULL DEFAULT '',
                notes TEXT NOT NULL DEFAULT '',
                outcome_status TEXT NOT NULL DEFAULT '',
                custom_fields_json TEXT NOT NULL DEFAULT '[]'
            );
            CREATE TABLE IF NOT EXISTS broadcast_campaigns (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                message TEXT NOT NULL,
                recipient_count INTEGER NOT NULL DEFAULT 0,
                delivered_count INTEGER NOT NULL DEFAULT 0,
                ts INTEGER NOT NULL DEFAULT 0
            );
            CREATE TABLE IF NOT EXISTS sharable_events (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                description TEXT NOT NULL DEFAULT '',
                location TEXT NOT NULL DEFAULT '',
                start_ts INTEGER NOT NULL DEFAULT 0,
                invite_url TEXT,
                guest_count INTEGER NOT NULL DEFAULT 0
            );
            CREATE INDEX IF NOT EXISTS idx_contact_dir_phone ON contact_directory(phone_digits);",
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
        if cur_ver < 4 {
            for sql in migrations {
                let _ = migration.execute(sql, []);
            }
        }
        // v4 shipped without these fields. Only advance the version after every ALTER succeeds.
        for (table, column, definition) in [
            ("chats", "last_sender", "TEXT NOT NULL DEFAULT ''"),
            ("channels", "last_preview", "TEXT NOT NULL DEFAULT ''"),
            ("channels", "last_ts", "INTEGER NOT NULL DEFAULT 0"),
            ("channels", "unread_count", "INTEGER NOT NULL DEFAULT 0"),
            ("contact_directory", "username", "TEXT NOT NULL DEFAULT ''"),
        ] {
            if !migration.column_exists(None, table, column)? {
                migration.execute(
                    &format!("ALTER TABLE {table} ADD COLUMN {column} {definition}"),
                    [],
                )?;
            }
        }
        // FTS5's unindexed msg_id requires a full scan per history item. Keep the
        // index keyed by the message rowid instead, including edits and deletes.
        ensure_power_tables(&migration)?;
        prepare_timeline(&migration, path)?;
        migration.execute_batch(
            "DELETE FROM messages_fts;
             INSERT INTO messages_fts(rowid, msg_id, chat_jid, sender, body, transcript, ts)
             SELECT m.rowid, m.id, m.chat_jid, m.sender, m.body, COALESCE(t.transcript, ''), m.ts
             FROM messages m LEFT JOIN message_transcripts t ON t.message_id = m.id
             WHERE m.deleted = 0;
             CREATE TRIGGER IF NOT EXISTS messages_index_insert AFTER INSERT ON messages
             WHEN new.deleted = 0 BEGIN
                 INSERT OR REPLACE INTO messages_fts(rowid, msg_id, chat_jid, sender, body, transcript, ts)
                 VALUES (new.rowid, new.id, new.chat_jid, new.sender, new.body, '', new.ts);
             END;
             CREATE TRIGGER IF NOT EXISTS messages_index_update
             AFTER UPDATE OF id, chat_jid, sender, body, ts, deleted ON messages
             WHEN old.id != new.id OR old.chat_jid != new.chat_jid OR old.sender != new.sender
               OR old.body != new.body OR old.ts != new.ts OR old.deleted != new.deleted BEGIN
                 DELETE FROM messages_fts WHERE rowid = old.rowid;
                 INSERT INTO messages_fts(rowid, msg_id, chat_jid, sender, body, transcript, ts)
                 SELECT new.rowid, new.id, new.chat_jid, new.sender, new.body,
                        COALESCE((SELECT transcript FROM message_transcripts WHERE message_id = new.id), ''), new.ts
                 WHERE new.deleted = 0;
             END;
             CREATE TRIGGER IF NOT EXISTS messages_index_delete AFTER DELETE ON messages BEGIN
                 DELETE FROM messages_fts WHERE rowid = old.rowid;
             END;",
        )?;
        install_reads(&migration)?;
        install_status_fields(&migration)?;
        migration.pragma_update(None, "user_version", SCHEMA_VERSION)?;
        migration.commit()?;
        Ok(Self { conn })
    }

    pub fn write_batch(&self, write: impl FnOnce() -> Result<()>) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        write()?;
        tx.commit()
    }

    pub fn list_chats(&self) -> Result<Vec<ChatRow>> {
        self.chat_page(0, 500)
    }

    pub fn chat_page(&self, offset: usize, limit: usize) -> Result<Vec<ChatRow>> {
        let _timer = crate::profile::Timer::new("chat_page");
        self.chat_rows(None, offset, limit)
    }

    pub fn unread_total(&self) -> Result<i64> {
        self.conn.prepare_cached(
            "SELECT COALESCE(SUM(MAX(unread,manual_unread)),0) FROM chats
             WHERE archived=0 AND (unread>0 OR manual_unread>0)
             AND jid NOT LIKE '%@newsletter' AND jid!='status@broadcast'"
        )?.query_row([], |row| row.get(0))
    }

    pub fn chat_row(&self, jid: &Jid) -> Result<Option<ChatRow>> {
        Ok(self.chat_rows(Some(jid), 0, 1)?.pop())
    }

    fn chat_rows(&self, jid: Option<&Jid>, offset: usize, limit: usize) -> Result<Vec<ChatRow>> {
        const SELECT: &str =
            "SELECT jid, name, MAX(unread,manual_unread), last_preview, last_ts, pinned, archived, muted_until,
                    favorite, last_from_me, last_status, locked, theme_id, disappearing_secs,
                    COALESCE(last_sender, '')
             FROM chats ";
        let filter = if jid.is_some() {
            "WHERE jid = ?3 AND"
        } else {
            "WHERE"
        };
        let mut stmt = self.conn.prepare_cached(&format!(
            "{SELECT}{filter} jid NOT LIKE '%@newsletter' AND jid != 'status@broadcast'
             ORDER BY pinned DESC, last_ts DESC, jid LIMIT ?1 OFFSET ?2"
        ))?;
        let (limit, offset) = (limit as i64, offset as i64);
        let key = jid.map(Jid::as_str);
        let args: &[&dyn rusqlite::ToSql] = if key.is_some() {
            &[&limit, &offset, &key]
        } else {
            &[&limit, &offset]
        };
        let rows = stmt.query_map(args, |row| {
            Ok(ChatRow {
                jid: Jid::new(row.get::<_, String>(0)?),
                name: row.get(1)?,
                unread: row.get(2)?,
                last_preview: row.get(3)?,
                last_sender: row.get::<_, String>(14).unwrap_or_default(),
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
        let _timer = crate::profile::Timer::new("message_page");
        self.message_page(chat_jid, None, limit)
    }

    /// Run off the UI thread. Seek on the immutable row id, so saving a downloaded
    /// file between pages cannot skip the next attachment as OFFSET would.
    pub fn media_sync_page(
        path: &Path,
        before: i64,
        policy: crate::types::AutoDownloadConfig,
    ) -> Result<(Vec<MessageRow>, Option<i64>)> {
        let db = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let mut stmt = db.prepare(
            "SELECT id,chat_jid,sender,from_me,body,ts,media_kind,media_path,thumb_path,media_name,
                    media_mime,media_size,media_width,media_height,starred,status,reply_to_id,
                    reply_to_sender,reply_to_preview,reactions_json,edited,deleted,forwarded,rich_json,rowid
             FROM messages WHERE rowid < ?1 AND deleted=0 AND media_kind!=''
                AND media_size BETWEEN 0 AND ?2
                AND EXISTS (SELECT 1 FROM chats WHERE jid=messages.chat_jid AND locked=0)
                AND CASE WHEN json_valid(rich_json) THEN json_type(rich_json,'$.download_meta')='object'
                    AND NOT (COALESCE(json_extract(rich_json,'$.view_once'),0)
                          OR COALESCE(json_extract(rich_json,'$.view_once_opened'),0)
                          OR COALESCE(json_extract(rich_json,'$.view_once_unavailable'),0))
                    ELSE 0 END
             ORDER BY rowid DESC LIMIT 32",
        )?;
        let mut rows = stmt.query(params![before, crate::runtime::AUTO_MEDIA_LIMIT as i64])?;
        let mut result = Vec::new();
        let mut next = None;
        let mut count = 0;
        while let Some(row) = rows.next()? {
            count += 1;
            next = Some(row.get(24)?);
            let Some(kind) = MediaKind::parse(&row.get::<_, String>(6)?) else { continue };
            if !policy.allows(kind) || row.get::<_, Option<String>>(7)?
                .is_some_and(|p| std::fs::metadata(p).is_ok_and(|f| f.is_file() && f.len() > 0))
            {
                continue;
            }
            let item = row_to_message(row)?;
            if item.rich.download_meta.as_ref().is_some_and(|meta| {
                meta.media_key.len() == 32 && meta.file_length <= crate::runtime::AUTO_MEDIA_LIMIT
            }) {
                result.push(item);
            }
        }
        Ok((result, next.filter(|_| count == 32)))
    }

    pub fn media_still_available(&self, chat: &Jid, id: &MessageId) -> Result<bool> {
        self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM messages m JOIN chats c ON c.jid=m.chat_jid
             WHERE m.chat_jid=?1 AND m.id=?2 AND m.deleted=0 AND c.locked=0
             AND NOT COALESCE(json_extract(m.rich_json,'$.view_once'),0)
             AND NOT COALESCE(json_extract(m.rich_json,'$.view_once_opened'),0))",
            params![chat.as_str(), id.as_str()], |r| r.get(0),
        )
    }

    pub fn load_messages_before(
        &self,
        chat_jid: &Jid,
        before: &MessageRow,
        limit: usize,
    ) -> Result<Vec<MessageRow>> {
        if before.chat_jid != *chat_jid {
            return Err(rusqlite::Error::InvalidQuery);
        }
        self.message_page(chat_jid, Some(before), limit)
    }

    const MESSAGE_SELECT: &str = "SELECT id, chat_jid, sender, from_me, body, ts,
                    media_kind, media_path, thumb_path, media_name, media_mime,
                    media_size, media_width, media_height, starred, status,
                    reply_to_id, reply_to_sender, reply_to_preview,
                    reactions_json, edited, deleted, forwarded, rich_json
              FROM messages WHERE chat_jid = ?1";

    // Seek by (timestamp,rowid), not timestamp alone: a history batch often
    // contains many messages in the same second.
    pub fn forward_page(
        &self, chat: &Jid, after: Option<&MessageId>, limit: usize,
    ) -> Result<(Vec<MessageRow>, bool)> {
        let cursor = if after.is_some() {
            "> (SELECT ts,rowid FROM messages WHERE chat_jid=?1 AND id=?3)"
        } else {
            ">= (SELECT ts,rowid FROM messages WHERE chat_jid=?1 AND local_unread=1
                 ORDER BY ts,rowid LIMIT 1)"
        };
        let mut stmt = self.conn.prepare_cached(&format!(
            "{} AND (ts,rowid) {cursor} ORDER BY ts,rowid LIMIT ?2", Self::MESSAGE_SELECT
        ))?;
        let count = limit.saturating_add(1) as i64;
        let mut rows = if let Some(id) = after {
            stmt.query_map(params![chat.as_str(),count,id.as_str()], row_to_message)?
        } else {
            stmt.query_map(params![chat.as_str(),count], row_to_message)?
        }.collect::<Result<Vec<_>>>()?;
        let more = rows.len() > limit;
        rows.truncate(limit);
        Ok((rows, more))
    }

    fn message_page(
        &self,
        chat_jid: &Jid,
        before: Option<&MessageRow>,
        limit: usize,
    ) -> Result<Vec<MessageRow>> {
        let select = Self::MESSAGE_SELECT;
        let cursor = if before.is_some() {
            "AND (ts, rowid) < (?3, (SELECT rowid FROM messages WHERE id=?4 AND chat_jid=?1))"
        } else {
            ""
        };
        let mut stmt = self.conn.prepare_cached(&format!(
            "{select} {cursor} ORDER BY ts DESC, rowid DESC LIMIT ?2"
        ))?;
        let rows = if let Some(m) = before {
            stmt.query_map(
                params![chat_jid.as_str(), limit as i64, m.ts, m.id.as_str()],
                row_to_message,
            )?
        } else {
            stmt.query_map(params![chat_jid.as_str(), limit as i64], row_to_message)?
        };
        let mut page = rows.collect::<Result<Vec<_>>>()?;
        page.reverse();
        Ok(page)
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

    pub fn insert_live(&self, row: &MessageRow, unread: bool) -> Result<bool> {
        if row.chat_jid.as_str().ends_with("@newsletter")
            || row.chat_jid.as_str() == "status@broadcast"
        {
            return Ok(false);
        }
        let tx = self.conn.unchecked_transaction()?;
        if tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM messages WHERE id=?1)",
            [row.id.as_str()],
            |r| r.get::<_, bool>(0),
        )? {
            if row.media.is_some() {
                // A late attachment descriptor must not change unread counts,
                // bring an old chat to the top or replace its latest preview.
                self.persist_message_data(row)?;
                tx.commit()?;
            }
            return Ok(false);
        }
        self.persist_message(row, unread)?;
        tx.commit()?;
        Ok(true)
    }

    pub fn insert_message(&self, msg: &MessageRow, increment_unread: bool) -> Result<()> {
        if msg.chat_jid.as_str().ends_with("@newsletter")
            || msg.chat_jid.as_str() == "status@broadcast"
        {
            return Ok(());
        }
        if self.conn.is_autocommit() {
            return self.write_batch(|| self.insert_message(msg, increment_unread));
        }
        let unread = increment_unread
            && matches!(msg.direction, MessageDirection::Incoming)
            && !self.conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM messages WHERE id=?1)",
                [msg.id.as_str()],
                |r| r.get::<_, bool>(0),
            )?;
        self.persist_message(msg, unread)
    }
    fn persist_message(&self, msg: &MessageRow, unread: bool) -> Result<()> {
        let unread_delta = i64::from(unread);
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
        let from_me_flag = msg.direction.as_i64();
        let status_val = msg.status.as_i64();
        let last_sender_val = if matches!(msg.direction, MessageDirection::Outgoing) {
            "You".to_string()
        } else {
            msg.sender.clone()
        };
        self.conn.prepare_cached(
            "INSERT INTO chats (jid, name, unread, last_preview, last_ts, last_from_me, last_status, last_sender)
             VALUES (?1, ?2, ?5, ?3, ?4, ?6, ?7, ?8)
             ON CONFLICT(jid) DO UPDATE SET
                 unread = chats.unread + ?5,
                 last_preview = CASE
                     WHEN excluded.last_ts >= chats.last_ts THEN excluded.last_preview
                     ELSE chats.last_preview
                 END,
                 last_sender = CASE
                     WHEN excluded.last_ts >= chats.last_ts THEN excluded.last_sender
                     ELSE chats.last_sender
                 END,
                 last_from_me = CASE
                     WHEN excluded.last_ts >= chats.last_ts THEN excluded.last_from_me
                     ELSE chats.last_from_me
                 END,
                 last_status = CASE
                     WHEN excluded.last_ts >= chats.last_ts THEN excluded.last_status
                     ELSE chats.last_status
                 END,
                 last_ts = MAX(chats.last_ts, excluded.last_ts)")?.execute(
            params![
                msg.chat_jid.as_str(),
                if msg.chat_jid.as_str().ends_with("@g.us") { "" } else { &msg.sender },
                chat_preview,
                msg.ts,
                unread_delta,
                from_me_flag,
                status_val,
                last_sender_val
            ],
        )?;
        self.persist_message_data(msg)?;
        if unread {
            self.conn.prepare_cached("UPDATE messages SET local_unread=1 WHERE id=?1 AND from_me=0")?
                .execute([msg.id.as_str()])?;
        }
        Ok(())
    }

    fn persist_message_data(&self, msg: &MessageRow) -> Result<()> {
        let from_me_flag = msg.direction.as_i64();
        let status_val = msg.status.as_i64();
        let (kind, local_path, thumb_path, file_name, mime_type, file_size, width, height) =
            match &msg.media {
                Some(att) => (
                    att.kind.as_str(),
                    att.local_path
                        .as_ref()
                        .map(|p| p.to_string_lossy().to_string()),
                    att.thumb_path
                        .as_ref()
                        .map(|p| p.to_string_lossy().to_string()),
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
        self.conn.prepare_cached(
            "INSERT INTO messages (
                 id, chat_jid, sender, from_me, body, ts,
                 media_kind, media_path, thumb_path, media_name, media_mime,
                 media_size, media_width, media_height, starred, status,
                 reply_to_id, reply_to_sender, reply_to_preview,
                 reactions_json, edited, deleted, forwarded, rich_json
             )
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24)
             ON CONFLICT(id) DO UPDATE SET
                ts = CASE
                    WHEN excluded.ts > 0 AND (messages.ts <= 0 OR excluded.ts < messages.ts)
                    THEN excluded.ts
                    ELSE messages.ts
                END,
                 sender = CASE
                     WHEN excluded.sender != ''
                          AND excluded.sender != 'Group member'
                          AND (messages.sender = ''
                               OR messages.sender = 'Group member'
                              OR messages.sender LIKE '%@lid'
                               OR messages.sender = (SELECT name FROM chats WHERE jid = messages.chat_jid LIMIT 1))
                     THEN excluded.sender
                     ELSE messages.sender
                 END,
                 media_kind = COALESCE(NULLIF(messages.media_kind, ''), excluded.media_kind),
                 media_path = COALESCE(NULLIF(messages.media_path, ''), excluded.media_path),
                 thumb_path = COALESCE(NULLIF(messages.thumb_path, ''), excluded.thumb_path),
                 media_mime = COALESCE(NULLIF(messages.media_mime, ''), excluded.media_mime),
                 media_size = COALESCE(NULLIF(messages.media_size, 0), excluded.media_size),
                 media_width = COALESCE(NULLIF(messages.media_width, 0), excluded.media_width),
                 media_height = COALESCE(NULLIF(messages.media_height, 0), excluded.media_height),
                 media_name = CASE WHEN excluded.media_name IS NOT NULL AND (
                     trim(COALESCE(messages.media_name, '')) IN ('', '...', '…', 'Document')
                     OR (excluded.media_kind='document' AND json_extract(excluded.rich_json,'$.original_document_name')=1
                         AND COALESCE(json_extract(messages.rich_json,'$.original_document_name'),0)=0))
                     THEN excluded.media_name ELSE messages.media_name END,
                 rich_json = CASE WHEN excluded.media_kind='' THEN messages.rich_json
                    ELSE json_patch(COALESCE(messages.rich_json, '{}'), json_patch(
                     CASE WHEN json_type(excluded.rich_json, '$.download_meta')='object'
                        THEN json_object('download_meta', json_extract(excluded.rich_json, '$.download_meta')) ELSE '{}' END,
                     CASE WHEN excluded.media_kind='document' THEN json_object(
                         'original_document_name', json(CASE WHEN json_extract(excluded.rich_json,'$.original_document_name') OR
                               json_extract(messages.rich_json,'$.original_document_name') THEN 'true' ELSE 'false' END),
                         'doc_page_count', MAX(COALESCE(json_extract(messages.rich_json,'$.doc_page_count'),0),
                             COALESCE(json_extract(excluded.rich_json,'$.doc_page_count'),0))) ELSE '{}' END)) END
                 WHERE messages.chat_jid=excluded.chat_jid AND messages.deleted=0
                   AND CASE WHEN json_valid(messages.rich_json) THEN
                      NOT COALESCE(json_extract(messages.rich_json,'$.view_once_opened'),0)
                      AND COALESCE(json_extract(messages.rich_json,'$.view_once'),0)
                          = COALESCE(json_extract(excluded.rich_json,'$.view_once'),0)
                      ELSE 0 END")?.execute(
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
        self.write_batch(|| {
            // An outgoing echo can reach the store before the send acknowledgement.
            // Only collapse a pending local row when both rows belong to the same chat.
            if old_id != new_id {
                self.conn.execute(
                    "DELETE FROM messages WHERE id=?1 AND status=0 AND from_me=1
                     AND chat_jid=(SELECT chat_jid FROM messages WHERE id=?2 AND from_me=1)",
                    params![old_id.as_str(), new_id.as_str()],
                )?;
                self.conn.execute(
                    "UPDATE messages SET id=?2 WHERE id=?1 AND from_me=1",
                    params![old_id.as_str(), new_id.as_str()],
                )?;
            }
            self.update_message_status(new_id, status.max(MessageStatus::Sent))
        })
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
               AND last_from_me = 1
               AND ?1=(SELECT id FROM messages WHERE chat_jid=chats.jid
                       ORDER BY ts DESC,rowid DESC LIMIT 1)",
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

    pub fn is_outgoing_message(&self, chat: &Jid, id: &MessageId) -> Result<bool> {
        self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM messages WHERE chat_jid=?1 AND id=?2 AND from_me=1 AND deleted=0)",
            params![chat.as_str(), id.as_str()], |row| row.get(0),
        )
    }

    pub fn upsert_reaction(
        &self,
        chat: &Jid,
        msg_id: &MessageId,
        sender_jid: &str,
        emoji: &str,
    ) -> Result<Vec<MessageReaction>> {
        let mut list = self.message_reactions(chat, msg_id)?;
        MessageReaction::set(&mut list, sender_jid, emoji);
        let updated = serde_json::to_string(&list).unwrap_or_else(|_| "[]".to_string());
        self.conn.execute(
            "UPDATE messages SET reactions_json = ?2 WHERE id = ?1 AND chat_jid=?3 AND deleted=0",
            params![msg_id.as_str(), updated, chat.as_str()],
        )?;
        Ok(list)
    }

    pub fn message_reactions(&self, chat: &Jid, id: &MessageId) -> Result<Vec<MessageReaction>> {
        self.conn.query_row(
            "SELECT reactions_json FROM messages WHERE id=?1 AND chat_jid=?2 AND deleted=0",
            params![id.as_str(), chat.as_str()],
            |r| Ok(serde_json::from_str(&r.get::<_, String>(0)?).unwrap_or_default()),
        )
    }

    pub fn update_message_media(
        &self,
        chat: &Jid,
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
             WHERE id = ?1 AND chat_jid = ?6 AND deleted=0
               AND CASE WHEN json_valid(rich_json) THEN
                    NOT COALESCE(json_extract(rich_json, '$.view_once_opened'),0) ELSE 0 END",
            params![
                msg_id.as_str(),
                local_path.to_string_lossy().to_string(),
                thumb_path.map(|p| p.to_string_lossy().to_string()),
                width.map(i64::from),
                height.map(i64::from),
                chat.as_str(),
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

    pub fn gallery_page(path: &Path, jid: &Jid, kind: &str, page: usize) -> Result<(Vec<MessageRow>, bool)> {
        let _timer = crate::profile::Timer::new("sqlite_gallery");
        let db = Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        Self::query_gallery(&db, jid, kind, page)
    }

    fn query_gallery(db: &Connection, jid: &Jid, kind: &str, page: usize) -> Result<(Vec<MessageRow>, bool)> {
        let mut query = db.prepare(
            "SELECT id,chat_jid,sender,from_me,body,ts,media_kind,media_path,thumb_path,media_name,
                    media_mime,media_size,media_width,media_height,starred,status,reply_to_id,
                    reply_to_sender,reply_to_preview,reactions_json,edited,deleted,forwarded,rich_json
             FROM messages WHERE chat_jid=?1 AND deleted=0
               AND CASE WHEN json_valid(rich_json) THEN
                    NOT (COALESCE(json_extract(rich_json,'$.view_once'),0) OR
                         COALESCE(json_extract(rich_json,'$.view_once_opened'),0) OR
                         COALESCE(json_extract(rich_json,'$.view_once_unavailable'),0)) ELSE 0 END
               AND CASE ?2 WHEN 'media' THEN media_kind IN ('image','video','gif')
                    WHEN 'docs' THEN media_kind='document'
                    ELSE body LIKE '%http://%' OR body LIKE '%https://%' END
             ORDER BY ts DESC,rowid DESC LIMIT 49 OFFSET ?3"
        )?;
        let mut rows = query.query_map(params![jid.as_str(),kind,page.saturating_mul(48) as i64], row_to_message)?
            .collect::<Result<Vec<_>>>()?;
        let more = rows.len() > 48;
        rows.truncate(48);
        Ok((rows, more))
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

    pub fn sync_history_timer(&self, jid: &Jid, secs: u32, snapshot_ts: i64) -> Result<()> {
        self.conn.execute(
            "UPDATE chats SET disappearing_secs=?2 WHERE jid=?1 AND NOT EXISTS (
                SELECT 1 FROM messages WHERE chat_jid=?1 AND id GLOB 'rw-setting:timer:*' AND ts>=?3
            )",
            params![jid.as_str(), secs, snapshot_ts],
        )?;
        Ok(())
    }

    /// The command acknowledgement and linked-device notification may arrive in either order.
    /// Keep a single local timeline row, never a message to upload or acknowledge as read.
    pub fn record_setting(
        &self,
        jid: &Jid,
        setting: &crate::chat_settings::ChatSetting,
        actor: &str,
        ts: i64,
        event_id: &str,
    ) -> Result<Option<MessageRow>> {
        use crate::chat_settings::ChatSetting;
        use sha2::{Digest, Sha256};

        let tx = self.conn.unchecked_transaction()?;
        let key = setting.key();
        let prefix = format!("rw-setting:{key}:");
        let fingerprint = Sha256::digest(format!("{setting:?}").as_bytes());
        let digest: String = fingerprint[..12]
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let value = format!("{prefix}{digest}:");
        let id = format!("{value}{jid}:{event_id}");
        let last = self
            .conn
            .query_row(
                "SELECT id, ts FROM messages WHERE chat_jid=?1 AND id GLOB ?2
             ORDER BY ts DESC, rowid DESC LIMIT 1",
                params![jid.as_str(), format!("{prefix}*")],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)),
            )
            .optional()?;
        if last.is_some_and(|(last_id, last_ts)| {
            // Two new icons can have identical text but different server picture IDs.
            let distinct_icons = event_id.starts_with("icon-") && last_id.contains(":icon-");
            last_ts > ts
                || (!distinct_icons && last_id.starts_with(&value) && ts.abs_diff(last_ts) <= 30)
        }) || self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM messages WHERE id=?1)",
            [&id],
            |r| r.get::<_, bool>(0),
        )? {
            return Ok(None);
        }
        let previous = self.chat_row(jid)?.map_or(0, |row| row.disappearing_secs);
        let row = MessageRow {
            id: MessageId::new(id),
            chat_jid: jid.clone(),
            sender: String::new(),
            direction: MessageDirection::Incoming,
            status: MessageStatus::Read,
            body: setting.notice(actor, previous),
            ts,
            media: None,
            starred: false,
            reply_to: None,
            reactions: Vec::new(),
            edited: false,
            deleted: false,
            forwarded: false,
            rich: RichMessagePayload {
                setting_notice: Some(key.to_owned()),
                ..Default::default()
            },
        };
        self.persist_message(&row, false)?;
        match setting {
            ChatSetting::Timer(secs) => self.set_chat_disappearing(jid, *secs)?,
            ChatSetting::Subject(title) => self.update_chat_title(jid.as_str(), title)?,
            _ => {}
        }
        tx.commit()?;
        Ok(Some(row))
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
            "DELETE FROM status_updates WHERE ts <= ?1",
            params![cutoff],
        )?;
        Ok(())
    }

    pub fn delete_status_update(&self, id: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM status_updates WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn mark_status_viewed(&self, id: &str) -> Result<()> {
        self.conn.execute("UPDATE status_updates SET viewed=1 WHERE id=?1", [id])?;
        Ok(())
    }

    pub fn set_status_liked(&self, id: &str, liked: bool) -> Result<()> {
        self.conn.execute(
            "UPDATE status_updates SET liked=?2 WHERE id=?1",
            params![id, liked],
        )?;
        Ok(())
    }

    pub fn liked_status_ids(&self) -> Result<std::collections::HashSet<String>> {
        self.conn
            .prepare("SELECT id FROM status_updates WHERE liked=1")?
            .query_map([], |row| row.get(0))?
            .collect()
    }

    pub fn viewed_status_ids(&self) -> Result<std::collections::HashSet<String>> {
        self.conn
            .prepare("SELECT id FROM status_updates WHERE viewed=1")?
            .query_map([], |row| row.get(0))?
            .collect()
    }

    pub fn save_published_status(
        &self,
        item: &StatusUpdateItem,
        recipients: &[String],
    ) -> Result<()> {
        let data = serde_json::to_string(recipients)
            .map_err(|err| rusqlite::Error::ToSqlConversionFailure(Box::new(err)))?;
        self.write_batch(|| {
            self.insert_status_update(item)?;
            self.conn.execute("UPDATE status_updates SET recipients=?1,viewed=1 WHERE id=?2",
                params![data, item.id])?;
            Ok(())
        })
    }

    pub fn status_recipients(&self, id: &str) -> Option<Vec<String>> {
        let raw: String = self.conn.query_row(
            "SELECT recipients FROM status_updates WHERE id=?1", [id], |r| r.get(0),
        ).ok()?;
        serde_json::from_str(&raw).ok()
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
            "UPDATE chats SET manual_unread = (?2 > 0) WHERE jid = ?1",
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

    pub fn set_pinned_message(
        &self,
        chat_jid: &Jid,
        msg_id: &MessageId,
        preview: &str,
    ) -> Result<()> {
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
            if let Ok(rows) =
                stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
            {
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
        self.conn
            .execute("DELETE FROM chat_labels WHERE label_id = ?1", params![id])?;
        self.conn
            .execute("DELETE FROM labels WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn list_chat_labels(&self) -> HashMap<String, Vec<String>> {
        let mut map: HashMap<String, Vec<String>> = HashMap::new();
        if let Ok(mut stmt) = self
            .conn
            .prepare("SELECT chat_jid, label_id FROM chat_labels")
        {
            if let Ok(rows) =
                stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
            {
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
                 peer_jid = CASE WHEN excluded.peer_jid != '' THEN excluded.peer_jid ELSE call_logs.peer_jid END,
                 peer_name = CASE WHEN excluded.peer_name != '' THEN excluded.peer_name ELSE call_logs.peer_name END,
                 is_video = excluded.is_video,
                 from_me = excluded.from_me,
                 missed = excluded.missed,
                 ts = CASE WHEN excluded.ts > 0 THEN excluded.ts ELSE call_logs.ts END,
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
                a.local_path
                    .as_ref()
                    .map(|p| p.to_string_lossy().to_string()),
                a.thumb_path
                    .as_ref()
                    .map(|p| p.to_string_lossy().to_string()),
            ),
            None => ("", None, None),
        };
        self.conn.execute(
            "INSERT INTO status_updates (id, sender_jid, sender_name, body, ts, media_kind, media_path, thumb_path, background_argb, media_mime)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT(id) DO UPDATE SET
                sender_name=excluded.sender_name, body=excluded.body, ts=excluded.ts,
                media_kind=excluded.media_kind,
                media_path=COALESCE(excluded.media_path,status_updates.media_path),
                thumb_path=COALESCE(excluded.thumb_path,status_updates.thumb_path),
                background_argb=COALESCE(excluded.background_argb,status_updates.background_argb),
                media_mime=COALESCE(excluded.media_mime,status_updates.media_mime)",
            params![
                item.id,
                item.sender_jid,
                item.sender_name,
                item.body,
                item.ts,
                kind,
                path,
                thumb,
                item.background_argb,
                item.media.as_ref().and_then(|m| m.mime_type.as_deref())
            ],
        )?;
        Ok(())
    }

    pub fn list_status_updates(&self) -> Vec<StatusUpdateItem> {
        let mut out = Vec::new();
        if let Ok(mut stmt) = self.conn.prepare(
            "SELECT id, sender_jid, sender_name, body, ts, media_kind, media_path, thumb_path, background_argb, media_mime
             FROM status_updates ORDER BY ts DESC, rowid DESC",
        ) {
            if let Ok(rows) = stmt.query_map([], |r| {
                let mk: String = r.get(5)?;
                let media = MediaKind::parse(&mk).map(|kind| MediaAttachment {
                    kind,
                    local_path: r
                        .get::<_, Option<String>>(6)
                        .ok()
                        .flatten()
                        .map(PathBuf::from),
                    thumb_path: r
                        .get::<_, Option<String>>(7)
                        .ok()
                        .flatten()
                        .map(PathBuf::from),
                    file_name: None,
                    mime_type: r.get(9).ok().flatten(),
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
                    background_argb: r.get(8)?,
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
                "INSERT INTO channels (jid, name, description, subscribers, muted, verified, invite_code, is_admin, last_preview, last_ts, unread_count)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
                 ON CONFLICT(jid) DO UPDATE SET
                     name = CASE WHEN excluded.name != '' THEN excluded.name ELSE channels.name END,
                     description = CASE WHEN excluded.description != '' THEN excluded.description ELSE channels.description END,
                     subscribers = MAX(channels.subscribers, excluded.subscribers),
                     muted = excluded.muted,
                     verified = MAX(channels.verified, excluded.verified),
                     invite_code = COALESCE(excluded.invite_code, channels.invite_code),
                     is_admin = excluded.is_admin,
                     last_preview = CASE WHEN excluded.last_preview != '' AND excluded.last_ts >= channels.last_ts THEN excluded.last_preview ELSE channels.last_preview END,
                     last_ts = MAX(channels.last_ts, excluded.last_ts),
                     unread_count = CASE WHEN excluded.unread_count > 0 THEN excluded.unread_count ELSE channels.unread_count END",
                params![
                    ch.jid,
                    ch.name,
                    ch.description,
                    ch.subscribers as i64,
                    if ch.muted { 1i64 } else { 0i64 },
                    if ch.verified { 1i64 } else { 0i64 },
                    ch.invite_code,
                    if ch.is_admin { 1i64 } else { 0i64 },
                    ch.last_preview,
                    ch.last_ts,
                    ch.unread_count as i64,
                ],
            )?;
        }
        Ok(())
    }

    pub fn mark_channel_read(&self, jid: &str) -> Result<()> {
        self.conn
            .execute("UPDATE channels SET unread_count=0 WHERE jid=?1", [jid])?;
        Ok(())
    }
    pub fn list_channels(&self) -> Vec<ChannelItem> {
        let mut out = Vec::new();
        if let Ok(mut stmt) = self.conn.prepare(
            "SELECT jid, name, description, subscribers, muted, verified, invite_code, is_admin,
                    COALESCE(last_preview, ''), COALESCE(last_ts, 0), COALESCE(unread_count, 0)
             FROM channels ORDER BY last_ts DESC, name ASC LIMIT 120",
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
                    last_preview: r.get::<_, String>(8).unwrap_or_default(),
                    last_ts: r.get::<_, i64>(9).unwrap_or(0),
                    unread_count: r.get::<_, i64>(10).unwrap_or(0).max(0) as u64,
                })
            }) {
                out.extend(rows.flatten());
            }
        }
        out
    }

    pub fn delete_channel(&self, jid: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM channels WHERE jid = ?1", params![jid])?;
        Ok(())
    }

    pub fn insert_scheduled_message(&self, item: &ScheduledMessage) -> Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO scheduled_messages (id, chat_jid, body, send_at, reveal_key_id)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                item.id,
                item.chat_jid,
                item.body,
                item.send_at,
                item.reveal_key_id
            ],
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

    pub fn upsert_contact_alias(
        &self,
        key: &str,
        phone_digits: &str,
        display_name: &str,
    ) -> Result<()> {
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
    pub fn upsert_saved_contact(
        &self,
        key: &str,
        phone_digits: &str,
        saved_name: &str,
    ) -> Result<()> {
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
            if let Ok(rows) =
                stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
            {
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
            if let Ok(rows) =
                stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
            {
                for pair in rows.flatten() {
                    map.insert(pair.0, pair.1);
                }
            }
        }
        let mut s = AppSettings::default();
        let get_bool = |k: &str, default: bool| -> bool {
            map.get(k)
                .map(|v| v == "1" || v == "true")
                .unwrap_or(default)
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
        if let Some(v) = map.get("away_schedule_json") {
            if let Ok(parsed) = serde_json::from_str::<AutoReplySchedule>(v) {
                s.away_schedule = parsed;
            }
        }
        if let Some(v) = map.get("away_audience_json") {
            if let Ok(parsed) = serde_json::from_str::<AutoReplyAudience>(v) {
                s.away_audience = parsed;
            }
        }
        if let Some(v) = map.get("away_audience_jids_json") {
            if let Ok(parsed) = serde_json::from_str::<Vec<String>>(v) {
                s.away_audience_jids = parsed;
            }
        }
        s.greeting_message_enabled =
            get_bool("greeting_message_enabled", s.greeting_message_enabled);
        if let Some(v) = map.get("greeting_message_text") {
            s.greeting_message_text = v.clone();
        }
        if let Some(v) = map.get("greeting_audience_json") {
            if let Ok(parsed) = serde_json::from_str::<AutoReplyAudience>(v) {
                s.greeting_audience = parsed;
            }
        }
        if let Some(v) = map.get("greeting_audience_jids_json") {
            if let Ok(parsed) = serde_json::from_str::<Vec<String>>(v) {
                s.greeting_audience_jids = parsed;
            }
        }
        if let Some(v) = map.get("whisper_cli_path") {
            s.whisper_cli_path = v.clone();
        }
        if let Some(v) = map.get("anti_revoke_enabled") {
            s.anti_revoke_enabled = v == "1" || v.eq_ignore_ascii_case("true");
        }
        if let Some(v) = map.get("fts5_super_search_enabled") {
            s.fts5_super_search_enabled = v == "1" || v.eq_ignore_ascii_case("true");
        }
        if let Some(v) = map.get("auto_transcribe_voice_notes") {
            s.auto_transcribe_voice_notes = v == "1" || v.eq_ignore_ascii_case("true");
        }
        if let Some(v) = map.get("split_pane_enabled") {
            s.split_pane_enabled = v == "1" || v.eq_ignore_ascii_case("true");
        }
        if let Some(v) = map.get("unified_inbox_enabled") {
            s.unified_inbox_enabled = v == "1" || v.eq_ignore_ascii_case("true");
        }
        s
    }

    /// Updates a group chat's display title when real group metadata arrives (fixing raw `@g.us` IDs on first login).
    pub fn update_chat_title(&self, jid: &str, title: &str) -> Result<()> {
        let clean = title.trim();
        if clean.is_empty() || clean.ends_with("@g.us") || clean.ends_with("@lid") {
            return Ok(());
        }
        self.conn.execute(
            "UPDATE chats SET name = ?2 WHERE jid = ?1",
            params![jid, clean],
        )?;
        Ok(())
    }

    /// Stores a discovered WhatsApp `@username` for a contact key/phone without overwriting saved names.
    pub fn upsert_contact_username(
        &self,
        key: &str,
        phone_digits: &str,
        username: &str,
    ) -> Result<()> {
        let clean_key = crate::formatting::strip_jid_user(key);
        let clean_uname = username.trim().trim_start_matches('@');
        if clean_key.is_empty() || clean_uname.is_empty() {
            return Ok(());
        }
        let clean_phone: String = crate::formatting::strip_jid_user(phone_digits)
            .chars()
            .filter(|c| c.is_ascii_digit())
            .collect();
        self.conn.execute(
            "INSERT INTO contact_directory (key, phone_digits, display_name, username)
             VALUES (?1, ?2, '', ?3)
             ON CONFLICT(key) DO UPDATE SET
                 phone_digits = CASE WHEN excluded.phone_digits != '' THEN excluded.phone_digits ELSE contact_directory.phone_digits END,
                 username = excluded.username",
            params![clean_key, clean_phone, clean_uname],
        )?;
        if !clean_phone.is_empty() && clean_phone != clean_key {
            let _ = self.conn.execute(
                "INSERT INTO contact_directory (key, phone_digits, display_name, username)
                 VALUES (?1, ?1, '', ?2)
                 ON CONFLICT(key) DO UPDATE SET username = excluded.username",
                params![clean_phone, clean_uname],
            );
        }
        Ok(())
    }

    /// Loads full `ContactRecord` entries (saved_name, username, push_name, phone) for O(1) mention & header lookup.
    pub fn contact(&self, key: &str) -> Result<Option<ContactRecord>> {
        self.conn.prepare_cached("SELECT key,phone_digits,saved_name,username,display_name FROM contact_directory WHERE key=?1")?.query_row([key], |r|Ok(ContactRecord {key:r.get(0)?,phone:r.get(1)?,saved_name:r.get(2)?,username:r.get(3)?,push_name:r.get(4)?})).optional()
    }
    pub fn load_contact_records(&self) -> HashMap<String, ContactRecord> {
        let _timer = crate::profile::Timer::new("contacts");
        let mut out = HashMap::new();
        if let Ok(mut stmt) = self.conn.prepare(
            "SELECT key, phone_digits, COALESCE(saved_name, ''), COALESCE(username, ''), COALESCE(display_name, '')
             FROM contact_directory",
        ) {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok(ContactRecord {
                    key: r.get(0)?,
                    phone: r.get(1)?,
                    saved_name: r.get(2)?,
                    username: r.get(3)?,
                    push_name: r.get(4)?,
                })
            }) {
                for rec in rows.flatten() {
                    out.insert(rec.key.clone(), rec);
                }
            }
        }
        out
    }

    /// Loads all persisted unsent chat drafts (`chat_jid -> draft_text`) so `Draft:` previews survive restarts.
    pub fn load_all_drafts(&self) -> HashMap<String, String> {
        let mut out = HashMap::new();
        if let Ok(mut stmt) = self
            .conn
            .prepare("SELECT chat_jid, body FROM chat_drafts WHERE TRIM(body) != ''")
        {
            if let Ok(rows) =
                stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
            {
                for (jid, body) in rows.flatten() {
                    out.insert(jid, body);
                }
            }
        }
        out
    }

    pub fn upsert_chat_assignment(&self, item: &ChatAssignmentItem) -> Result<()> {
        self.conn.execute(
            "INSERT INTO chat_assignments (chat_jid, agent_id, agent_name, opened)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(chat_jid) DO UPDATE SET
                 agent_id = excluded.agent_id,
                 agent_name = excluded.agent_name,
                 opened = excluded.opened",
            params![
                item.chat_jid,
                item.agent_id,
                item.agent_name,
                item.opened as i64
            ],
        )?;
        Ok(())
    }

    pub fn load_chat_assignments(&self) -> HashMap<String, ChatAssignmentItem> {
        let mut out = HashMap::new();
        if let Ok(mut stmt) = self
            .conn
            .prepare("SELECT chat_jid, agent_id, agent_name, opened FROM chat_assignments")
        {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok(ChatAssignmentItem {
                    chat_jid: r.get(0)?,
                    agent_id: r.get(1)?,
                    agent_name: r.get(2)?,
                    opened: r.get::<_, i64>(3).unwrap_or(0) != 0,
                })
            }) {
                for item in rows.flatten() {
                    out.insert(item.chat_jid.clone(), item);
                }
            }
        }
        out
    }

    pub fn upsert_crm_customer(&self, c: &CrmCustomerProfile) -> Result<()> {
        let fields_json = serde_json::to_string(&c.custom_fields).unwrap_or_else(|_| "[]".into());
        self.conn.execute(
            "INSERT INTO crm_customers (jid, name, phone, email, notes, outcome_status, custom_fields_json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(jid) DO UPDATE SET
                 name = excluded.name,
                 phone = excluded.phone,
                 email = excluded.email,
                 notes = excluded.notes,
                 outcome_status = excluded.outcome_status,
                 custom_fields_json = excluded.custom_fields_json",
            params![c.jid, c.name, c.phone, c.email, c.notes, c.outcome_status, fields_json],
        )?;
        Ok(())
    }

    pub fn delete_crm_customer(&self, jid: &str) -> Result<()> {
        self.conn
            .execute("DELETE FROM crm_customers WHERE jid = ?1", params![jid])?;
        Ok(())
    }

    pub fn load_crm_customers(&self) -> Vec<CrmCustomerProfile> {
        let mut out = Vec::new();
        if let Ok(mut stmt) = self.conn.prepare(
            "SELECT jid, name, phone, email, notes, outcome_status, custom_fields_json
             FROM crm_customers ORDER BY name ASC",
        ) {
            if let Ok(rows) = stmt.query_map([], |r| {
                let fields_raw: String = r.get(6)?;
                let custom_fields = serde_json::from_str(&fields_raw).unwrap_or_default();
                Ok(CrmCustomerProfile {
                    jid: r.get(0)?,
                    name: r.get(1)?,
                    phone: r.get(2)?,
                    email: r.get(3)?,
                    notes: r.get(4)?,
                    outcome_status: r.get(5)?,
                    custom_fields,
                })
            }) {
                for c in rows.flatten() {
                    out.push(c);
                }
            }
        }
        out
    }

    pub fn upsert_broadcast_campaign(&self, c: &BroadcastCampaignItem) -> Result<()> {
        self.conn.execute(
            "INSERT INTO broadcast_campaigns (id, name, message, recipient_count, delivered_count, ts)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(id) DO UPDATE SET
                 name = excluded.name,
                 message = excluded.message,
                 recipient_count = excluded.recipient_count,
                 delivered_count = excluded.delivered_count,
                 ts = excluded.ts",
            params![
                c.id,
                c.name,
                c.message,
                c.recipient_count as i64,
                c.delivered_count as i64,
                c.ts
            ],
        )?;
        Ok(())
    }

    pub fn load_broadcast_campaigns(&self) -> Vec<BroadcastCampaignItem> {
        let mut out = Vec::new();
        if let Ok(mut stmt) = self.conn.prepare(
            "SELECT id, name, message, recipient_count, delivered_count, ts
             FROM broadcast_campaigns ORDER BY ts DESC LIMIT 100",
        ) {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok(BroadcastCampaignItem {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    message: r.get(2)?,
                    recipient_count: r.get::<_, i64>(3).unwrap_or(0).max(0) as usize,
                    delivered_count: r.get::<_, i64>(4).unwrap_or(0).max(0) as usize,
                    ts: r.get(5)?,
                })
            }) {
                for c in rows.flatten() {
                    out.push(c);
                }
            }
        }
        out
    }

    pub fn upsert_sharable_event(&self, ev: &SharableEventItem) -> Result<()> {
        self.conn.execute(
            "INSERT INTO sharable_events (id, name, description, location, start_ts, invite_url, guest_count)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(id) DO UPDATE SET
                 name = excluded.name,
                 description = excluded.description,
                 location = excluded.location,
                 start_ts = excluded.start_ts,
                 invite_url = excluded.invite_url,
                 guest_count = excluded.guest_count",
            params![
                ev.id,
                ev.name,
                ev.description,
                ev.location,
                ev.start_ts,
                ev.invite_url,
                ev.guest_count as i64
            ],
        )?;
        Ok(())
    }

    pub fn load_sharable_events(&self) -> Vec<SharableEventItem> {
        let mut out = Vec::new();
        if let Ok(mut stmt) = self.conn.prepare(
            "SELECT id, name, description, location, start_ts, invite_url, guest_count
             FROM sharable_events ORDER BY start_ts DESC LIMIT 100",
        ) {
            if let Ok(rows) = stmt.query_map([], |r| {
                Ok(SharableEventItem {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    description: r.get(2)?,
                    location: r.get(3)?,
                    start_ts: r.get(4)?,
                    invite_url: r.get(5)?,
                    guest_count: r.get::<_, i64>(6).unwrap_or(0).max(0) as u32,
                })
            }) {
                for ev in rows.flatten() {
                    out.push(ev);
                }
            }
        }
        out
    }

    pub fn setting(&self, key: &str) -> Option<String> {
        self.conn.query_row("SELECT value FROM app_settings WHERE key=?1", [key], |r| r.get(0)).ok()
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
            if let Ok(rows) =
                stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
            {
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
        cfg.blur_profile_pics = get_bool("privacy_blur_profile_pics", cfg.blur_contacts);
        cfg.blur_media = get_bool("privacy_blur_media", cfg.blur_media);
        cfg.blur_media_gallery = get_bool("privacy_blur_media_gallery", cfg.blur_media);
        cfg.blur_composer = get_bool("privacy_blur_composer", cfg.blur_composer);
        cfg.unblur_on_hover = get_bool("privacy_blur_unblur_on_hover", cfg.unblur_on_hover);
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
        self.save_setting("privacy_blur_profile_pics", b(cfg.blur_profile_pics))?;
        self.save_setting("privacy_blur_media", b(cfg.blur_media))?;
        self.save_setting("privacy_blur_media_gallery", b(cfg.blur_media_gallery))?;
        self.save_setting("privacy_blur_composer", b(cfg.blur_composer))?;
        self.save_setting("privacy_blur_unblur_on_hover", b(cfg.unblur_on_hover))?;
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
                 unread = CASE WHEN excluded.last_ts > chats.read_ts AND excluded.last_ts >= chats.last_ts
                               THEN MAX(excluded.unread,chats.unread) ELSE chats.unread END,
                 last_preview = CASE WHEN excluded.last_ts >= chats.last_ts AND excluded.last_preview != ''
                                     THEN excluded.last_preview ELSE chats.last_preview END,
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

    /// Merges a duplicate `@lid` DM chat row into its canonical `@s.whatsapp.net` PN chat row,
    /// moving messages and preserving pinned/archived/favorite/unread flags cleanly.
    pub fn merge_lid_chat_into_pn(&self, lid_jid: &str, pn_jid: &str) -> Result<bool> {
        if lid_jid == pn_jid || !lid_jid.ends_with("@lid") || !pn_jid.ends_with("@s.whatsapp.net") {
            return Ok(false);
        }
        if self.conn.is_autocommit() {
            let tx = self.conn.unchecked_transaction()?;
            let merged = self.merge_lid_chat_into_pn(lid_jid, pn_jid)?;
            tx.commit()?;
            return Ok(merged);
        }
        let lid_row: Option<(
            String,
            i64,
            String,
            String,
            i64,
            i64,
            i64,
            i64,
            i64,
            i64,
            i64,
            i64,
        )> = self
            .conn
            .query_row(
                "SELECT name, unread, last_preview, COALESCE(last_sender, ''), last_ts, pinned,
                            archived, muted_until, favorite, last_from_me, last_status, locked
                     FROM chats WHERE jid = ?1",
                params![lid_jid],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                        r.get(6)?,
                        r.get(7)?,
                        r.get(8)?,
                        r.get(9)?,
                        r.get(10)?,
                        r.get(11)?,
                    ))
                },
            )
            .optional()?;
        let Some((
            name,
            unread,
            preview,
            sender,
            ts,
            pinned,
            archived,
            muted,
            fav,
            lfm,
            lst,
            locked,
        )) = lid_row
        else {
            return Ok(false);
        };
        self.conn.execute(
            "UPDATE messages SET chat_jid = ?2 WHERE chat_jid = ?1",
            params![lid_jid, pn_jid],
        )?;
        self.conn.execute(
            "INSERT INTO chats (jid, name, unread, last_preview, last_sender, last_ts, pinned, archived, muted_until, favorite, last_from_me, last_status, locked)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
             ON CONFLICT(jid) DO UPDATE SET
                 unread = MAX(chats.unread, excluded.unread),
                 last_preview = CASE WHEN excluded.last_ts > chats.last_ts AND excluded.last_preview != '' THEN excluded.last_preview ELSE chats.last_preview END,
                 last_sender = CASE WHEN excluded.last_ts > chats.last_ts AND excluded.last_sender != '' THEN excluded.last_sender ELSE chats.last_sender END,
                 last_ts = MAX(chats.last_ts, excluded.last_ts),
                 pinned = MAX(chats.pinned, excluded.pinned),
                 archived = MAX(chats.archived, excluded.archived),
                 muted_until = MAX(chats.muted_until, excluded.muted_until),
                 favorite = MAX(chats.favorite, excluded.favorite),
                 locked = MAX(chats.locked, excluded.locked)",
            params![pn_jid, name, unread, preview, sender, ts, pinned, archived, muted, fav, lfm, lst, locked],
        )?;
        self.conn.execute(
            "UPDATE chats SET
               manual_unread=MAX(manual_unread,(SELECT manual_unread FROM chats WHERE jid=?1)),
               unread=MAX(unread,(SELECT COUNT(*) FROM messages WHERE chat_jid=?2 AND local_unread=1)),
               read_id=CASE WHEN read_ts<(SELECT read_ts FROM chats WHERE jid=?1)
                       THEN (SELECT read_id FROM chats WHERE jid=?1) ELSE read_id END,
               read_ts=MAX(read_ts,(SELECT read_ts FROM chats WHERE jid=?1))
             WHERE jid=?2", params![lid_jid,pn_jid],
        )?;
        self.conn.execute("DELETE FROM chats WHERE jid = ?1", params![lid_jid])?;
        Ok(true)
    }

    pub fn seed_history_unread(&self, chat: &Jid) -> Result<()> {
        let count: i64 = self.conn.prepare_cached("SELECT unread FROM chats WHERE jid=?1")?
            .query_row([chat.as_str()], |r| r.get(0))?;
        seed_unread(&self.conn, chat.as_str(), count)?;
        // A repeated history snapshot must not resurrect a locally read prefix.
        self.conn.execute(
            "UPDATE chats SET unread=(SELECT COUNT(*) FROM messages WHERE chat_jid=?1 AND local_unread=1)
             WHERE jid=?1 AND read_ts>=0", [chat.as_str()],
        )?;
        Ok(())
    }

    pub fn pending_reads(&self, chat: &Jid) -> Result<Vec<(String, i64, String)>> {
        self.conn.prepare_cached(
            "SELECT id,ts,sender FROM messages WHERE chat_jid=?1 AND local_unread=1 ORDER BY ts,rowid"
        )?.query_map([chat.as_str()], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?)))?.collect()
    }

    pub fn read_messages(&self, chat: &Jid, ids: &[String]) -> Result<i64> {
        let _timer = crate::profile::Timer::new("read_batch");
        let tx = self.conn.unchecked_transaction()?;
        let jid = chat.as_str();
        let mut changed = 0;
        {
            let mut update = tx.prepare_cached(
                "UPDATE messages SET local_unread=-1 WHERE chat_jid=?1 AND id=?2 AND local_unread=1"
            )?;
            for id in ids {
                changed += update.execute(params![jid,id])?;
            }
        }
        if changed > 0 {
            tx.execute(
                "UPDATE chats SET unread=MAX(0,unread-?2) WHERE jid=?1",
                params![jid,changed as i64],
            )?;
            if let Some(last) = ids.last() {
                tx.execute(
                    "UPDATE chats SET read_ts=m.ts, read_id=m.id FROM messages m
                     WHERE jid=?1 AND m.chat_jid=jid AND m.id=?2 AND m.local_unread=-1 AND
                       (m.ts>read_ts OR (m.ts=read_ts AND m.rowid>COALESCE(
                          (SELECT rowid FROM messages WHERE id=chats.read_id),0)))",
                    params![jid,last],
                )?;
            }
        }
        let left = tx.query_row("SELECT MAX(unread,manual_unread) FROM chats WHERE jid=?1",
            [jid], |r| r.get(0))?;
        tx.commit()?;
        Ok(left)
    }

    pub fn sync_read(&self, chat: &Jid, through: i64) -> Result<()> {
        self.write_batch(|| {
            let jid = chat.as_str();
            let count = self.conn.execute(
                "UPDATE messages SET local_unread=0 WHERE chat_jid=?1 AND local_unread=1 AND ts<=?2",
                params![jid,through],
            )?;
            self.conn.execute(
                "UPDATE chats SET unread=CASE WHEN last_ts<=?2 THEN 0 ELSE MAX(0,unread-?3) END,
                    manual_unread=CASE WHEN last_ts<=?2 THEN 0 ELSE manual_unread END,
                    read_ts=MAX(read_ts,MIN(last_ts,?2)) WHERE jid=?1",
                params![jid,through,count as i64],
            )?;
            Ok(())
        })
    }

    pub fn mark_all_read(&self) -> Result<()> {
        self.write_batch(|| self.conn.execute_batch(
            "UPDATE messages SET local_unread=0 WHERE local_unread=1;
             UPDATE chats SET unread=0,manual_unread=0,read_ts=MAX(read_ts,last_ts);"
        ))
    }

    pub fn clear_chat_messages(&self, chat_jid: &Jid) -> Result<()> {
        self.conn.execute(
            "DELETE FROM messages WHERE chat_jid = ?1",
            params![chat_jid.as_str()],
        )?;
        self.conn.execute(
            "UPDATE chats SET last_preview = '', unread=0, manual_unread=0 WHERE jid = ?1",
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
                 ts = CASE WHEN excluded.status > message_receipts.status THEN excluded.ts
                     WHEN excluded.status = message_receipts.status AND excluded.ts > 0
                     AND (message_receipts.ts <= 0 OR excluded.ts < message_receipts.ts) THEN excluded.ts
                     ELSE message_receipts.ts END",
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
        self.conn.execute(
            "DELETE FROM custom_list_members WHERE list_id = ?1",
            params![id],
        )?;
        self.conn
            .execute("DELETE FROM custom_lists WHERE id = ?1", params![id])?;
        Ok(())
    }

    pub fn set_custom_list_member(
        &self,
        list_id: &str,
        chat_jid: &str,
        member: bool,
    ) -> Result<()> {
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
        self.conn.execute(
            "UPDATE messages_fts SET transcript = ?2
             WHERE rowid = (SELECT rowid FROM messages WHERE id = ?1 AND deleted = 0)",
            params![msg_id, transcript],
        )?;
        Ok(())
    }

    /// Archives the original content of a message revoked by its sender (Anti-Revoke Vault).
    pub fn archive_revoked_message(&self, entry: &RevokedArchiveEntry) -> Result<()> {
        self.conn.execute(
            "INSERT INTO anti_revoke_archive
                 (msg_id, chat_jid, sender, original_body, media_path, original_ts, revoked_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT(msg_id) DO UPDATE SET
                 original_body = excluded.original_body,
                 media_path = COALESCE(excluded.media_path, anti_revoke_archive.media_path),
                 revoked_at = excluded.revoked_at",
            params![
                entry.msg_id,
                entry.chat_jid,
                entry.sender,
                entry.original_body,
                entry.media_path,
                entry.original_ts,
                entry.revoked_at,
            ],
        )?;
        Ok(())
    }

    pub fn list_revoked_archive(&self, limit: usize) -> Vec<RevokedArchiveEntry> {
        let Ok(mut stmt) = self.conn.prepare(
            "SELECT msg_id, chat_jid, sender, original_body, media_path, original_ts, revoked_at
             FROM anti_revoke_archive ORDER BY revoked_at DESC LIMIT ?1",
        ) else {
            return Vec::new();
        };
        let Ok(rows) = stmt.query_map(params![limit as i64], |r| {
            Ok(RevokedArchiveEntry {
                msg_id: r.get(0)?,
                chat_jid: r.get(1)?,
                sender: r.get(2)?,
                original_body: r.get(3)?,
                media_path: r.get(4)?,
                original_ts: r.get(5)?,
                revoked_at: r.get(6)?,
            })
        }) else {
            return Vec::new();
        };
        rows.flatten().collect()
    }

    pub fn clear_revoked_archive(&self) -> Result<()> {
        self.conn.execute("DELETE FROM anti_revoke_archive", [])?;
        Ok(())
    }

    /// Rebuilds the SQLite FTS5 index from `messages` + `message_transcripts`.
    pub fn rebuild_fts5_index(&self) -> usize {
        let _ = self.conn.execute("DELETE FROM messages_fts", []);
        let inserted = self
            .conn
            .execute(
                "INSERT INTO messages_fts (rowid, msg_id, chat_jid, sender, body, transcript, ts)
                 SELECT m.rowid, m.id, m.chat_jid, m.sender, m.body, COALESCE(t.transcript, ''), m.ts
                 FROM messages m
                 LEFT JOIN message_transcripts t ON t.message_id = m.id
                 WHERE m.deleted = 0",
                [],
            )
            .unwrap_or(0);
        inserted
    }

    /// Searches messages & voice-note transcripts using SQLite FTS5 (with safe LIKE fallback).
    pub fn search_fts5(
        &self,
        account_id: &str,
        account_label: &str,
        is_business: bool,
        query: &str,
        only_voice: bool,
        limit: usize,
    ) -> Vec<SuperSearchHit> {
        let clean = query.trim();
        if clean.is_empty() {
            return Vec::new();
        }
        let fts_query: String = clean
            .split_whitespace()
            .map(|tok| {
                let safe: String = tok
                    .chars()
                    .filter(|c| c.is_alphanumeric() || *c == '_')
                    .collect();
                if safe.is_empty() {
                    String::new()
                } else {
                    format!("\"{safe}\"*")
                }
            })
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" ");

        if !fts_query.is_empty() {
            let sql = if only_voice {
                "SELECT msg_id, chat_jid, sender, body, transcript, ts
                 FROM messages_fts
                 WHERE messages_fts MATCH ?1 AND length(transcript) > 0
                 ORDER BY ts DESC LIMIT ?2"
            } else {
                "SELECT msg_id, chat_jid, sender, body, transcript, ts
                 FROM messages_fts
                 WHERE messages_fts MATCH ?1
                 ORDER BY ts DESC LIMIT ?2"
            };
            if let Ok(mut stmt) = self.conn.prepare(sql)
                && let Ok(rows) = stmt.query_map(params![fts_query, limit as i64], |r| {
                    let transcript: String = r.get(4)?;
                    Ok(SuperSearchHit {
                        account_id: account_id.to_string(),
                        account_label: account_label.to_string(),
                        is_business,
                        msg_id: r.get(0)?,
                        chat_jid: r.get(1)?,
                        sender: r.get(2)?,
                        body: r.get(3)?,
                        is_voice_note: !transcript.is_empty(),
                        transcript,
                        ts: r.get(5)?,
                    })
                })
            {
                let hits: Vec<SuperSearchHit> = rows.flatten().collect();
                if !hits.is_empty() {
                    return hits;
                }
            }
        }

        // Fallback LIKE query (covers punctuation/symbols or builds without FTS5)
        let like_pat = format!("%{clean}%");
        let sql = if only_voice {
            "SELECT m.id, m.chat_jid, m.sender, m.body, COALESCE(t.transcript, ''), m.ts
             FROM messages m
             INNER JOIN message_transcripts t ON t.message_id = m.id
             WHERE t.transcript LIKE ?1
             ORDER BY m.ts DESC LIMIT ?2"
        } else {
            "SELECT m.id, m.chat_jid, m.sender, m.body, COALESCE(t.transcript, ''), m.ts
             FROM messages m
             LEFT JOIN message_transcripts t ON t.message_id = m.id
             WHERE m.body LIKE ?1 OR COALESCE(t.transcript, '') LIKE ?1
             ORDER BY m.ts DESC LIMIT ?2"
        };
        let Ok(mut stmt) = self.conn.prepare(sql) else {
            return Vec::new();
        };
        let Ok(rows) = stmt.query_map(params![like_pat, limit as i64], |r| {
            let transcript: String = r.get(4)?;
            Ok(SuperSearchHit {
                account_id: account_id.to_string(),
                account_label: account_label.to_string(),
                is_business,
                msg_id: r.get(0)?,
                chat_jid: r.get(1)?,
                sender: r.get(2)?,
                body: r.get(3)?,
                is_voice_note: !transcript.is_empty(),
                transcript,
                ts: r.get(5)?,
            })
        }) else {
            return Vec::new();
        };
        rows.flatten().collect()
    }

    /// Executes SQLite FTS5 Super Search + Voice-Note Search across ALL registered Personal & Business accounts.
    pub fn search_cross_account_fts5(
        registry: &AccountRegistry,
        root_dir: &Path,
        query: &str,
        only_voice: bool,
        limit: usize,
    ) -> Vec<SuperSearchHit> {
        let mut merged = Vec::new();
        for acc in &registry.accounts {
            let paths = registry.paths_for(root_dir, &acc.id);
            if !paths.messages_db.exists() {
                continue;
            }
            if let Ok(store) = Self::open(&paths.messages_db) {
                let mut hits = store.search_fts5(
                    &acc.id,
                    &acc.label,
                    acc.is_business,
                    query,
                    only_voice,
                    limit,
                );
                merged.append(&mut hits);
            }
        }
        merged.sort_by(|a, b| b.ts.cmp(&a.ts));
        merged.truncate(limit);
        merged
    }

    /// Loads a Unified Multi-Account Inbox across all Personal & Business accounts sorted by pinned + recency.
    pub fn load_unified_inbox(
        registry: &AccountRegistry,
        root_dir: &Path,
        limit_per_account: usize,
    ) -> Vec<UnifiedChatRow> {
        let mut merged = Vec::new();
        for acc in &registry.accounts {
            let paths = registry.paths_for(root_dir, &acc.id);
            if !paths.messages_db.exists() {
                continue;
            }
            if let Ok(store) = Self::open(&paths.messages_db)
                && let Ok(chats) = store.list_chats()
            {
                for chat in chats
                    .into_iter()
                    .filter(|c| !c.archived)
                    .take(limit_per_account)
                {
                    merged.push(UnifiedChatRow {
                        account_id: acc.id.clone(),
                        account_label: acc.label.clone(),
                        is_business: acc.is_business,
                        chat,
                    });
                }
            }
        }
        merged.sort_by(|a, b| {
            b.chat
                .pinned
                .cmp(&a.chat.pinned)
                .then_with(|| b.chat.last_ts.cmp(&a.chat.last_ts))
        });
        merged
    }

    pub fn list_all_transcripts(&self) -> HashMap<String, String> {
        let mut out = HashMap::new();
        if let Ok(mut stmt) = self
            .conn
            .prepare("SELECT message_id, transcript FROM message_transcripts")
        {
            if let Ok(rows) =
                stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
            {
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

    pub fn set_viewer_like(&self, id: &str, viewer: &str, ts: i64, liked: bool) -> Result<()> {
        if liked {
            // A like can precede the read receipt. A later receipt must not erase the heart.
            self.conn.execute(
                "INSERT INTO status_viewers(status_id,viewer_jid,ts,liked)
                 SELECT ?1,?2,?3,1 WHERE EXISTS(SELECT 1 FROM status_updates WHERE id=?1)
                 ON CONFLICT(status_id,viewer_jid) DO UPDATE SET liked=1",
                params![id, viewer, ts],
            )?;
        } else {
            self.conn.execute(
                "UPDATE status_viewers SET liked=0 WHERE status_id=?1 AND viewer_jid=?2",
                params![id, viewer],
            )?;
        }
        Ok(())
    }

    pub fn list_status_viewers(&self, status_id: &str) -> Vec<crate::types::StatusViewerRow> {
        let Ok(mut stmt) = self.conn.prepare(
            "SELECT viewer_jid, ts, liked FROM status_viewers WHERE status_id = ?1 ORDER BY ts DESC",
        ) else {
            return Vec::new();
        };
        let Ok(rows) = stmt.query_map(params![status_id], |r| {
            Ok(crate::types::StatusViewerRow {
                viewer_jid: r.get(0)?,
                ts: r.get(1)?,
                liked: r.get(2)?,
            })
        }) else {
            return Vec::new();
        };
        rows.flatten().collect()
    }

    pub fn list_all_messages_for_export(
        &self,
        chat_jid: &Jid,
    ) -> Result<Vec<(i64, String, bool, String, Option<String>)>> {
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
            "SELECT id, rich_json FROM messages WHERE CASE WHEN json_valid(rich_json) THEN json_type(rich_json,'$.poll')='object' END ORDER BY ts DESC LIMIT 200",
        ) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        if let Ok(rows) =
            stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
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

    /// Persists the 32-byte creator decryption secret on a newly created poll or event message
    /// so subsequent inbound encrypted votes and RSVPs can be decrypted even across restarts.
    pub fn save_message_secret(
        &self,
        msg_id: &MessageId,
        creator_jid: &str,
        secret: &[u8],
    ) -> Result<Option<RichMessagePayload>> {
        let raw: Option<String> = self
            .conn
            .query_row(
                "SELECT rich_json FROM messages WHERE id = ?1",
                params![msg_id.as_str()],
                |r| r.get(0),
            )
            .ok();
        let Some(rj) = raw else {
            return Ok(None);
        };
        let mut rich: RichMessagePayload = match serde_json::from_str(&rj) {
            Ok(r) => r,
            Err(_) => return Ok(None),
        };
        let mut updated = false;
        if let Some(poll) = rich.poll.as_mut() {
            poll.creator_jid = creator_jid.to_string();
            poll.message_secret = secret.to_vec();
            updated = true;
        }
        if let Some(ev) = rich.event.as_mut() {
            ev.creator_jid = creator_jid.to_string();
            ev.message_secret = secret.to_vec();
            updated = true;
        }
        if !updated {
            return Ok(None);
        }
        let Ok(new_json) = serde_json::to_string(&rich) else {
            return Ok(None);
        };
        self.conn.execute(
            "UPDATE messages SET rich_json = ?2 WHERE id = ?1",
            params![msg_id.as_str(), new_json],
        )?;
        Ok(Some(rich))
    }

    pub fn upsert_synced_sticker(&self, item: &SyncedStickerItem) -> Result<()> {
        self.conn.execute(
            "INSERT INTO synced_stickers (filehash, local_path, is_favorite, updated_at)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(filehash) DO UPDATE SET
                 local_path = CASE WHEN excluded.local_path != '' THEN excluded.local_path ELSE synced_stickers.local_path END,
                 is_favorite = MAX(synced_stickers.is_favorite, excluded.is_favorite),
                 updated_at = excluded.updated_at",
            params![
                item.filehash,
                item.local_path.to_string_lossy().to_string(),
                if item.is_favorite { 1i64 } else { 0i64 },
                item.updated_at,
            ],
        )?;
        Ok(())
    }

    pub fn set_synced_sticker_favorite(&self, filehash: &str, is_favorite: bool) -> Result<()> {
        self.conn.execute(
            "INSERT INTO synced_stickers(filehash, local_path, is_favorite, updated_at)
             VALUES (?1, '', ?2, 0) ON CONFLICT(filehash) DO UPDATE SET is_favorite = excluded.is_favorite",
            params![filehash, if is_favorite { 1i64 } else { 0i64 }],
        )?;
        Ok(())
    }

    pub fn delete_synced_sticker(&self, filehash: &str) -> Result<()> {
        self.conn.execute(
            "DELETE FROM synced_stickers WHERE filehash = ?1",
            params![filehash],
        )?;
        Ok(())
    }

    pub fn list_synced_stickers(&self, limit: usize) -> Vec<SyncedStickerItem> {
        let Ok(mut stmt) = self.conn.prepare(
            "SELECT filehash, local_path, is_favorite, updated_at
             FROM synced_stickers ORDER BY is_favorite DESC, updated_at DESC LIMIT ?1",
        ) else {
            return Vec::new();
        };
        let Ok(rows) = stmt.query_map(params![limit as i64], |r| {
            let fav: i64 = r.get(2)?;
            Ok(SyncedStickerItem {
                filehash: r.get(0)?,
                local_path: PathBuf::from(r.get::<_, String>(1)?),
                is_favorite: fav != 0,
                updated_at: r.get(3)?,
            })
        }) else {
            return Vec::new();
        };
        rows.flatten().collect()
    }

    pub fn remove_contact_alias(&self, jid_or_key: &str) -> Result<()> {
        let clean_key = jid_or_key
            .split('@')
            .next()
            .unwrap_or(jid_or_key)
            .split(':')
            .next()
            .unwrap_or(jid_or_key)
            .trim();
        if !clean_key.is_empty() {
            let _ = self.conn.execute(
                "UPDATE contact_directory SET saved_name = '' WHERE key = ?1 OR phone_digits = ?1",
                params![clean_key],
            );
        }
        Ok(())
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
                && !poll.voter_records.iter().any(|vr| {
                    vr.voter_jid == "me" && vr.selected_options.iter().any(|n| n == &opt.name)
                }) {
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
        local_path: row
            .get::<_, Option<String>>(7)
            .ok()
            .flatten()
            .map(PathBuf::from),
        thumb_path: row
            .get::<_, Option<String>>(8)
            .ok()
            .flatten()
            .map(PathBuf::from),
        file_name: row.get::<_, Option<String>>(9).ok().flatten(),
        mime_type: row.get::<_, Option<String>>(10).ok().flatten(),
        file_size: row.get::<_, i64>(11).unwrap_or(0).max(0) as u64,
        width: row
            .get::<_, Option<i64>>(12)
            .ok()
            .flatten()
            .and_then(|v| u32::try_from(v).ok()),
        height: row
            .get::<_, Option<i64>>(13)
            .ok()
            .flatten()
            .and_then(|v| u32::try_from(v).ok()),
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
    let reactions_raw: String = row
        .get::<_, String>(19)
        .unwrap_or_else(|_| "[]".to_string());
    let reactions: Vec<MessageReaction> = serde_json::from_str(&reactions_raw).unwrap_or_default();
    let rich_raw: String = row
        .get::<_, String>(23)
        .unwrap_or_else(|_| "{}".to_string());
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
    fn timer_history_respects_newer_changes_and_explicit_zero() {
        use crate::chat_settings::ChatSetting::Timer;
        let dir = tempfile::tempdir().unwrap();
        let db = LocalStore::open(&dir.path().join("timers.db")).unwrap();
        let jid = Jid::new("123@s.whatsapp.net");
        db.record_setting(&jid, &Timer(7_776_000), "You", 30, "first")
            .unwrap();
        let secs = || db.chat_row(&jid).unwrap().unwrap().disappearing_secs;
        db.sync_history_timer(&jid, 0, 15).unwrap();
        assert_eq!(secs(), 7_776_000);
        db.sync_history_timer(&jid, 0, 31).unwrap();
        assert_eq!(secs(), 0);
        db.record_setting(&jid, &Timer(86_400), "You", 32, "second")
            .unwrap();
        db.record_setting(&jid, &Timer(0), "You", 33, "third")
            .unwrap();
        db.sync_history_timer(&jid, 86_400, 32).unwrap();
        assert_eq!(secs(), 0);
    }

    #[test]
    fn group_notices_keep_distinct_changes_and_ignore_replayed_events() {
        use crate::chat_settings::{ChatSetting, Permission};
        let dir = tempfile::tempdir().unwrap();
        let db = LocalStore::open(&dir.path().join("permissions.db")).unwrap();
        let jid = Jid::new("123@g.us");
        let other = Jid::new("456@g.us");
        let change =
            |chat, setting, ts, id| db.record_setting(chat, &setting, "You", ts, id).unwrap();
        let locked = ChatSetting::Permission(Permission::Locked, true);
        let unlocked = ChatSetting::Permission(Permission::Locked, false);
        assert!(change(&jid, locked.clone(), 10, "a").is_some());
        assert!(change(&jid, unlocked, 10, "b").is_some());
        assert!(change(&jid, locked.clone(), 10, "c").is_some());
        assert!(change(&jid, locked.clone(), 50, "a").is_none());
        assert!(change(&other, locked, 10, "a").is_some());
        let picture = ChatSetting::Picture { removed: false };
        assert!(change(&jid, picture.clone(), 11, "icon-123").is_some());
        assert!(change(&jid, picture.clone(), 12, "icon-123").is_none());
        assert!(change(&jid, picture, 13, "icon-456").is_some());
        assert_eq!(db.load_messages(&jid, 10).unwrap().len(), 5);
    }

    #[test]
    fn setting_ack_echo_and_off_are_persisted_without_unread_messages() {
        use crate::chat_settings::ChatSetting::Timer;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.db");
        let db = LocalStore::open(&path).unwrap();
        let chat = Jid::new("123@g.us");
        let change = |secs, ts, id| {
            db.record_setting(&chat, &Timer(secs), "You", ts, id)
                .unwrap()
        };
        assert!(change(86400, 10, "ack").unwrap().body.contains("24 hours"));
        assert!(change(86400, 11, "echo").is_none());
        assert_eq!(
            db.chat_row(&chat).unwrap().unwrap().disappearing_secs,
            86400
        );
        assert!(
            change(604800, 12, "event")
                .unwrap()
                .body
                .contains("updated")
        );
        assert!(change(604800, 12, "ack2").is_none());
        assert!(change(0, 13, "off").unwrap().body.contains("turned off"));
        assert!(change(86400, 11, "late").is_none());
        drop(db);
        let db = LocalStore::open(&path).unwrap();
        let info = db.chat_row(&chat).unwrap().unwrap();
        assert_eq!((info.disappearing_secs, info.unread), (0, 0));
        assert!(db.pending_reads(&chat).unwrap().is_empty());
        let rows = db.load_messages(&chat, 10).unwrap();
        assert_eq!(rows.len(), 3);
        assert!(
            rows.iter()
                .all(|row| row.rich.setting_notice.as_deref() == Some("timer"))
        );
    }

    #[test]
    fn upgrades_v7_status_rows_without_losing_media_or_view_state() {
        let path = std::env::temp_dir().join(format!("rustwisp-v7-{}.db", std::process::id()));
        {
            let db = LocalStore::open(&path).unwrap();
            db.conn.execute_batch(
                "ALTER TABLE status_updates DROP COLUMN background_argb;
                 ALTER TABLE status_updates DROP COLUMN media_mime;
                 ALTER TABLE status_updates DROP COLUMN viewed;
                 ALTER TABLE status_updates DROP COLUMN recipients;
                 INSERT INTO status_updates(id,sender_jid,sender_name,body,ts,media_kind,media_path)
                    VALUES ('old','123@lid','Sam','Photo',123,'image','old.jpg');
                 PRAGMA user_version = 7;",
            ).unwrap();
        }
        {
            let db = LocalStore::open(&path).unwrap();
            let updates = db.list_status_updates();
            assert_eq!(updates.len(), 1);
            assert_eq!(updates[0].media.as_ref().unwrap().local_path.as_deref(), Some(Path::new("old.jpg")));
            assert!(db.status_recipients("old").is_none());
            assert!(db.viewed_status_ids().unwrap().is_empty());
            db.mark_status_viewed("old").unwrap();
        }
        assert!(LocalStore::open(&path).unwrap().viewed_status_ids().unwrap().contains("old"));
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn upgrades_v8_and_preserves_existing_viewers_without_inventing_likes() {
        let path = std::env::temp_dir().join(format!("rustwisp-v8-{}.db", std::process::id()));
        {
            let db = LocalStore::open(&path).unwrap();
            db.conn
                .execute_batch(
                    "ALTER TABLE status_updates DROP COLUMN liked;
                 ALTER TABLE status_viewers DROP COLUMN liked;
                 INSERT INTO status_viewers VALUES ('story','old@lid',100);
                 PRAGMA user_version = 8;",
                )
                .unwrap();
        }
        {
            let db = LocalStore::open(&path).unwrap();
            assert!(db.liked_status_ids().unwrap().is_empty());
            let viewers = db.list_status_viewers("story");
            assert_eq!(viewers.len(), 1);
            assert_eq!(viewers[0].viewer_jid, "old@lid");
            assert!(!viewers[0].liked);
        }
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn status_likes_survive_replay_and_expire_with_the_status() {
        let db = LocalStore::open(Path::new(":memory:")).unwrap();
        let update = StatusUpdateItem {
            id: "story".into(),
            sender_jid: "owner@lid".into(),
            sender_name: "Owner".into(),
            body: "Hello".into(),
            ts: 100,
            media: None,
            background_argb: None,
        };
        db.insert_status_update(&update).unwrap();
        db.set_status_liked("story", true).unwrap();
        db.set_viewer_like("story", "one@lid", 110, true).unwrap();
        db.record_status_viewer("story", "one@lid", 120).unwrap();
        db.set_viewer_like("story", "two@lid", 130, false).unwrap();
        db.insert_status_update(&update).unwrap();
        let viewers = db.list_status_viewers("story");
        assert_eq!(viewers.len(), 1);
        assert!(viewers[0].liked && viewers[0].ts == 120);
        assert!(db.liked_status_ids().unwrap().contains("story"));
        db.set_viewer_like("story", "one@lid", 140, false).unwrap();
        assert!(!db.list_status_viewers("story")[0].liked);
        db.prune_expired_statuses(86_500).unwrap();
        db.set_viewer_like("story", "one@lid", 86_501, true)
            .unwrap();
        assert!(db.list_status_viewers("story").is_empty());
        assert!(db.liked_status_ids().unwrap().is_empty());
    }

    #[test]
    fn status_replay_preserves_style_and_expires_after_one_day() {
        let db = LocalStore::open(Path::new(":memory:")).unwrap();
        let update = StatusUpdateItem {
            id: "s1".into(),
            sender_jid: "1234567@s.whatsapp.net".into(),
            sender_name: "Sam".into(),
            body: "Hello".into(),
            ts: 100,
            media: None,
            background_argb: Some(0xff123456),
        };
        db.insert_status_update(&update).unwrap();
        db.mark_status_viewed("s1").unwrap();
        db.insert_status_update(&update).unwrap();
        assert!(db.viewed_status_ids().unwrap().contains("s1"));
        let original = vec!["7654321@s.whatsapp.net".to_string()];
        db.save_published_status(&update, &original).unwrap();
        db.insert_status_update(&update).unwrap();
        db.record_status_viewer("s1", &original[0], 120).unwrap();
        assert_eq!(db.status_recipients("s1"), Some(original));
        db.prune_expired_statuses(86_499).unwrap();
        assert_eq!(db.list_status_updates()[0].background_argb, Some(0xff123456));
        db.prune_expired_statuses(86_500).unwrap();
        assert!(db.list_status_updates().is_empty());
        assert!(db.list_status_viewers("s1").is_empty());
        assert!(db.viewed_status_ids().unwrap().is_empty());
    }

    #[test]
    fn sparse_reads_survive_history_replay() {
        let chat = Jid::new("a@g.us");
        let db = LocalStore::open(Path::new(":memory:")).unwrap();
        {
            db.conn.execute_batch(
                "INSERT INTO chats(jid,name,unread,last_ts) VALUES('a@g.us','Group',83,100);
                 WITH RECURSIVE seq(n) AS (VALUES(1) UNION ALL SELECT n+1 FROM seq WHERE n<83)
                 INSERT INTO messages(id,chat_jid,sender,from_me,body,ts)
                 SELECT 'm'||n,'a@g.us','member',0,'text',100 FROM seq;"
            ).unwrap();
            db.seed_history_unread(&chat).unwrap();
            let (first, more) = db.forward_page(&chat, None, 80).unwrap();
            assert!(more);
            assert_eq!(first.len(), 80);
            let (last, more) = db.forward_page(&chat, Some(&first[79].id), 80).unwrap();
            assert!(!more);
            assert_eq!(last.len(), 3);
            assert_eq!(last[0].id.as_str(), "m81");
            let visible: Vec<_> = (61..=83).map(|n| format!("m{n}")).collect();
            assert_eq!(db.read_messages(&chat, &visible).unwrap(), 60);
            assert_eq!(db.read_messages(&chat, &visible).unwrap(), 60);
            db.seed_history_unread(&chat).unwrap();
        }
        assert_eq!(db.pending_reads(&chat).unwrap().len(), 60);
        assert_eq!(db.pending_reads(&chat).unwrap()[0].0, "m1");
        db.sync_read(&chat, 99).unwrap();
        assert_eq!(db.chat_row(&chat).unwrap().unwrap().unread, 60);
        db.sync_read(&chat, 100).unwrap();
        db.set_chat_unread(&chat, 1).unwrap();
        assert!(db.pending_reads(&chat).unwrap().is_empty());
        assert_eq!(db.chat_row(&chat).unwrap().unwrap().unread, 1);
        assert_eq!(db.unread_total().unwrap(), 1);
        db.mark_all_read().unwrap();
        assert_eq!(db.chat_row(&chat).unwrap().unwrap().unread, 0);
        assert_eq!(db.unread_total().unwrap(), 0);
    }

    #[test]
    fn gallery_uses_database_pages_and_excludes_private_and_revoked_messages() {
        let db = LocalStore::open(Path::new(":memory:")).unwrap();
        db.conn.execute_batch(
            r#"WITH RECURSIVE seq(n) AS (VALUES(1) UNION ALL SELECT n+1 FROM seq WHERE n<52)
               INSERT INTO messages(id,chat_jid,sender,from_me,body,ts,media_kind,deleted,rich_json)
               SELECT 'image'||n,'a','b',0,'',n,'image',n=51,
                   CASE WHEN n=52 THEN '{"view_once":true}' WHEN n=50 THEN '{"view_once_opened":true}' ELSE '{}' END
               FROM seq;"#
        ).unwrap();
        let chat = Jid::new("a");
        let (page, more) = LocalStore::query_gallery(&db.conn, &chat, "media", 0).unwrap();
        assert_eq!(page.len(), 48);
        assert!(more);
        assert_eq!(page[0].id.as_str(), "image49");
        let (page, more) = LocalStore::query_gallery(&db.conn, &chat, "media", 1).unwrap();
        assert_eq!(page.len(), 1);
        assert!(!more);
        assert_eq!(page[0].id.as_str(), "image1");
    }

    #[test]
    fn delayed_delivery_cannot_replace_a_read_receipt() {
        let db = LocalStore::open(Path::new(":memory:")).unwrap();
        for (status, ts) in [(MessageStatus::Read, 10), (MessageStatus::Delivered, 5),
                             (MessageStatus::Read, 15)] {
            db.upsert_message_receipt("id", "sender", status, ts).unwrap();
        }
        let entries = db.list_message_receipts("id");
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].status, MessageStatus::Read);
        assert_eq!(entries[0].ts, 10);
    }

    #[test]
    fn equal_timestamp_pages_and_split_drafts() {
        let db = LocalStore::open(Path::new(":memory:")).unwrap();
        let a = Jid::new("a@g.us");
        let b = Jid::new("b@g.us");
        for id in ["x", "y", "z", "u", "v"] {
            db.conn.execute("INSERT INTO messages(id,chat_jid,sender,from_me,body,ts) VALUES(?1,?2,'member',0,'content',42)",params![id,a.as_str()]).unwrap();
        }
        db.conn
            .execute("UPDATE messages SET from_me=1 WHERE id='x'", [])
            .unwrap();
        assert!(db.is_outgoing_message(&a, &MessageId::new("x")).unwrap());
        assert!(!db.is_outgoing_message(&b, &MessageId::new("x")).unwrap());
        assert!(!db.is_outgoing_message(&a, &MessageId::new("y")).unwrap());
        let last = db.load_messages(&a, 2).unwrap();
        let middle = db.load_messages_before(&a, &last[0], 2).unwrap();
        let first = db.load_messages_before(&a, &middle[0], 2).unwrap();
        assert_eq!(
            first
                .iter()
                .chain(&middle)
                .chain(&last)
                .map(|m| m.id.as_str())
                .collect::<Vec<_>>(),
            ["x", "y", "z", "u", "v"]
        );
        assert!(db.load_messages_before(&b, &last[0], 2).is_err());
        db.save_draft(&a, "alpha").unwrap();
        db.save_draft(&b, "bravo").unwrap();
        db.save_draft(&a, "").unwrap();
        assert_eq!(db.load_drafts().get(b.as_str()).unwrap(), "bravo");
        assert!(db.load_messages(&b, 80).unwrap().is_empty());
    }
    #[test]
    fn rollback_and_timeline_error_are_visible() {
        let db = LocalStore::open(Path::new(":memory:")).unwrap();
        assert!(
            db.write_batch(|| {
                db.save_draft(&Jid::new("a"), "cancel")?;
                Err(rusqlite::Error::InvalidQuery)
            })
            .is_err()
        );
        assert!(db.load_drafts().is_empty());
        db.conn.execute_batch("DROP TABLE messages;").unwrap();
        assert!(db.load_messages(&Jid::new("a"), 5).is_err());
    }
    #[test]
    fn live_message_is_idempotent_and_receipts_do_not_regress() {
        let db = LocalStore::open(Path::new(":memory:")).unwrap();
        db.conn.execute_batch("INSERT INTO messages(id,chat_jid,sender,from_me,body,ts,status) VALUES('pending','a','You',1,'first',1,0)").unwrap();
        let a = Jid::new("a");
        let b = Jid::new("b");
        let mut m = db.load_messages(&a, 1).unwrap().pop().unwrap();
        let id = MessageId::new("server");
        db.replace_message_id_with_status(&m.id, &id, MessageStatus::Sent)
            .unwrap();
        assert_eq!(
            db.load_messages(&a, 1).unwrap()[0].status,
            MessageStatus::Sent
        );
        db.update_message_status(&id, MessageStatus::Read).unwrap();
        db.update_message_status(&id, MessageStatus::Delivered)
            .unwrap();
        m.chat_jid = b.clone();
        m.id = MessageId::new("incoming");
        m.direction = MessageDirection::Incoming;
        assert!(db.insert_live(&m, true).unwrap());
        assert!(!db.insert_live(&m, true).unwrap());
        assert_eq!(db.chat_row(&b).unwrap().unwrap().unread, 1);
        assert_eq!(
            db.load_messages(&a, 1).unwrap()[0].status,
            MessageStatus::Read
        );
        assert_eq!(db.load_messages(&b, 1).unwrap()[0].id, m.id);
    }
    #[test]
    fn channel_read_survives_metadata_refresh() {
        let db = LocalStore::open(Path::new(":memory:")).unwrap();
        db.conn
            .execute(
                "INSERT INTO channels(jid,name,unread_count) VALUES('one','Channel',3)",
                [],
            )
            .unwrap();
        db.mark_channel_read("one").unwrap();
        assert_eq!(db.list_channels()[0].unread_count, 0);
    }

    #[test]
    fn sidebar_can_reach_older_chats_in_stable_order() {
        let db = LocalStore::open(Path::new(":memory:")).unwrap();
        db.conn
            .execute_batch(
                "WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x+1 FROM n WHERE x<501)
            INSERT INTO chats(jid,name,last_ts) SELECT printf('%04d',x),'Group',42 FROM n;",
            )
            .unwrap();
        assert_eq!(db.list_chats().unwrap().len(), 500);
        let rest = db.chat_page(500, 500).unwrap();
        assert_eq!(rest.len(), 1);
        assert_eq!(rest[0].jid.as_str(), "0501");
    }

    #[test]
    fn outgoing_echo_before_ack_and_late_receipt() {
        let db = LocalStore::open(Path::new(":memory:")).unwrap();
        db.conn.execute_batch("INSERT INTO chats(jid,name,last_ts,last_from_me,last_status) VALUES('a','A',2,1,0);
            INSERT INTO messages(id,chat_jid,sender,from_me,body,ts,status) VALUES
            ('temp','a','You',1,'first',1,0),('echo','a','You',1,'first',1,2),
            ('latest','a','You',1,'second',2,0),('other','b','You',1,'third',2,1);").unwrap();
        let jid = Jid::new("a");
        let echo = MessageId::new("echo");
        db.replace_message_id_with_status(&MessageId::new("temp"), &echo, MessageStatus::Sent)
            .unwrap();
        let rows = db.load_messages(&jid, 10).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].status, MessageStatus::Delivered);
        db.update_message_status(&echo, MessageStatus::Read)
            .unwrap();
        assert_eq!(
            db.chat_row(&jid).unwrap().unwrap().last_status,
            MessageStatus::Pending
        );
        assert!(
            db.replace_message_id_with_status(
                &MessageId::new("latest"),
                &MessageId::new("other"),
                MessageStatus::Sent
            )
            .is_err()
        );
        assert_eq!(db.load_messages(&jid, 10).unwrap()[1].id.as_str(), "latest");
    }

    #[test]
    fn upgrades_v4_without_losing_chats() {
        let path = std::env::temp_dir().join(format!("rustwisp-v4-{}.db", std::process::id()));
        let jid = Jid::new("example@g.us");
        {
            let store = LocalStore::open(&path).unwrap();
            store
                .upsert_history_chat(&jid, "Family", 3, "Hello", 100, true, false, 0)
                .unwrap();
            store
                .conn
                .execute_batch(
                    "ALTER TABLE chats DROP COLUMN last_sender;
                 ALTER TABLE channels DROP COLUMN last_preview;
                 ALTER TABLE channels DROP COLUMN last_ts;
                 ALTER TABLE channels DROP COLUMN unread_count;
                 ALTER TABLE contact_directory DROP COLUMN username;
                 PRAGMA user_version = 4;",
                )
                .unwrap();
        }
        for _ in 0..2 {
            let store = LocalStore::open(&path).unwrap();
            let chats = store.list_chats().unwrap();
            assert_eq!(chats.len(), 1);
            assert_eq!(chats[0].jid, jid);
            assert_eq!(chats[0].unread, 3);
            assert!(chats[0].pinned);
            store
                .conn
                .prepare("SELECT last_preview, last_ts, unread_count FROM channels")
                .unwrap();
            store
                .conn
                .prepare("SELECT username FROM contact_directory")
                .unwrap();
        }
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn older_history_cannot_replace_a_newer_preview() {
        let store = LocalStore::open(Path::new(":memory:")).unwrap();
        let jid = Jid::new("example@g.us");
        store
            .upsert_history_chat(&jid, "Group", 2, "Latest", 200, true, false, 0)
            .unwrap();
        store
            .upsert_history_chat(&jid, "Group", 0, "Older", 100, false, false, 0)
            .unwrap();
        let row = store.list_chats().unwrap().remove(0);
        assert_eq!(row.last_ts, 200);
        assert_eq!(row.last_preview, "Latest");
        assert_eq!(row.unread, 2);
    }

    #[test]
    fn favorite_survives_missing_file_and_recent_updates() {
        let store = LocalStore::open(Path::new(":memory:")).unwrap();
        store.set_synced_sticker_favorite("example", true).unwrap();
        let missing = store.list_synced_stickers(1).pop().unwrap();
        assert!(missing.is_favorite && missing.local_path.as_os_str().is_empty());
        let mut row = missing;
        row.local_path = PathBuf::from("example.webp");
        row.updated_at = 25;
        row.is_favorite = false;
        store.upsert_synced_sticker(&row).unwrap();
        assert!(store.list_synced_stickers(1)[0].is_favorite);
        store.set_synced_sticker_favorite("example", false).unwrap();
        let all = store.list_synced_stickers(10);
        assert_eq!(all.len(), 1);
        assert!(!all[0].is_favorite);
        assert_eq!(all[0].local_path, row.local_path);
        assert_eq!(all[0].updated_at, row.updated_at);
    }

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
        store
            .insert_message(&incoming, true)
            .expect("insert incoming");
        store
            .insert_message(&incoming, true)
            .expect("replay incoming");
        let chats_after = store.list_chats().expect("list chats");
        assert_eq!(chats_after[0].unread, 1);
        let mut duplicate = msg.clone();
        let original = "تقرير.2025.final.pdf";
        let att = duplicate.media.as_mut().unwrap();
        att.file_name = Some(original.to_owned());
        att.local_path = None;
        att.file_size = 0;
        duplicate.rich.original_document_name = true;
        duplicate.rich.doc_page_count = 13;
        duplicate.rich.download_meta = Some(crate::types::ViewOnceDownloadMeta {
            file_length: 245_760, ..Default::default()
        });
        assert!(!store.insert_live(&duplicate, true).unwrap());
        assert!(!store.insert_live(&msg, true).unwrap());
        let messages = store.load_messages(&chat, 10).unwrap();
        let doc = messages.iter().find(|m| m.id == msg.id).unwrap();
        let att = doc.media.as_ref().unwrap();
        assert_eq!(att.file_name.as_deref(), Some(original));
        assert_eq!(att.local_path, media.local_path);
        assert_eq!(att.file_size, media.file_size);
        assert_eq!(doc.rich.doc_page_count, 13);
        assert_eq!(doc.rich.download_meta.as_ref().unwrap().file_length, 245_760);
        let chats_after = store.list_chats().unwrap();
        assert_eq!(chats_after[0].unread, 1);
        assert_eq!(chats_after[0].last_preview, "Got it");
        store
            .apply_message_edit(&incoming.id, "Updated text")
            .unwrap();
        let indexed = || {
            store
                .conn
                .query_row(
                    "SELECT count(*) FROM messages_fts WHERE messages_fts MATCH 'Updated'",
                    [],
                    |r| r.get::<_, i64>(0),
                )
                .unwrap()
        };
        assert_eq!(indexed(), 1);
        store.rebuild_fts5_index();
        store.mark_message_deleted(&incoming.id).unwrap();
        assert_eq!(indexed(), 0);

        store.save_setting("theme", "light").expect("save theme");
        store
            .save_setting("read_receipts", "0")
            .expect("save read receipts");
        let settings = store.load_settings();
        assert_eq!(settings.theme, AppTheme::Light);
        assert!(!settings.read_receipts);
    }
}
