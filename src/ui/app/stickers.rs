use super::*;

#[derive(PartialEq, Eq, Clone, Copy, Debug)]
pub(crate) enum StickerTab {
    Recent,
    Favorites,
    Love,
    Greetings,
    Happy,
    Sad,
    Angry,
    Celebrate,
    Packs,
}

impl StickerTab {
    pub(crate) fn term(self) -> &'static str {
        match self {
            Self::Love => "love",
            Self::Greetings => "hello",
            Self::Happy => "happy",
            Self::Sad => "sad",
            Self::Angry => "angry",
            Self::Celebrate => "birthday",
            _ => "",
        }
    }
}

pub(crate) struct StickerBrowser {
    pub(crate) emoji_scroll: gpui::ScrollHandle,
    pub tab: StickerTab,
    pub search: Entity<TextInput>,
    pub(crate) visible: HashSet<PathBuf>,
    pub(super) pending: Option<HashSet<PathBuf>>,
    pub(crate) remote: Vec<PathBuf>,
    pub(crate) loading: bool,
    pub(crate) more: Option<usize>,
    pub(crate) request: u64,
    pub(crate) status: Option<String>,
}

impl StickerBrowser {
    pub(super) fn new(search: Entity<TextInput>) -> Self {
        Self {
            emoji_scroll: gpui::ScrollHandle::new(),
            tab: StickerTab::Recent,
            search,
            visible: HashSet::new(),
            pending: None,
            remote: Vec::new(),
            loading: false,
            more: None,
            request: 0,
            status: None,
        }
    }

    pub(crate) fn reset_results(&mut self) {
        self.visible.clear();
        self.pending = None;
        self.remote.clear();
        self.more = None;
        self.status = None;
        self.request = self.request.wrapping_add(1);
        self.loading = false;
    }
}

impl WaGpuiApp {
    pub(crate) fn search_stickers(&mut self, offset: usize, cx: &mut Context<Self>) {
        let Some(chat) = self.selected_jid.clone() else { return; };
        let browser = &mut self.browser;
        if browser.loading { return; }
        let text = browser.search.read(cx).value().trim();
        let query = format!("{} {text}", browser.tab.term()).trim().to_owned();
        if query.is_empty() || matches!(browser.tab, StickerTab::Packs | StickerTab::Favorites) { return; }
        if offset == 0 { browser.reset_results(); }
        if self.link_status != LinkStatus::Connected {
            browser.status = Some("Reconnect to search GIPHY. Local stickers are still available.".into());
            cx.notify();
            return;
        }
        browser.request = browser.request.wrapping_add(1);
        let request = browser.request;
        browser.loading = self.cmd_tx.try_send(WaCommand::SearchStickers {
            chat: chat.clone(), request, query, offset,
            api_key: self.settings.gif_api_key.clone(),
            // The startup scanner imports top-level WebPs into the local library.
            // Search hits are not recents until explicitly saved or sent.
            directory: self.paths.stickers_dir.join("search"),
        }).is_ok();
        browser.status = (!browser.loading).then(|| "Search unavailable. Try again.".to_owned());
        if browser.loading {
            // Also handle a disconnected bridge that never delivers a result.
            cx.spawn(async move |weak, cx| {
                cx.background_executor().timer(Duration::from_secs(40)).await;
                let _ = weak.update(cx, |app, cx| {
                    let browser = if app.selected_jid.as_ref() == Some(&chat) {
                        &mut app.browser
                    } else if app.other.selected_jid.as_ref() == Some(&chat) {
                        &mut app.other.browser
                    } else { return; };
                    if browser.request == request && browser.loading {
                        browser.loading = false;
                        browser.status = Some("Search timed out. Press Enter to retry.".into());
                        cx.notify();
                    }
                });
            }).detach();
        }
        cx.notify();
    }

    pub(crate) fn missing_sticker(&self, path: &Path) -> bool {
        self.image_queue.failed.contains(path)
    }

    pub(crate) fn retry_sticker(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        self.image_queue.failed.remove(&path);
        self.anim_cache.forget(&path);
        self.decode_image_async(path, Some(224), cx);
        self.refresh_stickers(cx);
        cx.notify();
    }

