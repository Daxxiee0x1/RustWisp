use super::*;
use crate::anim_media::{DecodedAnimation, decode_animated_frames};
use crate::types::BlurStrength;
use crate::memory::{MIB, RasterPermit};

#[derive(Clone, PartialEq, Eq, Hash)]
enum Key {
    Avatar(String),
    StatusThumb(PathBuf),
    Media(PathBuf, u32),
    Sticker(PathBuf),
    BlurAvatar(String),
    BlurMedia(PathBuf),
}

struct Job {
    key: Key,
    bytes: Vec<u8>,
}

#[derive(Default)]
pub(super) struct ImageQueue {
    pending: VecDeque<Job>,
    pending_bytes: usize,
    keys: HashSet<Key>,
    active: usize,
    stale: HashSet<Key>,
    sizes: HashMap<PathBuf, u32>,
    status_thumbs: HashMap<PathBuf, Option<Arc<RenderImage>>>,
    strength: Option<BlurStrength>,
    pub(super) visible: HashSet<PathBuf>,
    pub(super) timeline: HashSet<PathBuf>,
    idle_trim: Option<gpui::Task<()>>,
    pub(super) failed: HashSet<PathBuf>,
}

impl ImageQueue {
    pub(super) fn decode_state(&self, path: &Path) -> &'static str {
        let matches_path = |key: &Key| matches!(key, Key::Media(p, _) if p == path);
        if self.pending.iter().any(|j| matches_path(&j.key)) { "Queued" }
        else if self.keys.iter().any(matches_path) { "Decoding…" }
        else { "Open preview" }
    }

    fn push(&mut self, key: Key, bytes: Vec<u8>) {
        if self.pending_bytes + bytes.len() <= 8 * MIB
            && self.keys.len() < 512
            && self.keys.insert(key.clone())
        {
            self.pending_bytes += bytes.len();
            let job = Job { key, bytes };
            if matches!(job.key, Key::Media(..) | Key::Sticker(_)) {
                self.pending.push_front(job);
            } else {
                self.pending.push_back(job);
            }
        }
    }
}

impl WaGpuiApp {
    pub(super) fn trim_old_jobs(&mut self, previous: &HashSet<PathBuf>) {
        let queue = &mut self.image_queue;
        queue.pending.retain(|job| {
            if let Key::Media(path, edge) = &job.key
                && *edge <= 640
                && previous.contains(path) && !queue.timeline.contains(path)
                && !queue.visible.contains(path)
            {
                queue.keys.remove(&job.key);
                queue.stale.remove(&job.key);
                return false;
            }
            true
        });
        // An already decoded photo is also a cache hit when revisiting the chat.
        for path in &queue.timeline {
            if let Some(index) = self.media_image_order.iter().position(|p| p == path) {
                self.media_image_order.remove(index);
                self.media_image_order.push_back(path.clone());
            }
        }
    }

    pub(super) fn schedule_idle_trim(&mut self, cx: &mut Context<Self>) {
        let delay = Duration::from_secs(if self.window_active { 45 } else { 6 });
        self.image_queue.idle_trim = Some(cx.spawn(async move |weak, cx| {
            cx.background_executor().timer(delay).await;
            let _ = weak.update(cx, |app, cx| {
                app.trim_image_cache(true);
                app.groups.retain_active(app.selected_jid.as_ref(), app.other.selected_jid.as_ref());
                app.audio_peaks_cache.retain(|id, _| app.playing_audio_id.as_ref() == Some(id));
                if !app.window_active || app.app_locked {
                    app.gifs_loaded.clear();
                    emoji_sprites::trim_to_core();
                }
                app.store.shrink_memory();
                cx.notify();
            });
        }));
    }

