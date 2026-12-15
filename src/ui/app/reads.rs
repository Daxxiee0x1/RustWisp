use super::*;
use std::collections::VecDeque;

#[derive(Default)]
pub(super) struct ReadWindow {
    pending: VecDeque<(String, i64, String)>,
    pending_ids: HashSet<String>,
    pub(super) more_recent: bool,
    pub(super) above_bottom: bool,
    pub(super) generation: u64,
}

impl ReadWindow {
    fn advance(&mut self, store: &LocalStore, jid: &Jid, visible: Vec<String>)
        -> rusqlite::Result<Option<(i64, Vec<(String, i64, String)>)>>
    {
        if self.pending.is_empty() { return Ok(None); }
        let ids: Vec<_> = visible.into_iter().filter(|id| self.pending_ids.contains(id)).collect();
        if ids.is_empty() { return Ok(None); }
        let count = store.read_messages(jid, &ids)?;
        for id in &ids { self.pending_ids.remove(id); }
        let mut batch = Vec::with_capacity(ids.len());
        self.pending.retain(|entry| {
            if self.pending_ids.contains(&entry.0) { return true; }
            batch.push(entry.clone());
            false
        });
        Ok(Some((count, batch)))
    }
}

impl WaGpuiApp {
    pub(super) fn reload_reads(&mut self, jid: &Jid, opened: bool) {
        let other = self.other.selected_jid.as_ref() == Some(jid);
        if !other && self.selected_jid.as_ref() != Some(jid) { return; }
        let state = if other { &mut self.other.reads } else { &mut self.reads };
        state.generation = state.generation.wrapping_add(1);
        if opened {
            state.more_recent = false;
            state.above_bottom = false;
        }
        match self.store.pending_reads(jid) {
            Ok(pending) => state.pending = pending.into(),
            Err(e) => {
                state.pending.clear();
                self.notice_banner = Some(format!("Could not load unread messages: {e}"));
            }
        }
        state.pending_ids = state.pending.iter().map(|row| row.0.clone()).collect();
        self.sync_divider(other);
    }

    pub(super) fn append_recent(&mut self, other: bool, jid: &Jid) -> bool {
        let (state, messages, list) = if other {
            (&mut self.other.reads, &mut self.other.messages, &self.other.message_list_state)
        } else {
            (&mut self.reads, &mut self.messages, &self.message_list_state)
        };
        if !state.more_recent { return false; }
        let Some(last) = messages.last() else { return false; };
        match self.store.forward_page(jid, Some(&last.id), MESSAGE_PAGE_SIZE) {
            Ok((rows, more)) => {
                state.more_recent = more;
                let end = messages.len();
                let anchor = list.logical_scroll_top();
                list.splice(end..end, rows.len());
                messages.extend(rows);
                list.scroll_to(anchor);
                true
            }
            Err(e) => {
                self.notice_banner = Some(format!("Could not load newer messages: {e}"));
                false
            }
        }
    }

    pub(super) fn add_pending_read(&mut self, row: &MessageRow) {
        if !self.reads.pending_ids.insert(row.id.as_str().to_owned()) { return; }
        let index = self.reads.pending.partition_point(|(_, ts, _)| *ts <= row.ts);
        self.reads.pending.insert(index, (row.id.as_str().to_owned(), row.ts, row.sender.clone()));
        self.sync_divider(false);
    }

    fn sync_divider(&mut self, other: bool) {
        let (state, id, count, messages, list) = if other {
            (&self.other.reads, &mut self.other.unread_divider_msg_id,
                &mut self.other.unread_divider_count, &self.other.messages, &self.other.message_list_state)
        } else {
            (&self.reads, &mut self.unread_divider_msg_id,
                &mut self.unread_divider_count, &self.messages, &self.message_list_state)
        };
        let first = state.pending.front().map(|item| &item.0);
        *count = state.pending.len() as i64;
        if first == id.as_ref() { return; }
        let old = std::mem::replace(id, first.cloned());
        let anchor = list.logical_scroll_top();
        for key in old.iter().chain(id.iter()) {
            if let Some(ix) = messages.iter().position(|m| m.id.as_str() == key)
                && ix < list.item_count()
            {
                list.splice(ix..ix+1, 1);
                if ix == anchor.item_ix { list.scroll_to(anchor); }
            }
        }
    }

    pub(super) fn can_read(&self, other: bool) -> bool {
        self.window_active && !self.drawer_covers_chat && !self.app_locked && !self.show_narrow_sidebar
            && self.active_tab == SidebarTab::Chats && !(other && self.compact_split)
            && !self.directory.open && self.active_call.is_none() && self.incoming_call.is_none()
            && self.inline_modal == InlineModal::None && self.lightbox_path.is_none() && self.once_media.is_none()
            && self.file_preview.is_none() && self.sticker_preview.is_none()
            && !self.show_media_composer && !self.show_account_switcher
            && !(if other { self.other.show_picker } else { self.show_picker })
    }

    pub(super) fn mark_visible_read(&mut self, other: bool, jid: &Jid, ids: Vec<String>) -> bool {
        if ids.is_empty() || !self.can_read(other) { return false; }
        let chat = self.chats.iter_mut().find(|c| &c.jid == jid);
        if chat.as_ref().map_or_else(
            || !matches!(self.store.chat_row(jid), Ok(Some(c)) if !c.locked),
            |c| c.locked,
        ) { return false; }
        let state = if other { &mut self.other.reads } else { &mut self.reads };
        let (remaining, batch) = match state.advance(&self.store, jid, ids) {
            Ok(Some(result)) => result,
            Ok(None) => return false,
            Err(e) => {
                self.notice_banner = Some(format!("Could not persist read state: {e}"));
                return false;
            }
        };
        if let Some(chat) = chat { chat.unread = remaining; }
        self.sidebar_rows = None;
        self.sync_divider(other);
        self.refresh_tray_unread();
        let cmd = WaCommand::VisibleReads {
            chat_jid: jid.clone(), batch, complete: remaining == 0,
            self_only: !self.settings.read_receipts,
        };
        if let Err(e) = self.cmd_tx.try_send(cmd) {
            self.notice_banner = Some(format!("Read locally. Receipt queue unavailable: {e}"));
        }
        true
    }

    pub(crate) fn mark_all_local_read(&mut self) {
        if let Err(e) = self.store.mark_all_read() {
            self.notice_banner = Some(format!("Could not mark chats read: {e}"));
            return;
        }
        for chat in &mut self.chats { chat.unread = 0; }
        self.sidebar_rows = None;
        for jid in [self.selected_jid.clone(), self.other.selected_jid.clone()].into_iter().flatten() {
            self.reload_reads(&jid, false);
        }
        self.refresh_tray_unread();
    }
}