    // uniform_list measures a sample row first; only use the final viewport from this pass.
    pub(crate) fn picker_range(
        &mut self,
        jid: &Jid,
        paths: HashSet<PathBuf>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let browser = if self.selected_jid.as_ref() == Some(jid) {
            &mut self.browser
        } else if self.other.selected_jid.as_ref() == Some(jid) {
            &mut self.other.browser
        } else {
            return;
        };
        if browser.pending.replace(paths).is_some() {
            return;
        }
        let target = jid.clone();
        cx.defer_in(window, move |app, _, cx| {
            let browser = if app.selected_jid.as_ref() == Some(&target) {
                &mut app.browser
            } else if app.other.selected_jid.as_ref() == Some(&target) {
                &mut app.other.browser
            } else {
                return;
            };
            let Some(next) = browser.pending.take() else {
                return;
            };
            if next != browser.visible {
                browser.visible = next;
                app.refresh_stickers(cx);
            }
        });
    }

    fn sticker_layer_hidden(&self) -> bool {
        self.active_tab != SidebarTab::Chats || self.show_narrow_sidebar
            || !self.window_active || self.app_locked || self.file_preview.is_some()
            || self.once_media.is_some() || self.drawer_covers_chat
            || self.lightbox_path.is_some() || self.inline_modal != InlineModal::None
    }

    pub(crate) fn refresh_stickers(&mut self, cx: &mut Context<Self>) {
        let mut visible = self.timeline_stickers.clone();
        if self.sticker_layer_hidden() {
            visible.clear();
        } else {
            let mut previews = HashSet::new();
            for side in [PaneId::Primary, PaneId::Secondary] {
                let pane = self.pane_view(side);
                if pane.show_picker
                    && pane.picker_mode == PickerMode::Stickers
                    && (!self.compact_split || side.is_focused(self.right_focused))
                {
                    previews.extend(pane.browser.visible.iter().cloned());
                }
            }
            if let Some((path, _, _)) = &self.sticker_preview {
                visible.clear();
                previews.clear();
                previews.insert(path.clone());
            }
            for path in previews {
                if !self.media_images.contains_key(&path) {
                    self.decode_image_async(path.clone(), Some(224), cx);
                }
                visible.insert(path);
            }
        }
        if self.settings.reduced_motion
            || (self.privacy_blur.enabled && self.privacy_blur.blur_media)
        {
            visible.clear();
        }
        self.update_stickers(visible, cx);
    }

    pub(super) fn sync_picker_visibility(&mut self, cx: &mut Context<Self>) {
        let covered = self.sticker_layer_hidden();
        let visibility_changed = self.stickers_covered != covered;
        self.stickers_covered = covered;
        let mut changed = false;
        if !self.show_picker || self.picker_mode != PickerMode::Stickers {
            changed |= !self.browser.visible.is_empty();
            self.browser.visible.clear();
            self.browser.pending = None;
        }
        if !self.other.show_picker
            || self.other.picker_mode != PickerMode::Stickers
            || self.compact_split
        {
            changed |= !self.other.browser.visible.is_empty();
            self.other.browser.visible.clear();
            self.other.browser.pending = None;
        }
        let preview = self
            .sticker_preview
            .as_ref()
            .map(|(path, _, _)| path.clone());
        if visibility_changed || changed || preview != self.last_preview {
            self.last_preview = preview;
            self.refresh_stickers(cx);
        }
    }