    fn trim_image_cache(&mut self, idle: bool) {
        let hidden = !self.window_active || self.app_locked;
        let pressure = self.attachment_busy || crate::memory::under_pressure();
        let budget = crate::memory::cache_target(
            idle || hidden, pressure, self.lightbox_path.is_some(), cfg!(feature = "low-ram"),
        );
        if idle || pressure {
            self.anim_cache.trim_inactive(&self.image_queue.visible);
        }
        let animations = self.anim_cache.bytes();
        let cost = |image: &Arc<RenderImage>| image.as_bytes(0).map_or(0, <[u8]>::len);
        let mut media: usize = self.media_images.values().chain(self.blurred_media.values()).map(cost).sum();
        let mut avatars: usize = self.avatars.values().chain(self.blurred_avatars.values()).map(cost).sum();
        let thumbs = &mut self.image_queue.status_thumbs;
        if (idle || pressure) && self.active_tab != SidebarTab::Status {
            self.retired_preview_images.extend(thumbs.drain().filter_map(|(_, image)| image));
        }
        let thumb_bytes: usize = thumbs.values().flatten().map(cost).sum();
        let avatar_limit = (budget / 5).min(8 * MIB);
        while avatars > avatar_limit || self.avatar_order.len() > MAX_CACHED_AVATARS {
            let Some(old) = self.avatar_order.pop_front() else { break };
            for image in [self.avatars.remove(&old), self.blurred_avatars.remove(&old)].into_iter().flatten() {
                avatars = avatars.saturating_sub(cost(&image));
                self.retired_preview_images.push(image);
            }
        }
        let remaining = budget.saturating_sub(avatars + animations + thumb_bytes);
        let editor = self.staged_files.get(self.media_composer_idx).filter(|_| self.show_media_composer);
        let other_editor = self.other.staged_files.get(self.other.media_composer_idx)
            .filter(|_| self.other.show_media_composer);
        let status = self.selected_status_id.as_ref()
            .and_then(|id| self.status_updates.iter().find(|item| &item.id == id))
            .and_then(|item| item.media.as_ref());
        while self.media_image_order.len() > MAX_CACHED_MEDIA_IMAGES || media > remaining || idle {
            let victim = self.media_image_order.iter().position(|path| {
                !(self.image_queue.visible.contains(path)
                    || (!hidden && self.active_tab == SidebarTab::Chats && self.image_queue.timeline.contains(path))
                    || self.lightbox_path.as_ref() == Some(path)
                    || editor.is_some_and(|item| &*item.path == path)
                    || other_editor.is_some_and(|item| &*item.path == path)
                    || status.is_some_and(|item| item.local_path.as_ref() == Some(path) || item.thumb_path.as_ref() == Some(path)))
            });
            let Some(old) = victim.and_then(|i| self.media_image_order.remove(i)) else { break };
            for image in [self.media_images.remove(&old), self.blurred_media.remove(&old)].into_iter().flatten() {
                media = media.saturating_sub(cost(&image));
                self.retired_preview_images.push(image);
            }
            self.image_queue.sizes.remove(&old);
        }
        crate::profile::gauge("avatar_bytes", avatars);
        crate::profile::gauge("media_bytes", media);
        crate::profile::gauge("raster_cache_bytes", avatars + media + animations + thumb_bytes);
    }

    pub(crate) fn edit_attachment(&mut self, index: usize, edit: AttachmentEdit, cx: &mut Context<Self>) {
        if self.attachment_busy || self.app_locked || !self.show_media_composer { return; }
        let Some(chat) = self.selected_jid.clone() else { return; };
        let Some(item) = self.staged_files.get(index) else { return; };
        if item.as_document || !crate::types::is_image_extension(&item.path) { return; }
        let mut history = item.history.clone();
        let sticker = matches!(edit, AttachmentEdit::Sticker);
        let applying = matches!(edit, AttachmentEdit::Apply(_));
        match edit {
            AttachmentEdit::Apply(op) => history.push(op),
            AttachmentEdit::Undo => {
                if !history.undo() { return; }
            }
            AttachmentEdit::Redo => {
                if !history.redo() { return; }
            }
            AttachmentEdit::Sticker => {}
        }
        let input = item.path.clone();
        let current = input.clone();
        let original = item.original.clone();
        let directory = self.paths.media_dir.clone();
        let generation = self.preview_generation;
        self.attachment_busy = true;
        self.trim_image_cache(false);
        cx.notify();
        enum Edited {
            File(UploadPath, Arc<RenderImage>, image_editor::EditHistory),
            Sticker(Vec<u8>),
        }
        let edge = crate::media_cache::EDITOR_MAX_EDGE;
        cx.spawn(async move |weak, cx| {
            let result = cx.background_executor().spawn(async move {
                let _raster = RasterPermit::for_file(if applying { &current } else { &original }, 3);
                if sticker {
                    return crate::media_cache::encode_webp_sticker(&current, &[]).map(Edited::Sticker);
                }
                // New strokes use the last lossless result. Undo/redo replay the original,
                // never the scaled texture or a stack of full-size bitmap snapshots.
                let ops = history.operations();
                let rgba = if applying {
                    image_editor::render_edited_rgba(&current, &ops[ops.len() - 1..])?
                } else {
                    image_editor::render_edited_rgba(&original, ops)?
                };
                let output = if ops.is_empty() {
                    original
                } else {
                    UploadPath::edited_png(&directory, &rgba)?
                };
                let frame = gpui_image::render_preview(image::DynamicImage::ImageRgba8(rgba), Some(edge))
                    .ok_or_else(|| anyhow::anyhow!("Could not render edited image"))?;
                Ok(Edited::File(output, frame, history))
            }).await;
            let _ = weak.update(cx, |app, cx| {
                app.attachment_busy = false;
                cx.notify();
                if app.preview_generation != generation || app.selected_jid.as_ref() != Some(&chat)
                    || app.app_locked || !app.show_media_composer || app.active_tab != SidebarTab::Chats
                    || !app.staged_files.get(index).is_some_and(|slot| slot.path.same_file(&input)) { return; }
                match result {
                    Ok(Edited::File(path, frame, history)) => {
                        app.invalidate_image(&input);
                        let key = Key::Media(path.to_path_buf(), edge);
                        let slot = &mut app.staged_files[index];
                        slot.path = path;
                        slot.history = history;
                        slot.drag = Default::default();
                        if slot.tool == EditTool::Crop {
                            slot.tool = EditTool::None;
                        }
                        app.finish_image(key, Some(frame), None, None, app.privacy_blur.strength, cx);
                    }
                    Ok(Edited::Sticker(webp_bytes)) => {
                        if app.link_status != LinkStatus::Connected || app.cmd_tx.try_send(WaCommand::SendSticker {
                            local_path: None, local_id: MessageId::new(format!("stk_{}", now_ms())),
                            chat_jid: chat, webp_bytes,
                        }).is_err() {
                            app.notice_banner = Some("Sticker not queued. Reconnect or try again.".into());
                            return;
                        }
                        app.staged_files.remove(index);
                        app.select_attachment(index, cx);
                    }
                    Err(e) => app.notice_banner = Some(format!("Could not edit image: {e}")),
                }
            });
        }).detach();
    }

    // Re-downloads may replace a file at the same path while a worker is reading it.
    pub(super) fn invalidate_image(&mut self, path: &Path) {
        self.retired_preview_images.extend(self.media_images.remove(path));
        self.retired_preview_images.extend(self.blurred_media.remove(path));
        self.media_image_order.retain(|p| p != path);
        self.anim_cache.forget(path);
        let queue = &mut self.image_queue;
        queue.failed.remove(path);
        self.retired_preview_images.extend(queue.status_thumbs.remove(path).flatten());
        queue.sizes.remove(path);
        for key in &queue.keys {
            if matches!(key, Key::Media(p, _) | Key::Sticker(p) | Key::StatusThumb(p) if p == path) {
                queue.stale.insert(key.clone());
            }
        }
    }

    pub(crate) fn status_thumbnail(&self, path: &Path) -> Option<&Option<Arc<RenderImage>>> {
        self.image_queue.status_thumbs.get(path)
    }

    pub(super) fn queue_status_thumbnail(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if self.status_thumbnail(&path).is_none() {
            self.image_queue.push(Key::StatusThumb(path), Vec::new());
            self.run_images(cx);
        }
    }

    pub fn decode_image_async(
        &mut self,
        path: PathBuf,
        max_edge: Option<u32>,
        cx: &mut Context<Self>,
    ) {
        if self.image_queue.failed.contains(&path) {
            return;
        }
        let edge = max_edge.unwrap_or(1920);
        if self
            .image_queue
            .sizes
            .get(&path)
            .copied()
            .unwrap_or_default()
            < edge
        {
            self.image_queue.push(Key::Media(path, edge), Vec::new());
        }
        self.run_images(cx);
    }