    pub(crate) fn preview_sticker(&mut self, path: PathBuf, chat: Jid, cx: &mut Context<Self>) {
        self.sticker_serial = self.sticker_serial.wrapping_add(1);
        let request = self.sticker_serial;
        self.sticker_preview = Some((path.clone(), String::new(), chat.clone()));
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let (path, hash) = cx.background_executor().spawn(async move {
                let hash = crate::sticker::original(&path).map(|(hash, _)| hash);
                (path, hash)
            }).await;
            let _ = weak.update(cx, |app, cx| {
                if request != app.sticker_serial { return; }
                let Some((current, identity, target)) = &mut app.sticker_preview else { return };
                if *target != chat || *current != path { return; }
                if let Some(hash) = hash {
                    *identity = hash;
                } else {
                    app.sticker_preview = None;
                    app.notice_banner = Some("Sticker unavailable. Retry the download.".into());
                }
                cx.notify();
            });
        }).detach();
    }

    pub(crate) fn sticker_action(
        &mut self,
        path: PathBuf,
        target: Jid,
        favorite: Option<bool>,
        cx: &mut Context<Self>,
    ) {
        if self.sticker_busy {
            return;
        }
        self.sticker_busy = true;
        let serial = self.sticker_serial;
        let epoch = self.session_epoch;
        cx.spawn(async move |weak, cx| {
            let (path, data) = cx
                .background_executor()
                .spawn(async move {
                    let data = crate::sticker::original(&path);
                    (path, data)
                })
                .await;
            let _ = weak.update(cx, |app, cx| {
                app.sticker_busy = false;
                cx.notify();
                if epoch != app.session_epoch || app.app_locked || app.active_tab != SidebarTab::Chats
                    || app.sticker_serial != serial || app.selected_jid.as_ref() != Some(&target) {
                    return;
                }
                let Some((hash, bytes)) = data else {
                    app.notice_banner =
                        Some("Sticker unavailable. Reload its pack or sync it again.".into());
                    return;
                };
                if favorite.is_some() && (app.sticker_serial != serial ||
                    !app.sticker_preview.as_ref().is_some_and(|(p, id, j)| p == &path && id == &hash && j == &target)) {
                    return;
                }
                let existing = app
                    .synced_stickers
                    .iter()
                    .find(|s| s.filehash == hash);
                let selected =
                    favorite.unwrap_or_else(|| app.favorite_sticker_hashes.contains(&hash));
                let item = SyncedStickerItem {
                    local_path: path.clone(),
                    filehash: hash.clone(),
                    is_favorite: selected,
                    updated_at: if favorite.is_some() {
                        existing.map_or(0, |s| s.updated_at)
                    } else {
                        now_unix_secs()
                    },
                };
                if let Some(value) = favorite {
                    if let Err(e) = app.store.write_batch(|| {
                        app.store.upsert_synced_sticker(&item)?;
                        app.store.set_synced_sticker_favorite(&hash, value)
                    }) {
                        app.notice_banner = Some(format!("Could not save favorite: {e}"));
                        return;
                    }
                    app.sticker_overrides.insert(hash.clone(), value);
                    if value {
                        app.favorite_sticker_hashes.insert(hash.clone());
                    } else {
                        app.favorite_sticker_hashes.remove(&hash);
                    }
                    if let Some((current, identity, _)) = &mut app.sticker_preview
                        && *current == path
                    {
                        *identity = hash.clone();
                    }
                    if app
                        .cmd_tx
                        .try_send(WaCommand::SyncFavoriteSticker {
                            filehash: hash.clone(),
                            is_favorite: value,
                        })
                        .is_err()
                    {
                        app.notice_banner =
                            Some("Saved locally. Favorite sync unavailable.".into());
                    }
                } else {
                    if app.selected_jid.as_ref() != Some(&target)
                        && app.other.selected_jid.as_ref() != Some(&target)
                    {
                        return;
                    }
                    if app.link_status != LinkStatus::Connected
                        || app
                            .cmd_tx
                            .try_send(WaCommand::SendSticker {
                                local_path: Some(path.clone()),
                                local_id: MessageId::new(format!("stk_{}", now_ms())),
                                chat_jid: target.clone(),
                                webp_bytes: bytes,
                            })
                            .is_err()
                    {
                        app.notice_banner =
                            Some("Sticker not queued. Reconnect or try again.".into());
                        return;
                    }
                    if app.selected_jid.as_ref() == Some(&target) {
                        app.show_picker = false;
                    } else {
                        app.other.show_picker = false;
                    }
                    app.sticker_preview = None;
                    app.refresh_stickers(cx);
                    return; // Recents are committed by StickerSent after server acknowledgement.
                }
                app.synced_stickers
                    .retain(|s| s.local_path != path && s.filehash != hash);
                app.synced_stickers.insert(0, item);
                app.synced_stickers
                    .sort_by_key(|s| std::cmp::Reverse(s.updated_at));
            });
        })
        .detach();
    }
}