    pub(super) fn queue_avatar(&mut self, jid: String, bytes: Vec<u8>, cx: &mut Context<Self>) {
        if bytes.len() > 2 * 1024 * 1024 {
            self.avatar_queue
                .finish(&jid, Some(crate::runtime::AvatarFailure::Temporary));
            self.pump_avatars();
        } else {
            let key = Key::Avatar(jid.clone());
            self.image_queue.push(key.clone(), bytes);
            if !self.image_queue.keys.contains(&key) {
                self.avatar_queue
                    .finish(&jid, Some(crate::runtime::AvatarFailure::Temporary));
                self.pump_avatars();
            }
            self.run_images(cx);
        }
    }

    pub(super) fn update_stickers(&mut self, visible: HashSet<PathBuf>, cx: &mut Context<Self>) {
        self.anim_cache.trim(&visible);
        self.image_queue.visible = visible;
        let queue = &mut self.image_queue;
        queue.pending.retain(|job| {
            if let Key::Sticker(path) = &job.key
                && !queue.visible.contains(path)
            {
                queue.stale.remove(&job.key);
                queue.keys.remove(&job.key);
                return false;
            }
            true
        });
        if self.window_active && !self.settings.reduced_motion && !self.app_locked {
            for path in self.image_queue.visible.clone() {
                if !self.anim_cache.has_entry(&path) {
                    self.image_queue.push(Key::Sticker(path), Vec::new());
                }
            }
        }
        self.run_images(cx);
        self.ensure_motion_loop_if_needed(cx);
    }

    pub(crate) fn sync_blurs(&mut self, cx: &mut Context<Self>) {
        let config = self.privacy_blur;
        let changed = self.image_queue.strength != Some(config.strength);
        if changed || !config.enabled || !config.blur_profile_pics {
            self.retired_preview_images.extend(self.blurred_avatars.drain().map(|(_, image)| image));
        }
        if changed || !config.enabled || !(config.blur_media || config.blur_media_gallery) {
            self.retired_preview_images.extend(self.blurred_media.drain().map(|(_, image)| image));
        }
        self.image_queue.strength = Some(config.strength);
        if config.enabled && config.blur_profile_pics {
            for key in self
                .avatars
                .keys()
                .filter(|k| !self.blurred_avatars.contains_key(*k))
            {
                self.image_queue
                    .push(Key::BlurAvatar(key.clone()), Vec::new());
            }
        }
        if config.enabled && (config.blur_media || config.blur_media_gallery) {
            for key in self
                .media_images
                .keys()
                .filter(|k| !self.blurred_media.contains_key(*k))
            {
                self.image_queue
                    .push(Key::BlurMedia(key.clone()), Vec::new());
            }
        }
        self.run_images(cx);
    }

    fn run_images(&mut self, cx: &mut Context<Self>) {
        while self.image_queue.active < 2 {
            let Some(Job { key, bytes }) = self.image_queue.pending.pop_front() else {
                break;
            };
            self.image_queue.pending_bytes -= bytes.len();
            let config = self.privacy_blur;
            let cached = match &key {
                Key::BlurMedia(k)
                    if config.enabled && (config.blur_media || config.blur_media_gallery) =>
                {
                    self.media_images.get(k).cloned()
                }
                Key::BlurAvatar(k) if config.enabled && config.blur_profile_pics => {
                    self.avatars.get(k).cloned()
                }
                Key::Sticker(k)
                    if !self.image_queue.visible.contains(k)
                        || self.settings.reduced_motion
                        || !self.window_active
                        || self.app_locked
                        || self.active_tab != SidebarTab::Chats =>
                {
                    self.image_queue.stale.remove(&key);
                    self.image_queue.keys.remove(&key);
                    continue;
                }
                _ => None,
            };
            if cached.is_none() && matches!(key, Key::BlurMedia(_) | Key::BlurAvatar(_)) {
                self.image_queue.keys.remove(&key);
                continue;
            }
            self.image_queue.active += 1;
            cx.spawn(async move |weak, cx| {
                let task = key.clone();
                let input = cached.clone();
                if let Key::Sticker(path) = &task
                    && path
                        .extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("mp4"))
                {
                    let path = path.clone();
                    let (path, player) = cx
                        .background_executor()
                        .spawn(async move {
                            let player =
                                InlineVideoPlayer::open(String::new(), path.clone(), true, 320)
                                    .ok();
                            (path, player)
                        })
                        .await;
                    let _ = weak.update(cx, |this, cx| {
                        this.image_queue.active -= 1;
                        this.image_queue.keys.remove(&key);
                        let stale = this.image_queue.stale.remove(&key);
                        if this.image_queue.visible.contains(&path) && !this.settings.reduced_motion
                            && this.window_active && !this.app_locked && this.active_tab == SidebarTab::Chats
                        {
                            if stale { this.image_queue.push(key, Vec::new()); }
                            else { this.anim_cache.insert_video(path, player); }
                        }
                        this.ensure_motion_loop_if_needed(cx);
                        this.run_images(cx);
                        cx.notify();
                    });
                    return;
                }
                let (img, anim) = cx
                    .background_executor()
                    .spawn(async move {
                        let _raster = match &task {
                            Key::Media(path, _) => RasterPermit::for_file(path, 2),
                            Key::Sticker(_) => RasterPermit::reserve(24 * MIB),
                            Key::BlurMedia(_) | Key::BlurAvatar(_) => RasterPermit::reserve(
                                input.as_ref().and_then(|im| im.as_bytes(0)).map_or(0, |b| b.len() * 3)
                            ),
                            _ => RasterPermit::reserve(4 * MIB),
                        };
                        let _timer = crate::profile::Timer::new(match task {
                            Key::Avatar(_) => "avatar",
                            Key::Sticker(_) => "sticker",
                            _ => "image_job",
                        });
                        match task {
                            Key::Avatar(_) => {
                                (gpui_image::circular_avatar_from_bytes(&bytes, 112), None)
                            }
                            Key::StatusThumb(path) => {
                                let thumb = std::fs::metadata(&path).ok()
                                    .filter(|meta| meta.len() <= 8 * 1024 * 1024)
                                    .and_then(|_| std::fs::read(path).ok())
                                    .and_then(|bytes| gpui_image::circular_avatar_from_bytes(&bytes, 96));
                                (thumb, None)
                            }
                            Key::Media(p, edge) => (gpui_image::from_path(&p, Some(edge)), None),
                            Key::Sticker(p) => (None, decode_animated_frames(&p)),
                            _ => (
                                input.and_then(|h| gpui_image::blur(&h, config.strength.image_sigma())),
                                None,
                            ),
                        }
                    })
                    .await;
                let _ = weak.update(cx, |this, cx| {
                    this.image_queue.active -= 1;
                    this.image_queue.keys.remove(&key);
                    this.finish_image(key, img, anim, cached, config.strength, cx);
                    this.run_images(cx);
                });
            })
            .detach();
        }
    }

    fn finish_image(
        &mut self,
        key: Key,
        img: Option<Arc<RenderImage>>,
        anim: Option<DecodedAnimation>,
        source: Option<Arc<RenderImage>>,
        strength: BlurStrength,
        cx: &mut Context<Self>,
    ) {
        if self.image_queue.stale.remove(&key) {
            self.image_queue.push(key, Vec::new());
            return;
        }
        if let Key::StatusThumb(path) = key {
            // Keep the square, masked rendition separate from the viewer's original.
            let thumbs = &mut self.image_queue.status_thumbs;
            if thumbs.len() >= 96 && let Some(old) = thumbs.keys().next().cloned() {
                self.retired_preview_images.extend(thumbs.remove(&old).flatten());
            }
            self.retired_preview_images.extend(thumbs.insert(path, img).flatten());
            self.trim_image_cache(false);
            cx.notify();
            return;
        }
        if let Key::Sticker(path) = key {
            if !self.image_queue.visible.contains(&path) || self.settings.reduced_motion
                || !self.window_active || self.app_locked || self.active_tab != SidebarTab::Chats { return; }
            self.anim_cache.insert(path, anim, cx);
            self.anim_cache.trim(&self.image_queue.visible);
            self.trim_image_cache(false);
            self.ensure_motion_loop_if_needed(cx);
            cx.notify();
            return;
        }
        if let Key::Avatar(jid) = &key {
            self.avatar_queue.finish(
                jid,
                img.is_none()
                    .then_some(crate::runtime::AvatarFailure::Temporary),
            );
            self.pump_avatars();
        }
        let Some(img) = img else {
            if let Key::Media(path, _) = key {
                if self.image_queue.failed.len() >= 512
                    && let Some(old) = self.image_queue.failed.iter().next().cloned()
                {
                    self.image_queue.failed.remove(&old);
                }
                self.image_queue.failed.insert(path);
                cx.notify();
            }
            return;
        };
        let config = self.privacy_blur;
        let current = |entry: Option<&Arc<RenderImage>>| {
            strength == config.strength
                && entry
                    .zip(source.as_ref())
                    .is_some_and(|(a, b)| Arc::ptr_eq(a, b))
        };
        let sidebar_only = if let Key::Avatar(jid) | Key::BlurAvatar(jid) = &key {
            self.active_tab == SidebarTab::Chats && self.right_drawer == RightDrawerMode::Closed
                && !self.directory.open && self.sidebar_surface.is_some()
                && [self.selected_jid.as_ref(), self.other.selected_jid.as_ref()].into_iter().flatten()
                    .all(|j| !j.as_str().ends_with("@g.us") && self.avatar_key(j.as_str()) != *jid)
                && !self.is_own_jid(jid)
        } else { false };
        match key {
            Key::Media(path, edge) => {
                if self.image_queue.sizes.get(&path).is_some_and(|n| *n > edge) {
                    return;
                }
                self.image_queue.failed.remove(&path);
                let size = img.size(0);
                for (messages, state) in [
                    (&mut self.messages, &self.message_list_state),
                    (&mut self.other.messages, &self.other.message_list_state),
                ] {
                    for (ix, message) in messages.iter_mut().enumerate() {
                        let Some(media) = &mut message.media else { continue; };
                        if media.kind != MediaKind::Image { continue; }
                        let full = media.local_path.as_ref() == Some(&path);
                        if !full && media.thumb_path.as_ref() != Some(&path) { continue; }
                        if full && (media.width.unwrap_or_default() == 0 || media.height.unwrap_or_default() == 0) {
                            media.width = Some(size.width.0 as u32);
                            media.height = Some(size.height.0 as u32);
                        }
                        let anchor = state.logical_scroll_top();
                        state.splice(ix..ix + 1, 1);
                        if anchor.item_ix == ix { state.scroll_to(anchor); }
                    }
                }
                self.media_image_order.retain(|p| p != &path);
                self.media_image_order.push_back(path.clone());
                self.retired_preview_images.extend(self.blurred_media.remove(&path));
                self.image_queue.sizes.insert(path.clone(), edge);
                self.retired_preview_images.extend(self.media_images.insert(path.clone(), img));
                if config.enabled && (config.blur_media || config.blur_media_gallery) {
                    self.image_queue.push(Key::BlurMedia(path), vec![]);
                }
            }
            Key::Avatar(jid) => {
                self.avatar_order.retain(|k| k != &jid);
                self.avatar_order.retain(|old| old != &jid);
                self.avatar_order.push_back(jid.clone());
                self.retired_preview_images.extend(self.blurred_avatars.remove(&jid));
                self.retired_preview_images.extend(self.avatars.insert(jid.clone(), img));
                if config.enabled && config.blur_profile_pics {
                    self.image_queue.push(Key::BlurAvatar(jid), vec![]);
                }
            }
            Key::BlurAvatar(k)
                if config.enabled && config.blur_profile_pics && current(self.avatars.get(&k)) =>
            {
                self.blurred_avatars.insert(k, img);
            }
            Key::BlurMedia(k)
                if config.enabled
                    && (config.blur_media || config.blur_media_gallery)
                    && current(self.media_images.get(&k)) =>
            {
                self.blurred_media.insert(k, img);
            }
            Key::BlurAvatar(_) | Key::BlurMedia(_) => {
                self.sync_blurs(cx);
                return;
            }
            Key::Sticker(_) | Key::StatusThumb(_) => unreachable!(),
        }
        self.trim_image_cache(false);
        if sidebar_only && self.retired_preview_images.is_empty() && let Some(sidebar) = &self.sidebar_surface {
            sidebar.update(cx, |_, cx| cx.notify());
            return;
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queue_coalesces_duplicates_and_separates_blur() {
        let mut queue = ImageQueue::default();
        for _ in 0..3 {
            queue.push(Key::Avatar("a".into()), vec![0; 4]);
            queue.push(Key::Media("p".into(), 640), vec![]);
            queue.push(Key::BlurMedia("p".into()), vec![]);
        }
        assert_eq!(queue.pending.len(), 3);
        assert_eq!(queue.pending_bytes, 4);
        assert!(matches!(
            queue.pending.front().unwrap().key,
            Key::Media(_, 640)
        ));
    }
}
