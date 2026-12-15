//! RustWisp — Native GPUI 0.2.2 application state, event pump and root view.
//!
//! The active profile owns its SQLite connection, session worker and media caches.

mod chat_settings;
mod images;
mod media_sync;
mod new_chat;
mod statuses;
mod stickers;
pub(crate) use stickers::{StickerBrowser, StickerTab};
mod panes;
mod reads;
mod once;
use once::OnceMedia;
use crate::runtime::{ChatLayout, DIVIDER, PaneId, RAIL};
pub(crate) use panes::PaneView;

pub(crate) fn chat_listener<E: ?Sized + 'static, F>(
    cx: &Context<WaGpuiApp>,
    target: &Jid,
    f: F,
) -> impl Fn(&E, &mut Window, &mut App) + 'static + use<E, F>
where
    F: Fn(&mut WaGpuiApp, &E, &mut Window, &mut Context<WaGpuiApp>) + 'static,
{
    let target = target.clone();
    let weak = cx.weak_entity();
    move |event, window, cx| {
        let _ = weak.update(cx, |this, cx| {
            if this.focus_chat(&target, cx) {
                f(this, event, window, cx);
            }
        });
    }
}

use crate::accounts::{AccountPaths, AccountRegistry};
use crate::anim_media::AnimatedMediaCache;
use crate::audio_engine::{self, ActiveAudioPlayer, NativeVoiceRecorder};
use crate::emoji_sprites;
use crate::file_preview::{self, FilePreviewState};
use crate::formatting;
use crate::gpui_image;
use crate::image_editor::{self, EditTool, ImageEditOp};
use crate::media_cache::UploadPath;
use crate::os_integration;
use crate::runtime::{Groups, Requests};
use crate::store::sqlite::{ChatRow, LocalStore, MessageRow, UnifiedChatRow};
use crate::tray::{SystemTrayHandle, TrayAction};
use crate::types::{
    AccountKind, ActiveCallState, AiModeItem, AppSettings, AutoReplyAudience, AutoReplySchedule,
    BotDirectoryItem, BotProfileDetail, BroadcastCampaignItem, BusinessCategoryItem, BusinessLabel,
    CallLogEntry, CartItem, CatalogCollection, CatalogProduct, ChannelCategoryPreview,
    ChannelEnforcementItem, ChannelItem, ChannelPost, ChatActivityKind, ChatAssignmentItem,
    ChatColorTheme, CommunityItem, CommunitySubgroupItem, ContactNote, ContactPresence,
    ContactRecord, CrmCustomerProfile, CtwaAdPageItem, CtwaReachEstimate, CustomChatList,
    DirectoryChannelItem, EmojiCategory, EmojiSkinTone, GroupInfoData, GroupJoinRequest,
    IncomingCallOffer, InteractiveReplyKind, Jid, MediaKind, MessageDirection, MessageId,
    MessageReceiptEntry, MessageStatus, OrderSummary, PrivacyBlurConfig, PrivacyBlurField,
    QuickReply, ReplyQuote, ReportedGroupMessageItem, RevokedArchiveEntry, RichMessagePayload,
    ScheduledMessage, SettingsSection, SharableEventItem, SmartReplySuggestion,
    StatusFont, StatusUpdateItem, SuperSearchHit, SyncedStickerItem, TeamInviteItem,
};
use crate::ui::canvas_fx;
use crate::ui::chat_list::render_chat_list_pane;
use crate::ui::ecosystem_views::{
    render_advertise_view, render_broadcast_view, render_business_suite_view, render_calls_view,
    render_channels_view, render_communities_view, render_meta_ai_and_events_view,
    render_starred_view,
};
use crate::ui::message_view::render_message_row;
use crate::ui::modals::{render_active_modal, render_app_lock_overlay};
use crate::ui::overlays::{
    render_account_switcher_overlay, render_attach_popover, render_auth_screen,
    render_call_overlay, render_chat_list_menu_overlay, render_context_menu_overlay,
    render_docked_picker, render_file_dropzone_overlay, render_file_preview_overlay,
    render_header_menu_overlay, render_lightbox_overlay, render_media_composer_overlay,
    render_message_actions_overlay, render_privacy_blur_popover, render_sticker_preview_overlay,
    render_video_pip_overlay,
};
use crate::ui::power_features_view::render_power_features_view;
use crate::ui::right_drawer::render_right_drawer;
use crate::ui::settings_view::render_settings_view;
use crate::ui::status_view::{render_status_split_view, render_status_viewer_card};
use crate::ui::text_input::{ImagePaste, TextInput, TextInputEvent};
use crate::ui::theme::{Palette, system_font_family};
use crate::video_engine::InlineVideoPlayer;
use crate::wa_bridge::{GifItem, WaCommand, WaEvent};
use gpui::{
    AnyElement, App, Context, Entity, ExternalPaths, FocusHandle, Focusable, IntoElement,
    KeyBinding, ListAlignment, ListState, ObjectFit, Pixels, Point, Render, RenderImage,
    SharedString, Styled, StyledImage, Window, actions, div, img, list, prelude::*, px, svg,
};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::mpsc;

const MESSAGE_PAGE_SIZE: usize = 80;
const MAX_CACHED_AVATARS: usize = 180;
const MAX_CACHED_MEDIA_IMAGES: usize = 160;

pub(crate) fn person_avatar(jid: &str, size: f32, pal: Palette) -> AnyElement {
    let tones = [
        (0x362d20, 0xffce72), (0x092e3a, 0x58c2e6), (0x372620, 0xe5a988),
        (0x381929, 0xff739c), (0x1b332a, 0x82d6a9), (0x2a2442, 0xb7a3ff),
    ];
    let seed = jid.bytes().fold(0_usize, |v, b| v.wrapping_mul(31).wrapping_add(b as usize));
    let (bg, fg) = tones[seed % tones.len()];
    let symbol = if jid.ends_with("@g.us") { "icons/communities.svg" } else { "icons/person.svg" };
    div().size(px(size)).rounded_full().flex_shrink_0().flex().items_center().justify_center()
        .bg(if pal.is_dark { gpui::rgb(bg) } else { gpui::rgb(fg) })
        .child(svg().path(symbol).size(px(size * 0.46))
            .text_color(if pal.is_dark { gpui::rgb(fg) } else { gpui::rgb(bg) }))
        .into_any_element()
}

actions!(
    rustwisp_app,
    [
        TogglePrivacyBlurShortcut,
        OpenInChatSearch,
        OpenPowerSearchShortcut,
        NewChatShortcut,
        ArchiveActiveChatShortcut,
        PinActiveChatShortcut,
        MarkActiveUnreadShortcut,
        EditLastSentShortcut,
        EscapeKey
    ]
);

pub fn bind_app_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("alt-x", TogglePrivacyBlurShortcut, None),
        KeyBinding::new("ctrl-shift-b", TogglePrivacyBlurShortcut, None),
        KeyBinding::new("cmd-shift-b", TogglePrivacyBlurShortcut, None),
        KeyBinding::new("ctrl-f", OpenInChatSearch, None),
        KeyBinding::new("cmd-f", OpenInChatSearch, None),
        KeyBinding::new("ctrl-shift-f", OpenPowerSearchShortcut, None),
        KeyBinding::new("cmd-shift-f", OpenPowerSearchShortcut, None),
        KeyBinding::new("ctrl-alt-n", NewChatShortcut, None),
        KeyBinding::new("cmd-alt-n", NewChatShortcut, None),
        KeyBinding::new("ctrl-alt-e", ArchiveActiveChatShortcut, None),
        KeyBinding::new("cmd-alt-e", ArchiveActiveChatShortcut, None),
        KeyBinding::new("ctrl-alt-p", PinActiveChatShortcut, None),
        KeyBinding::new("cmd-alt-p", PinActiveChatShortcut, None),
        KeyBinding::new("ctrl-alt-shift-u", MarkActiveUnreadShortcut, None),
        KeyBinding::new("cmd-alt-shift-u", MarkActiveUnreadShortcut, None),
        KeyBinding::new("ctrl-up", EditLastSentShortcut, None),
        KeyBinding::new("cmd-up", EditLastSentShortcut, None),
        KeyBinding::new("escape", EscapeKey, None),
    ]);
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkStatus {
    Connecting,
    WaitingForQr(u64),
    Connected,
    LoggedOut,
    #[allow(dead_code)]
    Error(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SidebarTab {
    Chats,
    Calls,
    Status,
    Channels,
    Communities,
    MetaAi,
    BusinessTools,
    Advertise,
    Broadcast,
    Starred,
    PowerFeatures,
    Settings,
    Profile,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerLabSection {
    AntiRevoke,
    SuperSearch,
    SplitAndUnified,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BusinessSubTab {
    Overview,
    Catalog,
    Automation,
    LabelsAndReplies,
    CrmAndTeam,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PickerMode {
    Emoji,
    Gif,
    Stickers,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatFilter {
    All,
    Unread,
    Favorites,
    Groups,
    Locked,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InChatSearchFilter {
    All,
    Media,
    Links,
    Docs,
    FromMe,
    FromOthers,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InChatDatePreset {
    Any,
    Today,
    Last7Days,
    Last30Days,
}

#[derive(Debug, Clone)]
pub struct StagedAttachment {
    pub path: UploadPath,
    original: UploadPath,
    pub file_name: String,
    pub as_document: bool,
    pub hd_quality: bool,
    pub caption: String,
    pub view_once: bool,
    pub ptv: bool,
    pub history: image_editor::EditHistory,
    pub tool: EditTool,
    pub drag: image_editor::EditorDragState,
}

pub(crate) enum AttachmentEdit {
    Apply(ImageEditOp),
    Undo,
    Redo,
    Sticker,
}

pub(crate) enum StatusAttachment {
    Photo(PathBuf, Arc<RenderImage>),
    Video(PathBuf, Arc<RenderImage>, Vec<u8>, u32),
    Voice(PathBuf),
}

#[derive(Debug, Clone)]
pub enum ContextMenuState {
    Chat {
        jid: Jid,
        pos: Point<Pixels>,
    },
    ChatArea {
        pos: Point<Pixels>,
    },
    Message {
        msg_id: MessageId,
        chat_jid: Jid,
        body: String,
        outgoing: bool,
        starred: bool,
        ts: i64,
        pos: Point<Pixels>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RightDrawerMode {
    Closed,
    ContactInfo,
    Disappearing,
    MediaGallery,
    InChatSearch,
    MessageInfo,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaGalleryTab {
    Media,
    Links,
    Docs,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InlineModal {
    None,
    Poll,
    Event,
    Schedule,
    Contact,
    Location,
    NewGroup,
    JoinGroup,
    Forward,
    PinDuration,
    EditMessage,
    Comment,
}

pub(crate) struct Startup {
    poll_secrets: Vec<(String, String, Vec<u8>, Vec<String>)>,
    store: LocalStore,
    registry: AccountRegistry,
    paths: AccountPaths,
    root: PathBuf,
    settings: AppSettings,
    privacy_blur: PrivacyBlurConfig,
    chats: Vec<ChatRow>,
    contact_records: HashMap<String, ContactRecord>,
    drafts_by_jid: HashMap<String, String>,
    labels: Vec<BusinessLabel>,
    custom_lists: Vec<CustomChatList>,
    quick_replies: Vec<QuickReply>,
    call_logs: Vec<CallLogEntry>,
    status_updates: Vec<StatusUpdateItem>,
    channels: Vec<ChannelItem>,
    chat_assignments: HashMap<String, ChatAssignmentItem>,
    crm_customers: Vec<CrmCustomerProfile>,
    broadcast_campaigns: Vec<BroadcastCampaignItem>,
    sharable_events: Vec<SharableEventItem>,
    starred_messages: Vec<MessageRow>,
    scheduled_messages: Vec<ScheduledMessage>,
    voice_transcripts: HashMap<String, String>,
    revoked_archive: Vec<RevokedArchiveEntry>,
    revoked_originals: HashMap<String, String>,
    synced_stickers: Vec<SyncedStickerItem>,
    favorite_sticker_hashes: HashSet<String>,
}

impl Startup {
    pub(crate) fn load(root: PathBuf) -> anyhow::Result<Self> {
        let _timer = crate::profile::Timer::new("startup_load");
        let registry = AccountRegistry::load_or_init(&root);
        let paths = registry.paths_for(&root, &registry.active_id);
        let store = LocalStore::open(&paths.messages_db)?;
        let poll_secrets = store.load_poll_secrets();
        let settings = store.load_settings();
        let privacy_blur = store.load_privacy_blur();
        let chats = store.list_chats()?;
        let contact_records = store.load_contact_records();
        let drafts_by_jid = store.load_drafts();
        let labels = store.list_labels();
        let custom_lists = store.list_custom_lists();
        let quick_replies = store.list_quick_replies();
        let call_logs = store.list_call_logs();
        store.prune_expired_statuses(now_unix_secs())?;
        let status_updates = store.list_status_updates();
        let channels = store.list_channels();
        let chat_assignments = store.load_chat_assignments();
        let crm_customers = store.load_crm_customers();
        let broadcast_campaigns = store.load_broadcast_campaigns();
        let sharable_events = store.load_sharable_events();
        let starred_messages = store.list_starred_messages()?;
        let scheduled_messages = store.list_scheduled_messages();
        let voice_transcripts = store.list_all_transcripts();
        let revoked_archive = store.list_revoked_archive(100);
        let revoked_originals: HashMap<String, String> = revoked_archive
            .iter()
            .map(|r| (r.msg_id.clone(), r.original_body.clone()))
            .collect();
        let mut synced_stickers = store.list_synced_stickers(i64::MAX as usize);
        // Startup runs on the background executor. Preserve unresolvable legacy rows.
        for item in &mut synced_stickers {
            let canonical = crate::sticker::normalize_hash(&item.filehash)
                .or_else(|| crate::sticker::original(&item.local_path).map(|(hash, _)| hash));
            if let Some(hash) = canonical && hash != item.filehash {
                let old = std::mem::replace(&mut item.filehash, hash);
                store.write_batch(|| {
                    store.upsert_synced_sticker(item)?;
                    store.set_synced_sticker_favorite(&old, false)
                })?;
            }
        }
        let mut seen_stk_paths: HashSet<PathBuf> = synced_stickers
            .iter()
            .map(|s| s.local_path.clone())
            .collect();
        for scan_dir in [&paths.stickers_dir, &paths.media_dir] {
            if let Ok(entries) = std::fs::read_dir(scan_dir) {
                for entry in entries.flatten() {
                    let p = entry.path();
                    if p.extension()
                        .and_then(|e| e.to_str())
                        .is_some_and(|e| e.eq_ignore_ascii_case("webp"))
                        && seen_stk_paths.insert(p.clone())
                    {
                        let Some((fh, _)) = crate::sticker::original(&p) else { continue };
                        synced_stickers.push(SyncedStickerItem {
                            filehash: fh,
                            local_path: p,
                            is_favorite: false,
                            updated_at: 0,
                        });
                    }
                }
            }
        }
        synced_stickers.sort_by_key(|s| std::cmp::Reverse(s.updated_at));
        let favorite_sticker_hashes: HashSet<String> = synced_stickers
            .iter()
            .filter(|s| s.is_favorite)
            .map(|s| s.filehash.clone())
            .collect();

        let mut unique = HashSet::new();
        synced_stickers.sort_by_key(|item| item.local_path.as_os_str().is_empty());
        synced_stickers.retain_mut(|item| {
            item.is_favorite = favorite_sticker_hashes.contains(&item.filehash);
            unique.insert(item.filehash.clone())
        });
        Ok(Self {
            poll_secrets,
            store,
            registry,
            paths,
            root,
            settings,
            privacy_blur,
            chats,
            contact_records,
            drafts_by_jid,
            labels,
            custom_lists,
            quick_replies,
            call_logs,
            status_updates,
            channels,
            chat_assignments,
            crm_customers,
            broadcast_campaigns,
            sharable_events,
            starred_messages,
            scheduled_messages,
            voice_transcripts,
            revoked_archive,
            revoked_originals,
            synced_stickers,
            favorite_sticker_hashes,
        })
    }
}

#[derive(PartialEq, Eq)]
struct SidebarFilter {
    query: String,
    filter: ChatFilter,
    archived: bool,
    hidden: bool,
    label: Option<String>,
    custom: Option<String>,
}

pub(crate) struct SidebarRows {
    key: SidebarFilter,
    indices: Arc<Vec<usize>>,
    archived: usize,
    unread: usize,
}

pub struct WaGpuiApp {
    pane_surfaces: [Option<Entity<panes::Conversation>>; 2],
    sidebar_surface: Option<Entity<panes::Sidebar>>,
    pub(crate) sidebar_text: HashMap<String, (SharedString, SharedString, SharedString)>,
    sidebar_minute: i64,
    sidebar_avatar_range: Option<std::ops::Range<usize>>,
    sidebar_settle: Option<gpui::Task<()>>,
    pub(crate) sidebar_rows: Option<SidebarRows>,
    pub(crate) contact_index: crate::runtime::ContactIndex,
    directory: new_chat::Directory,
    pub(crate) chat_scroll: gpui::UniformListScrollHandle,
    pub(crate) filter_scroll: gpui::ScrollHandle,
    pub(crate) status_counts: HashMap<String, (usize, usize)>,
    chat_names: HashMap<String, String>,
    pub(crate) window_active: bool,
    activities: crate::runtime::Activities,
    activity_timer: Option<gpui::Task<()>>,
    typing_idle: Option<(Jid, gpui::Task<()>)>,
    session_epoch: u64,
    focus_handle: FocusHandle,
    pub store: LocalStore,
    pub cmd_tx: mpsc::Sender<WaCommand>,
    pub root_data_dir: PathBuf,
    pub account_registry: AccountRegistry,
    pub paths: AccountPaths,
    pub tray: SystemTrayHandle,

    pub link_status: LinkStatus,
    pub history_requested: bool,
    pub account_kind: AccountKind,
    pub own_jid: Option<String>,
    pub own_lid: Option<String>,
    pub own_push_name: String,
    pub qr_image: Option<Arc<RenderImage>>,
    pub pair_code: Option<String>,

    pub settings: AppSettings,
    pub privacy_blur: PrivacyBlurConfig,
    pub active_tab: SidebarTab,
    pub active_settings_section: SettingsSection,
    pub active_power_section: PowerLabSection,
    pub business_sub_tab: BusinessSubTab,
    pub chat_filter: ChatFilter,
    pub show_archived: bool,
    pub active_label_filter: Option<String>,
    pub active_custom_list_filter: Option<String>,

    // Core chats & virtualized bottom-anchored message timeline
    pub chats: Vec<ChatRow>,
    pub selected_jid: Option<Jid>,
    pub messages: Vec<MessageRow>,
    pub message_list_state: ListState,
    pub starred_messages: Vec<MessageRow>,
    pub expanded_messages: HashSet<String>,
    pub drafts_by_jid: HashMap<String, String>,
    pub reply_target: Option<ReplyQuote>,

    // Contact resolution (Exact Priority: Saved Name -> @username -> ~PushName -> +Phone)
    alias_by_phone: HashMap<String, String>,
    pub contact_records: HashMap<String, ContactRecord>,
    pub user_about_by_jid: HashMap<String, String>,
    pub presence_by_jid: HashMap<String, ContactPresence>,
    lid_requested: Requests,
    media_dl_requested: Requests,
    media_sync: media_sync::MediaSync,
    new_link: bool,
    media_failed: HashSet<String>,

    // Right Drawer (keeps group open when inspecting a member!)
    pub right_drawer: RightDrawerMode,
    pub inspected_contact_jid: Option<String>,
    pub inspected_message_id: Option<MessageId>,
    pub media_gallery_tab: MediaGalleryTab,
    pub(crate) gallery: Vec<MessageRow>,
    pub(crate) gallery_page: usize,
    pub(crate) gallery_more: bool,
    pub(crate) gallery_busy: bool,
    pub(crate) gallery_request: u64,
    drawer_covers_chat: bool,
    pub active_group_info: Option<Arc<GroupInfoData>>,
    groups: Groups,
    group_titles: HashMap<String, String>,
    pub active_group_join_requests: Vec<GroupJoinRequest>,
    pub group_invite_links: HashMap<String, String>,
    pub group_reported_messages: HashMap<String, Vec<ReportedGroupMessageItem>>,
    pub group_announcement_only: HashMap<String, bool>,
    pub message_receipts: HashMap<String, Vec<MessageReceiptEntry>>,
    pub in_chat_search_filter: InChatSearchFilter,
    pub in_chat_date_preset: InChatDatePreset,
    pub in_chat_search_match_ix: usize,

    // Desktop UX: multi-file staging, multi-select, right-click context menu, unread divider & jump flash
    pub staged_files: Vec<StagedAttachment>,
    pub staged_hd_default: bool,
    pub multi_select_mode: bool,
    pub selected_message_ids: HashSet<String>,
    pub context_menu: Option<ContextMenuState>,
    reads: reads::ReadWindow,
    pub unread_divider_msg_id: Option<String>,
    pub unread_divider_count: i64,
    pub jumped_message_id: Option<String>,
    pub show_format_bar: bool,

    // RustWisp Power Features (Non-WA Web Native Extensions)
    pub revoked_archive: Vec<RevokedArchiveEntry>,
    pub revoked_originals: HashMap<String, String>,
    pub super_search_voice_only: bool,
    pub super_search_hits: Vec<SuperSearchHit>,
    other: panes::Pane,
    right_focused: bool,
    pub picking_split: bool,
    show_narrow_sidebar: bool,
    pub(crate) chat_limit: usize,
    compact_split: bool,
    split_ratio: f32,
    resizing: Option<bool>,
    viewport: Option<std::ops::Range<usize>>,
    pub failed_sends: HashSet<MessageId>,
    pub unified_chats: Vec<UnifiedChatRow>,
    pub show_unified_inbox: bool,
    pub loaded_sticker_paths: Vec<PathBuf>,
    pub synced_stickers: Vec<SyncedStickerItem>,
    pub muted_status_jids: HashSet<String>,
    pub account_alert: Option<(String, String)>,

    // Bounded GPU image caches (zero memory leaks)
    pub avatars: HashMap<String, Arc<RenderImage>>,
    pub blurred_avatars: HashMap<String, Arc<RenderImage>>,
    avatar_order: VecDeque<String>,
    avatar_queue: crate::runtime::AvatarQueue,
    avatar_deferred: bool,
    community_roots: HashSet<String>,
    pub media_images: HashMap<PathBuf, Arc<RenderImage>>,
    pub blurred_media: HashMap<PathBuf, Arc<RenderImage>>,
    media_image_order: VecDeque<PathBuf>,
    image_queue: images::ImageQueue,
    pub anim_cache: AnimatedMediaCache,

    // Privacy Blur per-element reveal-on-hover tracking (matches Privacy Extension for WhatsApp Web)
    pub hovered_chat_jid: Option<String>,
    pub hovered_header: bool,
    pub hovered_media_gallery_id: Option<String>,

    // Status (Stories)
    pub status_updates: Vec<StatusUpdateItem>,
    pub selected_status_id: Option<String>,
    pub(crate) status_downloads: Requests,
    pub viewed_status_ids: HashSet<String>,
    pub story_fullscreen: bool,
    pub story_paused: bool,
    pub story_progress: f32,
    pub status_bg_argb: u32,
    pub status_audience: crate::status::Audience,
    pub status_editing: bool,
    pub(crate) status_attachment: Option<StatusAttachment>,
    status_pick_serial: u64,
    pub(crate) status_picking: bool,
    pub status_picker_open: bool,
    pub status_muted_open: bool,
    pub status_viewers: Vec<crate::types::StatusViewerRow>,
    pub show_status_viewers: bool,
    pub liked_status_ids: HashSet<String>,
    pub story_audio: Option<ActiveAudioPlayer>,
    pub story_audio_pending: Option<String>,
    pub status_font: StatusFont,
    pub story_video_player: Option<InlineVideoPlayer>,

    // Audio / Video / Lightbox / Document Preview
    pub active_audio_player: Option<ActiveAudioPlayer>,
    pub playing_audio_id: Option<String>,
    pub voice_speed_x10: u8,
    pub audio_peaks_cache: HashMap<String, Vec<f32>>,
    pub voice_recorder: Option<NativeVoiceRecorder>,
    pub lightbox_path: Option<PathBuf>,
    once_media: Option<OnceMedia>,
    once_serial: u64,
    pub lightbox_view: crate::preview_layout::PhotoView,
    pub lightbox_video_player: Option<InlineVideoPlayer>,
    pub file_preview: Option<FilePreviewState>,
    pub(crate) pdf_scroll: gpui::ScrollHandle,
    pub(crate) pdf_thumbs: gpui::ScrollHandle,
    retired_preview_images: Vec<Arc<RenderImage>>,
    pending_document: Option<(Jid, MessageId)>,
    preview_generation: u64,

    // Inline Modals, Image Editor / Sticker Maker, App Lock, Pickers & Scheduled Messages
    pub inline_modal: InlineModal,
    pub modal_target_msg: Option<(MessageId, String)>,
    pub scheduled_messages: Vec<ScheduledMessage>,
    pub(crate) attachment_busy: bool,
    pub app_locked: bool,
    pub emoji_category: EmojiCategory,
    pub emoji_skin_tone: EmojiSkinTone,
    pub gifs_loaded: Vec<GifItem>,

    // VoIP Calls (with Multi-Participant Group Video Tile Grid!)
    pub call_logs: Vec<CallLogEntry>,
    pub incoming_call: Option<IncomingCallOffer>,
    pub active_call: Option<ActiveCallState>,
    pub call_remote_frames: HashMap<String, Arc<RenderImage>>,
    pub call_local_frame: Option<Arc<RenderImage>>,
    pub last_call_link: Option<String>,
    pub call_link_preview: Option<String>,

    // Ecosystem & WhatsApp Business + Tier 1 Data
    pub channels: Vec<ChannelItem>,
    pub selected_channel_jid: Option<String>,
    pub active_channel_posts: Vec<ChannelPost>,
    pub directory_channels: Vec<DirectoryChannelItem>,
    pub channel_insights_summary: String,
    pub channel_admin_summary: String,
    pub channel_followers: Vec<String>,
    pub channel_enforcements: Vec<ChannelEnforcementItem>,
    pub channel_categories: Vec<ChannelCategoryPreview>,
    pub channel_my_reactions: HashMap<String, Vec<(u64, String)>>,
    pub channel_my_votes_count: HashMap<String, usize>,
    pub channels_error: Option<String>,
    pub channel_next: Option<u64>,
    pub channel_loading: bool,
    pub channel_tools: bool,
    pub community_create: bool,
    pub channel_search: Entity<TextInput>,
    channel_serial: u64,
    pub channel_posts_error: Option<String>,
    pub communities: Vec<CommunityItem>,
    pub community_subgroups: Vec<CommunitySubgroupItem>,
    pub community_linked_stats: HashMap<String, (Vec<(String, u32)>, usize)>,
    pub communities_error: Option<String>,
    pub labels: Vec<BusinessLabel>,
    pub chat_labels: HashMap<String, HashSet<String>>,
    pub message_labels: HashMap<String, HashSet<String>>,
    pub custom_lists: Vec<CustomChatList>,
    pub quick_replies: Vec<QuickReply>,
    pub favorite_sticker_hashes: HashSet<String>,
    pub ai_modes: Vec<AiModeItem>,
    pub catalog_products: Vec<CatalogProduct>,
    pub catalog_collections: Vec<CatalogCollection>,
    pub contact_notes: HashMap<String, ContactNote>,
    pub chat_assignments: HashMap<String, ChatAssignmentItem>,
    pub team_invites: Vec<TeamInviteItem>,
    pub crm_customers: Vec<CrmCustomerProfile>,
    pub smart_replies: Vec<SmartReplySuggestion>,
    pub bots: Vec<BotDirectoryItem>,
    pub bot_profiles: Vec<BotProfileDetail>,
    pub sharable_events: Vec<SharableEventItem>,
    pub broadcast_campaigns: Vec<BroadcastCampaignItem>,
    pub ctwa_ad_pages: Vec<CtwaAdPageItem>,
    pub ctwa_reach: Option<CtwaReachEstimate>,
    pub business_address_suggestions: Vec<String>,
    pub business_custom_url: String,
    pub business_categories: Vec<BusinessCategoryItem>,
    pub business_short_links: Vec<(String, String)>,
    pub business_compliance_text: String,
    pub business_price_tiers: Vec<String>,
    auto_replied_jids: HashSet<String>,

    // Popovers & Toast Notice
    pub show_picker: bool,
    pub picker_mode: PickerMode,
    pub(crate) browser: StickerBrowser,
    timeline_stickers: HashSet<PathBuf>,
    stickers_covered: bool,
    last_preview: Option<PathBuf>,
    sticker_busy: bool,
    pub show_attach_menu: bool,
    pub show_chat_menu: bool,
    pub show_header_menu: bool,
    pub show_privacy_blur_popover: bool,
    pub show_account_switcher: bool,
    pub show_media_composer: bool,
    pub media_composer_idx: usize,
    pub is_dragging_files: bool,
    pub sticker_preview: Option<(PathBuf, String, Jid)>,
    sticker_serial: u64,
    sticker_overrides: HashMap<String, bool>,
    pub video_pip_player: Option<InlineVideoPlayer>,
    pub message_actions_target: Option<MessageId>,
    pub lightbox_msg_id: Option<MessageId>,
    pub call_hud_minimized: bool,
    pub confirm_clear_all_chats: bool,
    pub blocklist: Vec<String>,
    pub voice_transcripts: HashMap<String, String>,
    pub security_codes: HashMap<String, String>,
    pub own_username: Option<String>,
    pub username_status: Option<String>,
    pub audio_input_devices: Vec<String>,
    pub audio_output_devices: Vec<String>,
    pub selected_call_id: Option<String>,
    pub calls_missed_only: bool,
    pub selected_community_jid: Option<String>,
    pub broadcast_targets: HashSet<String>,
    pub cart_items: Vec<CartItem>,
    pub loaded_order: Option<OrderSummary>,
    pub label_color_draft: i32,
    pub notice_banner: Option<String>,
    pending_settings: HashMap<(Jid, &'static str), crate::chat_settings::ChatSetting>,
    pub(crate) pending_default_timer: Option<crate::types::DisappearingTimer>,

    // Reusable GPUI EntityInputHandler text inputs
    pub composer_input: Entity<TextInput>,
    pub search_input: Entity<TextInput>,
    pub in_chat_search_input: Entity<TextInput>,
    pub phone_pair_input: Entity<TextInput>,
    pub status_draft_input: Entity<TextInput>,
    pub status_reply_input: Entity<TextInput>,
    pub(crate) status_contact_search: Entity<TextInput>,
    pub biz_address_input: Entity<TextInput>,
    pub broadcast_input: Entity<TextInput>,
    pub username_pin_input: Entity<TextInput>,
    pub modal_input_a: Entity<TextInput>,
    pub modal_input_b: Entity<TextInput>,
    pub modal_input_c: Entity<TextInput>,
    pub app_lock_input: Entity<TextInput>,
    pub gif_search_input: Entity<TextInput>,
    pub sticker_pack_input: Entity<TextInput>,
    pub drawer_group_input: Entity<TextInput>,
    pub drawer_note_input: Entity<TextInput>,
    pub profile_name_input: Entity<TextInput>,
    pub profile_about_input: Entity<TextInput>,
    pub eco_input_a: Entity<TextInput>,
    pub eco_input_b: Entity<TextInput>,
    pub in_chat_date_input: Entity<TextInput>,
    pub super_search_input: Entity<TextInput>,
    pub settings_search_input: Entity<TextInput>,
    pub new_account_input: Entity<TextInput>,
    pub custom_bg_hex_input: Entity<TextInput>,
    pub gif_api_key_input: Entity<TextInput>,
    pub whisper_cli_input: Entity<TextInput>,
    pub privacy_disallow_input: Entity<TextInput>,
    pub qr_shortcut_input: Entity<TextInput>,
    pub qr_message_input: Entity<TextInput>,
    pub calls_search_input: Entity<TextInput>,
    pub file_preview_search_input: Entity<TextInput>,
    pub media_caption_input: Entity<TextInput>,
    pub label_name_input: Entity<TextInput>,

    last_typing_sent_at: i64,
    motion_loop_running: bool,
}

impl Focusable for WaGpuiApp {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl WaGpuiApp {
    pub(crate) fn new(data: Startup, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let Startup {
            poll_secrets,
            store,
            registry: account_registry,
            paths,
            root: root_data_dir,
            settings,
            privacy_blur,
            chats,
            contact_records,
            drafts_by_jid,
            labels,
            custom_lists,
            quick_replies,
            call_logs,
            status_updates,
            channels,
            chat_assignments,
            crm_customers,
            broadcast_campaigns,
            sharable_events,
            starred_messages,
            scheduled_messages,
            voice_transcripts,
            revoked_archive,
            revoked_originals,
            synced_stickers,
            favorite_sticker_hashes,
        } = data;
        cx.spawn(async move |weak, cx| {
            let devices = cx
                .background_executor()
                .spawn(async {
                    (
                        audio_engine::list_input_devices(),
                        audio_engine::list_output_devices(),
                    )
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                (this.audio_input_devices, this.audio_output_devices) = devices;
                cx.notify();
            });
        })
        .detach();
        let handle = crate::wa_bridge::spawn_whatsapp_worker(
            paths.session_db.clone(),
            paths.media_dir.clone(),
            settings.auto_download_config(),
            poll_secrets,
            settings.link_platform_mode,
        );
        let pal = Palette::for_theme(settings.theme, settings.palette_style, settings.wallpaper);
        let app_locked = settings.app_lock_enabled && !settings.app_lock_hash.is_empty();
        #[cfg(windows)]
        {
            let mut clicks = os_integration::windows_toast::subscribe();
            let weak = cx.weak_entity();
            window
                .spawn(cx, async move |cx| {
                    while let Some(jid) = clicks.recv().await {
                        if cx
                            .update(|window, cx| {
                                window.activate_window();
                                let _ = weak.update(cx, |this, cx| {
                                    if !this.app_locked
                                        && this
                                            .chats
                                            .iter()
                                            .any(|c| c.jid.as_str() == jid && !c.locked)
                                    {
                                        this.open_chat(Jid::new(jid), false, window, cx);
                                    }
                                });
                            })
                            .is_err()
                        {
                            break;
                        }
                    }
                })
                .detach();
        }
        let tray = SystemTrayHandle::new();
        cx.observe_window_activation(window, |this, window, cx| {
            this.window_active = window.is_window_active();
            if !this.window_active {
                this.schedule_idle_trim(cx);
                this.stop_typing();
                this.pause_visual_media();
                this.sidebar_avatar_range = None;
                cx.notify();
                this.refresh_stickers(cx);
            }
            if this.window_active {
                this.resume_visible_chats(cx);
                this.ensure_motion_loop_if_needed(cx);
            }
        })
        .detach();
        cx.background_executor()
            .spawn(async {
                emoji_sprites::warm_batch([
                    "👍", "❤️", "😂", "😮", "😢", "🙏", "😍", "🔥", "🎉", "💯",
                ]);
            })
            .detach();

        let mk_input = |ph: &'static str, cx: &mut Context<Self>| {
            cx.new(|cx| {
                TextInput::new(ph, cx).with_colors(
                    pal.text_primary,
                    pal.text_muted,
                    pal.accent,
                    14.2,
                )
            })
        };

        let channel_search = mk_input("Search channels", cx);
        cx.subscribe(&channel_search, |_, _, _: &TextInputEvent, cx| cx.notify())
            .detach();
        let composer_input = mk_input("Type a message", cx);
        let search_input = mk_input("Search or start a new chat", cx);
        let in_chat_search_input = mk_input("Search in chat…", cx);
        let phone_pair_input = mk_input("Phone with country code (e.g. 62812...)", cx);
        let status_draft_input = mk_input("Type a status…", cx);
        let status_reply_input = mk_input("Reply to status…", cx);
        let status_contact_search = mk_input("Search by name or number", cx);
        cx.subscribe(&status_contact_search, |_, _, _: &TextInputEvent, cx| {
            cx.notify()
        })
        .detach();
        cx.subscribe(&status_reply_input, |app, _, event: &TextInputEvent, cx| {
            if app.active_tab != SidebarTab::Status || app.app_locked {
                return;
            }
            let Some(st) = app.current_status() else {
                return;
            };
            if matches!(event, TextInputEvent::Submitted(_)) {
                let st = st.clone();
                app.send_status_reply(&st.sender_jid, &st.id, &st.body, cx);
            } else if !app.story_paused && !app.status_reply_input.read(cx).value().is_empty() {
                app.toggle_story_pause(cx);
            }
        }).detach();
        let biz_address_input = mk_input("Search business address…", cx);
        let broadcast_input = mk_input("Write broadcast campaign message…", cx);
        let username_pin_input = mk_input("4–8 char Username PIN…", cx);
        let modal_input_a = mk_input("", cx);
        let directory = new_chat::Directory::new(
            mk_input("Search name, number or @username", cx), mk_input("Full name", cx), cx,
        );
        let modal_input_b = mk_input("", cx);
        let modal_input_c = mk_input("", cx);
        let app_lock_input = mk_input("Enter passcode…", cx);
        let gif_search_input = mk_input("Search GIFs…", cx);
        let sticker_search = mk_input("Search stickers via WhatsApp and GIPHY", cx);
        let other_search = mk_input("Search stickers via WhatsApp and GIPHY", cx);
        for search in [&sticker_search, &other_search] {
            cx.subscribe(search, |app, input, event: &TextInputEvent, cx| {
                if matches!(event, TextInputEvent::Submitted(_)) {
                    if app.other.browser.search == input { app.activate_other(cx); }
                    if app.browser.search == input { app.search_stickers(0, cx); }
                    return;
                }
                for browser in [&mut app.browser, &mut app.other.browser] {
                    if browser.search == input {
                        browser.reset_results();
                    }
                }
                app.refresh_stickers(cx);
                cx.notify();
            })
            .detach();
        }
        let sticker_pack_input = mk_input("Sticker pack ID or filehash…", cx);
        let drawer_group_input = mk_input("Subject / description / phones CSV…", cx);
        let drawer_note_input = mk_input("Private contact note…", cx);
        let profile_name_input = mk_input("Display name or @username…", cx);
        let profile_about_input = mk_input("About / status text…", cx);
        let eco_input_a = mk_input("Enter name, link, or search query...", cx);
        let eco_input_b = mk_input("Optional description or details...", cx);
        let in_chat_date_input = mk_input("Filter date YYYY-MM-DD…", cx);
        let super_search_input =
            mk_input("FTS5 search across all accounts & voice transcripts…", cx);
        let secondary_composer_input = mk_input("Type a message in split pane…", cx);
        let settings_search_input = mk_input("Search settings", cx);
        let new_account_input = mk_input("New account label (e.g. Store Support)", cx);
        let custom_bg_hex_input = mk_input("Custom #RRGGBB hex (e.g. #101820)", cx);
        let gif_api_key_input = mk_input("Tenor v2 (AIza...) or Giphy API key (optional)", cx);
        let whisper_cli_input = mk_input("Offline voice STT binary path (e.g. whisper-cli)", cx);
        let privacy_disallow_input = mk_input("Exclude phone/JID from Last Seen...", cx);
        let qr_shortcut_input = mk_input("Shortcut (e.g. thanks)", cx);
        let qr_message_input = mk_input("Reply message", cx);
        let calls_search_input = mk_input("Search name, number or @username", cx);
        let file_preview_search_input = mk_input("Find in document...", cx);
        let media_caption_input = mk_input("Add a caption...", cx);
        let label_name_input = mk_input("Label name (e.g. Pending Payment)", cx);
        if !settings.custom_bg_color.is_empty() {
            let hex = settings.custom_bg_color.clone();
            custom_bg_hex_input.update(cx, |i, cx| i.set_value(hex, cx));
        }
        if !settings.gif_api_key.is_empty() {
            let key = settings.gif_api_key.clone();
            gif_api_key_input.update(cx, |i, cx| i.set_value(key, cx));
        }
        if !settings.whisper_cli_path.is_empty() {
            let wp = settings.whisper_cli_path.clone();
            whisper_cli_input.update(cx, |i, cx| i.set_value(wp, cx));
        }
        let secondary_list_state = ListState::new(0, ListAlignment::Bottom, px(220.0));
        let unified_chats = Vec::new();
        if settings.unified_inbox_enabled {
            let registry = account_registry.clone();
            let root = root_data_dir.clone();
            cx.spawn(async move |weak, cx| {
                let rows = cx
                    .background_executor()
                    .spawn(async move { LocalStore::load_unified_inbox(&registry, &root, 40) })
                    .await;
                let _ = weak.update(cx, |this, cx| {
                    if this.settings.unified_inbox_enabled && this.unified_chats.is_empty() {
                        this.unified_chats = rows;
                        cx.notify();
                    }
                });
            })
            .detach();
        }

        // Subscribe to Composer Enter (send) & Changed (persist draft + typing ChatState!)
        let secondary_search = mk_input("Search in chat…", cx);
        let secondary_date = mk_input("Filter date YYYY-MM-DD…", cx);
        let secondary_caption = mk_input("Add a caption...", cx);
        for input in [&secondary_search, &secondary_date] {
            cx.subscribe(input, |_, _, _: &TextInputEvent, cx| cx.notify())
                .detach();
        }
        for input in [&composer_input, &secondary_composer_input] {
            cx.subscribe_in(input, window, |app, input, ev: &ImagePaste, window, cx| {
                if input == &app.other.composer_input {
                    app.activate_other(cx);
                }
                if input == &app.composer_input {
                    app.paste_chat_image(ev.0.clone(), window, cx);
                }
            })
            .detach();
            cx.subscribe(input, |this, input, ev: &TextInputEvent, cx| {
                let (TextInputEvent::Changed(value) | TextInputEvent::Submitted(value)) = ev;
                if input.read(cx).value() != value.as_str() {
                    return;
                }
                if this.composer_input != input {
                    if this.other.composer_input != input || this.other.selected_jid.is_none() {
                        return;
                    }
                    this.activate_other(cx);
                }
                match ev {
                    TextInputEvent::Submitted(_) => {
                        this.send_composer_text(cx);
                    }
                    TextInputEvent::Changed(txt) => {
                        if let Some(jid) = this.selected_jid.clone() {
                            let key = jid.as_str().to_string();
                            if txt.trim().is_empty() {
                                this.drafts_by_jid.remove(&key);
                                this.stop_typing();
                            } else {
                                this.drafts_by_jid.insert(key.clone(), txt.clone());
                                this.renew_typing(&jid, cx);
                            }
                            if this.store.save_draft(&jid, txt).is_err() {
                                this.notice_banner = Some("Could not save draft.".into());
                            }
                        }
                    }
                }
            })
            .detach();
        }
        cx.subscribe(&search_input, |_, _, _: &TextInputEvent, cx| {
            cx.notify();
        })
        .detach();

        cx.subscribe(&in_chat_search_input, |_, _, _: &TextInputEvent, cx| {
            cx.notify();
        })
        .detach();
        cx.subscribe(&in_chat_date_input, |_, _, _: &TextInputEvent, cx| {
            cx.notify();
        })
        .detach();
        cx.subscribe(&super_search_input, |this, _, ev: &TextInputEvent, cx| {
            if matches!(ev, TextInputEvent::Submitted(_)) {
                this.run_cross_account_super_search(cx);
            }
        })
        .detach();
        cx.subscribe(&settings_search_input, |_, _, _: &TextInputEvent, cx| {
            cx.notify();
        })
        .detach();
        cx.subscribe(&calls_search_input, |_, _, _: &TextInputEvent, cx| {
            cx.notify();
        })
        .detach();
        cx.subscribe(
            &file_preview_search_input,
            |this, _, ev: &TextInputEvent, cx| {
                if let TextInputEvent::Changed(q) = ev
                    && let Some(fp) = this.file_preview.as_mut()
                {
                    fp.search_query = q.clone();
                    this.pdf_scroll.set_offset(Default::default());
                    this.pdf_thumbs.set_offset(Default::default());
                    cx.notify();
                }
            },
        )
        .detach();
        for input in [&media_caption_input, &secondary_caption] {
            cx.subscribe(input, |this, input, ev: &TextInputEvent, cx| {
                if input != this.media_caption_input {
                    return;
                }
                if let TextInputEvent::Changed(txt) = ev
                    && let Some(item) = this.staged_files.get_mut(this.media_composer_idx)
                {
                    item.caption = txt.clone();
                } else if let TextInputEvent::Submitted(_) = ev
                    && this.show_media_composer
                    && this.inline_modal == InlineModal::None
                    && this.lightbox_path.is_none()
                    && this.file_preview.is_none()
                {
                    this.send_staged_files(cx);
                }
            })
            .detach();
        }
        let event_rx = Arc::clone(&handle.event_rx);
        cx.spawn(async move |weak, cx| {
            let mut events = Vec::with_capacity(12);
            loop {
                {
                    let mut rx = event_rx.lock().await;
                    let Some(first) = rx.recv().await else {
                        break;
                    };
                    events.push(first);
                    while events.len() < 12
                        && !matches!(events.last(), Some(WaEvent::HistoryBatch(..)))
                    {
                        let Ok(ev) = rx.try_recv() else {
                            break;
                        };
                        events.push(ev);
                    }
                }
                if weak
                    .update(cx, |this, cx| {
                        for ev in events.drain(..) {
                            this.handle_wa_event(ev, cx);
                        }
                    })
                    .is_err()
                {
                    break;
                }
                tokio::task::yield_now().await;
            }
        })
        .detach();

        // Event-driven System Tray -> GPUI pump
        let tray_rx = Arc::clone(&tray.rx);
        cx.spawn(async move |weak, cx| {
            loop {
                let act = {
                    let mut guard = tray_rx.lock().await;
                    guard.recv().await
                };
                let Some(act) = act else {
                    break;
                };
                let ok = weak
                    .update(cx, |this, cx| match act {
                        TrayAction::QuitApp => {
                            this.send_cmd(WaCommand::Shutdown);
                            cx.quit();
                        }
                        TrayAction::ShowWindow => {
                            cx.activate(true);
                        }
                        TrayAction::ToggleMuteNotifications => {
                            this.settings.notify_messages = !this.settings.notify_messages;
                            cx.notify();
                        }
                    })
                    .is_ok();
                if !ok {
                    break;
                }
            }
        })
        .detach();

        let viewed_status_ids = store.viewed_status_ids().unwrap_or_default();
        let liked_status_ids = store.liked_status_ids().unwrap_or_default();
        let status_audience = store
            .setting("status_audience_v1")
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        let muted_status_jids = store
            .setting("muted_status_jids")
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        cx.spawn(async move |weak, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_secs(30))
                    .await;
                if weak.update(cx, |app, cx| app.expire_statuses(cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        Self {
            focus_handle: cx.focus_handle(),
            show_narrow_sidebar: false,
            sidebar_rows: None,
            pane_surfaces: [None, None],
            sidebar_surface: None,
            sidebar_text: HashMap::new(),
            sidebar_minute: -1,
            sidebar_avatar_range: None,
            sidebar_settle: None,
            contact_index: Default::default(),
            directory,
            chat_scroll: gpui::UniformListScrollHandle::new(),
            filter_scroll: gpui::ScrollHandle::new(),
            status_counts: crate::runtime::status_summary(
                status_updates
                    .iter()
                    .map(|s| (s.sender_jid.as_str(), viewed_status_ids.contains(&s.id))),
            ),
            chat_names: chats
                .iter()
                .map(|c| (c.jid.to_string(), c.name.clone()))
                .collect(),
            chat_limit: 500,
            store,
            cmd_tx: handle.cmd_tx,
            root_data_dir,
            account_registry,
            paths,
            tray,
            link_status: LinkStatus::Connecting,
            history_requested: false,
            account_kind: AccountKind::Personal,
            own_jid: None,
            own_lid: None,
            own_push_name: "Me".into(),
            qr_image: None,
            pair_code: None,
            settings,
            privacy_blur,
            active_tab: SidebarTab::Chats,
            active_settings_section: SettingsSection::General,
            active_power_section: PowerLabSection::AntiRevoke,
            business_sub_tab: BusinessSubTab::Overview,
            chat_filter: ChatFilter::All,
            show_archived: false,
            active_label_filter: None,
            active_custom_list_filter: None,
            chats,
            selected_jid: None,
            messages: Vec::new(),
            message_list_state: ListState::new(0, ListAlignment::Bottom, px(400.0)),
            starred_messages,
            expanded_messages: HashSet::new(),
            drafts_by_jid,
            reply_target: None,
            alias_by_phone: Self::index_contacts(&contact_records),
            contact_records,
            user_about_by_jid: HashMap::new(),
            presence_by_jid: HashMap::new(),
            lid_requested: Requests::default(),
            media_dl_requested: Requests::default(),
            media_sync: Default::default(),
            new_link: false,
            media_failed: HashSet::new(),
            right_drawer: RightDrawerMode::Closed,
            inspected_contact_jid: None,
            inspected_message_id: None,
            media_gallery_tab: MediaGalleryTab::Media,
            gallery: Vec::new(),
            gallery_page: 0,
            gallery_more: false,
            gallery_busy: false,
            gallery_request: 0,
            drawer_covers_chat: false,
            active_group_info: None,
            groups: Groups::default(),
            group_titles: HashMap::new(),
            active_group_join_requests: Vec::new(),
            group_invite_links: HashMap::new(),
            group_reported_messages: HashMap::new(),
            group_announcement_only: HashMap::new(),
            message_receipts: HashMap::new(),
            in_chat_search_filter: InChatSearchFilter::All,
            in_chat_date_preset: InChatDatePreset::Any,
            in_chat_search_match_ix: 0,
            staged_files: Vec::new(),
            staged_hd_default: true,
            multi_select_mode: false,
            selected_message_ids: HashSet::new(),
            context_menu: None,
            reads: Default::default(),
            unread_divider_msg_id: None,
            unread_divider_count: 0,
            jumped_message_id: None,
            show_format_bar: false,
            revoked_archive,
            revoked_originals,
            super_search_voice_only: false,
            super_search_hits: Vec::new(),
            right_focused: false,
            picking_split: false,
            compact_split: false,
            split_ratio: 0.5,
            resizing: None,
            viewport: None,
            failed_sends: HashSet::new(),
            other: panes::Pane {
                selected_jid: None,
                messages: Vec::new(),
                message_list_state: secondary_list_state,
                composer_input: secondary_composer_input,
                reply_target: None,
                active_group_info: None,
                active_group_join_requests: Vec::new(),
                in_chat_search_input: secondary_search,
                in_chat_date_input: secondary_date,
                in_chat_search_filter: InChatSearchFilter::All,
                in_chat_date_preset: InChatDatePreset::Any,
                in_chat_search_match_ix: 0,
                multi_select_mode: false,
                selected_message_ids: HashSet::new(),
                reads: Default::default(),
                unread_divider_msg_id: None,
                unread_divider_count: 0,
                jumped_message_id: None,
                last_typing_sent_at: 0,
                smart_replies: Vec::new(),
                staged_files: Vec::new(),
                media_caption_input: secondary_caption,
                media_composer_idx: 0,
                staged_hd_default: true,
                show_media_composer: false,
                show_format_bar: false,
                voice_recorder: None,
                hovered_header: false,
                show_attach_menu: false,
                show_picker: false,
                browser: StickerBrowser::new(other_search),
                picker_mode: PickerMode::Emoji,
                viewport: None,
            },
            unified_chats,
            show_unified_inbox: false,
            browser: StickerBrowser::new(sticker_search),
            timeline_stickers: HashSet::new(),
            stickers_covered: false,
            last_preview: None,
            sticker_busy: false,
            loaded_sticker_paths: Vec::new(),
            synced_stickers,
            muted_status_jids,
            account_alert: None,
            avatars: HashMap::new(),
            blurred_avatars: HashMap::new(),
            avatar_order: VecDeque::new(),
            avatar_queue: Default::default(),
            avatar_deferred: false,
            community_roots: HashSet::new(),
            media_images: HashMap::new(),
            blurred_media: HashMap::new(),
            media_image_order: VecDeque::new(),
            image_queue: images::ImageQueue::default(),
            anim_cache: AnimatedMediaCache::default(),
            hovered_chat_jid: None,
            hovered_header: false,
            hovered_media_gallery_id: None,
            status_updates,
            selected_status_id: None,
            status_downloads: Requests::default(),
            viewed_status_ids,
            story_fullscreen: false,
            story_paused: false,
            story_progress: 0.0,
            status_bg_argb: 0xFF144D37,
            status_audience,
            status_editing: false,
            status_attachment: None,
            status_pick_serial: 0,
            status_picking: false,
            status_picker_open: false,
            status_muted_open: false,
            status_viewers: Vec::new(),
            show_status_viewers: false,
            liked_status_ids,
            story_audio: None,
            story_audio_pending: None,
            status_font: StatusFont::System,
            story_video_player: None,
            active_audio_player: None,
            playing_audio_id: None,
            voice_speed_x10: 10,
            audio_peaks_cache: HashMap::new(),
            voice_recorder: None,
            lightbox_path: None,
            once_media: None,
            once_serial: 0,
            lightbox_view: Default::default(),
            lightbox_video_player: None,
            file_preview: None,
            pdf_scroll: Default::default(),
            pdf_thumbs: Default::default(),
            retired_preview_images: Vec::new(),
            pending_document: None,
            preview_generation: 0,
            inline_modal: InlineModal::None,
            modal_target_msg: None,
            scheduled_messages,
            attachment_busy: false,
            app_locked,
            emoji_category: EmojiCategory::Smileys,
            emoji_skin_tone: EmojiSkinTone::Default,
            gifs_loaded: Vec::new(),
            call_logs,
            incoming_call: None,
            active_call: None,
            call_remote_frames: HashMap::new(),
            call_local_frame: None,
            last_call_link: None,
            call_link_preview: None,
            channels,
            selected_channel_jid: None,
            active_channel_posts: Vec::new(),
            directory_channels: Vec::new(),
            channel_insights_summary: String::new(),
            channel_admin_summary: String::new(),
            channel_followers: Vec::new(),
            channel_enforcements: Vec::new(),
            channel_categories: Vec::new(),
            channel_my_reactions: HashMap::new(),
            channel_my_votes_count: HashMap::new(),
            channels_error: None,
            channel_next: None,
            channel_loading: false,
            channel_tools: false,
            community_create: false,
            channel_serial: 0,
            channel_search,
            channel_posts_error: None,
            communities: Vec::new(),
            community_subgroups: Vec::new(),
            community_linked_stats: HashMap::new(),
            communities_error: None,
            labels,
            chat_labels: HashMap::new(),
            message_labels: HashMap::new(),
            custom_lists,
            quick_replies,
            favorite_sticker_hashes,
            ai_modes: Vec::new(),
            catalog_products: Vec::new(),
            catalog_collections: Vec::new(),
            contact_notes: HashMap::new(),
            chat_assignments,
            team_invites: Vec::new(),
            crm_customers,
            smart_replies: Vec::new(),
            bots: Vec::new(),
            bot_profiles: Vec::new(),
            sharable_events,
            broadcast_campaigns,
            ctwa_ad_pages: Vec::new(),
            ctwa_reach: None,
            business_address_suggestions: Vec::new(),
            business_custom_url: String::new(),
            business_categories: Vec::new(),
            business_short_links: Vec::new(),
            business_compliance_text: String::new(),
            business_price_tiers: Vec::new(),
            auto_replied_jids: HashSet::new(),
            show_picker: false,
            picker_mode: PickerMode::Emoji,
            show_attach_menu: false,
            show_chat_menu: false,
            show_header_menu: false,
            show_privacy_blur_popover: false,
            show_account_switcher: false,
            show_media_composer: false,
            media_composer_idx: 0,
            is_dragging_files: false,
            sticker_preview: None,
            sticker_serial: 0,
            sticker_overrides: HashMap::new(),
            video_pip_player: None,
            message_actions_target: None,
            lightbox_msg_id: None,
            call_hud_minimized: false,
            confirm_clear_all_chats: false,
            blocklist: Vec::new(),
            voice_transcripts,
            security_codes: HashMap::new(),
            own_username: None,
            username_status: None,
            audio_input_devices: Vec::new(),
            audio_output_devices: Vec::new(),
            selected_call_id: None,
            calls_missed_only: false,
            selected_community_jid: None,
            broadcast_targets: HashSet::new(),
            cart_items: Vec::new(),
            loaded_order: None,
            label_color_draft: 0,
            notice_banner: None,
            pending_settings: HashMap::new(),
            pending_default_timer: None,
            window_active: window.is_window_active(),
            activities: Default::default(),
            activity_timer: None,
            typing_idle: None,
            session_epoch: 0,
            composer_input,
            search_input,
            in_chat_search_input,
            phone_pair_input,
            status_draft_input,
            status_reply_input,
            status_contact_search,
            biz_address_input,
            broadcast_input,
            username_pin_input,
            modal_input_a,
            modal_input_b,
            modal_input_c,
            app_lock_input,
            gif_search_input,
            sticker_pack_input,
            drawer_group_input,
            drawer_note_input,
            profile_name_input,
            profile_about_input,
            eco_input_a,
            eco_input_b,
            in_chat_date_input,
            super_search_input,
            settings_search_input,
            new_account_input,
            custom_bg_hex_input,
            gif_api_key_input,
            whisper_cli_input,
            privacy_disallow_input,
            qr_shortcut_input,
            qr_message_input,
            calls_search_input,
            file_preview_search_input,
            media_caption_input,
            label_name_input,
            last_typing_sent_at: 0,
            motion_loop_running: false,
        }
    }

    pub fn send_cmd(&self, cmd: WaCommand) {
        if self.cmd_tx.try_send(cmd).is_err() {
            eprintln!("WhatsApp command queue full or unavailable");
        }
    }

    fn refresh_status_counts(&mut self) {
        let mut counts = HashMap::new();
        for st in &self.status_updates {
            let entry = counts.entry(self.avatar_key(&st.sender_jid)).or_insert((0, 0));
            entry.0 += 1;
            entry.1 += usize::from(self.viewed_status_ids.contains(&st.id));
        }
        self.status_counts = counts;
    }

    fn refresh_row(&mut self, jid: &Jid) {
        match self.store.chat_row(jid) {
            Ok(Some(row)) => {
                self.sidebar_rows = None;
                self.chat_names
                    .insert(row.jid.to_string(), row.name.clone());
                self.chats.retain(|c| &c.jid != jid);
                let ix = self.chats.partition_point(|c| {
                    (c.pinned, c.last_ts) > (row.pinned, row.last_ts)
                        || ((c.pinned, c.last_ts) == (row.pinned, row.last_ts)
                            && c.jid.as_str() < row.jid.as_str())
                });
                self.chats.insert(ix, row);
                if self.chats.len() > self.chat_limit
                    && let Some(old) = self.chats.pop()
                {
                    self.chat_names.remove(old.jid.as_str());
                }
            }
            Ok(None) => {}
            Err(e) => self.notice_banner = Some(format!("Could not refresh conversation: {e}")),
        }
    }
    fn refresh_chats(&mut self) {
        match self.store.chat_page(0, self.chat_limit) {
            Ok(rows) => {
                self.sidebar_rows = None;
                self.chat_names = rows
                    .iter()
                    .map(|c| (c.jid.to_string(), c.name.clone()))
                    .collect();
                self.chats = rows;
            }
            Err(err) => self.notice_banner = Some(format!("Could not refresh chats: {err}")),
        }
    }

    pub(crate) fn load_more_chats(&mut self, cx: &mut Context<Self>) {
        match self.store.chat_page(self.chats.len(), 500) {
            Ok(rows) => {
                self.chat_limit += 500;
                self.sidebar_rows = None;
                self.chat_names
                    .extend(rows.iter().map(|c| (c.jid.to_string(), c.name.clone())));
                self.chats.extend(rows);
            }
            Err(e) => self.notice_banner = Some(format!("Could not load more chats: {e}")),
        }
        cx.notify();
    }

    pub fn effective_drawer_jid(&self) -> Option<String> {
        self.inspected_contact_jid
            .clone()
            .or_else(|| self.selected_jid.as_ref().map(|j| j.as_str().to_string()))
    }

    /// FIX FOR SCREENSHOT 5 & 6: Inspects a group member in the right drawer WITHOUT leaving the group!
    pub fn inspect_contact_in_drawer(&mut self, raw_sender: &str, cx: &mut Context<Self>) {
        let user = formatting::strip_jid_user(raw_sender);
        if user.is_empty() || user == "You" {
            return;
        }
        let resolved_jid = if let Some(rec) = self.contact_records.get(user)
            && !rec.phone.is_empty()
        {
            format!("{}@s.whatsapp.net", rec.phone)
        } else if raw_sender.contains('@') {
            raw_sender.to_string()
        } else {
            format!("{user}@s.whatsapp.net")
        };
        self.inspected_contact_jid = Some(resolved_jid.clone());
        self.right_drawer = RightDrawerMode::ContactInfo;
        self.queue_visible_avatars([resolved_jid.clone()], cx);
        self.send_cmd(WaCommand::FetchUserInfo {
            jids: vec![resolved_jid],
        });
        cx.notify();
    }

    pub fn inspect_mention_in_drawer(&mut self, mention_tag: &str, cx: &mut Context<Self>) {
        let needle = mention_tag
            .trim_start_matches('@')
            .trim_start_matches('~')
            .trim();
        if let Some((key, rec)) = self.contact_records.iter().find(|(_, r)| {
            r.saved_name.eq_ignore_ascii_case(needle)
                || r.username.eq_ignore_ascii_case(needle)
                || r.push_name.eq_ignore_ascii_case(needle)
                || (!r.phone.is_empty() && formatting::format_e164_digits(&r.phone) == needle)
        }) {
            let target = if !rec.phone.is_empty() {
                format!("{}@s.whatsapp.net", rec.phone)
            } else {
                format!("{key}@s.whatsapp.net")
            };
            self.inspect_contact_in_drawer(&target, cx);
        }
    }

    /// Opens a direct DM chat explicitly (e.g. when clicking the `Message` button inside Contact Info).
    pub fn open_dm_chat(
        &mut self,
        target_jid_str: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let jid = Jid::new(target_jid_str.to_string());
        let title = self.resolve_contact_label(target_jid_str);
        let _ = self
            .store
            .upsert_history_chat(&jid, &title, 0, "", 0, false, false, 0);
        self.refresh_chats();
        self.active_tab = SidebarTab::Chats;
        self.inspected_contact_jid = None;
        self.select_chat(jid, window, cx);
    }

    /// Returns true if `raw` JID or user matches this logged-in account (PN or LID).
    pub fn is_own_jid(&self, raw: &str) -> bool {
        let u = formatting::strip_jid_user(raw);
        if u.is_empty() {
            return false;
        }
        if u == "You" {
            return true;
        }
        if let Some(ref own) = self.own_jid {
            let own_u = formatting::strip_jid_user(own);
            if !own_u.is_empty() && u == own_u {
                return true;
            }
            if let Some(rec) = self.contact_records.get(u)
                && !rec.phone.is_empty()
                && rec.phone == own_u
            {
                return true;
            }
        }
        if let Some(ref lid) = self.own_lid {
            let lid_u = formatting::strip_jid_user(lid);
            if !lid_u.is_empty() && u == lid_u {
                return true;
            }
        }
        false
    }

    /// Looks up a ContactRecord by direct key, linked phone record, or reverse PN->LID mapping
    /// (100% parity with GitHub RustWisp `lookup_saved_contact_name` + `resolve_display_name`).
    fn index_contacts(records: &HashMap<String, ContactRecord>) -> HashMap<String, String> {
        records
            .values()
            .filter(|r| !r.phone.is_empty() && r.key != r.phone)
            .map(|r| (r.phone.clone(), r.key.clone()))
            .collect()
    }
    fn refresh_contacts(&mut self) {
        self.contact_index.invalidate();
        self.directory.dirty = true;
        self.sidebar_rows = None;
        self.contact_records = self.store.load_contact_records();
        self.alias_by_phone = Self::index_contacts(&self.contact_records);
        self.refresh_status_counts();
    }
    fn lookup_contact_parts(
        &self,
        key: &str,
    ) -> (Option<&str>, Option<&str>, Option<&str>, Option<&str>) {
        let direct = self.contact_records.get(key);
        let pn_rec = direct.and_then(|r| {
            (!r.phone.is_empty())
                .then(|| self.contact_records.get(&r.phone))
                .flatten()
        });
        let rev_rec = self
            .alias_by_phone
            .get(key)
            .and_then(|id| self.contact_records.get(id));

        let pick_field = |f: fn(&ContactRecord) -> &str| -> Option<&str> {
            [direct, pn_rec, rev_rec]
                .into_iter()
                .flatten()
                .map(f)
                .map(str::trim)
                .find(|s| !s.is_empty() && !formatting::is_redacted_phone_mask(s))
        };
        let saved = pick_field(|r| r.saved_name.as_str());
        let uname = pick_field(|r| r.username.as_str());
        let push = pick_field(|r| r.push_name.as_str());
        let phone = direct
            .and_then(|r| (!r.phone.is_empty()).then_some(r.phone.as_str()))
            .or_else(|| pn_rec.and_then(|r| (!r.phone.is_empty()).then_some(r.phone.as_str())));
        (saved, uname, push, phone)
    }

    /// Resolves any chat row title — NEVER exposes raw `120363...@g.us` IDs on first login!
    pub fn resolve_chat_title(&self, chat: &ChatRow) -> String {
        let jid_s = chat.jid.as_str();
        if jid_s.ends_with("@g.us") {
            let n = self.group_titles.get(jid_s).unwrap_or(&chat.name).trim();
            if !n.is_empty()
                && !n.contains('@')
                && !n.starts_with('~')
                && !n.contains('\u{fffd}')
                && !n.chars().all(|c| c.is_ascii_digit() || c == '-')
            {
                return n.to_string();
            }
            return "WhatsApp Group (syncing…)".to_string();
        }
        if self.is_own_jid(jid_s) {
            let base = if let Some(ref uname) = self.own_username
                && !uname.trim().is_empty()
            {
                format!("@{}", uname.trim().trim_start_matches('@'))
            } else if !self.own_push_name.trim().is_empty() && self.own_push_name != "Me" {
                self.own_push_name.clone()
            } else {
                let resolved = self.resolve_contact_label(jid_s);
                if !resolved.is_empty() {
                    resolved
                } else {
                    "Me".to_string()
                }
            };
            return format!("{base} (You)");
        }
        let resolved = self.resolve_contact_label(jid_s);
        let resolved_is_digits = resolved.chars().all(|c| c.is_ascii_digit());
        if !resolved.is_empty() && !resolved.contains('@') && !resolved_is_digits {
            return resolved;
        }
        let cname = chat.name.trim();
        if !cname.is_empty()
            && !cname.contains('@')
            && !formatting::is_redacted_phone_mask(cname)
            && !cname.chars().all(|c| c.is_ascii_digit())
        {
            chat.name.clone()
        } else if !resolved.is_empty() {
            resolved
        } else {
            formatting::format_jid_human(jid_s)
        }
    }

    /// Exact WhatsApp Web Contact / Mention Resolution Priority:
    /// 1. Saved Address-Book Contact Name
    /// 2. Set WhatsApp `@username`
    /// 3. Peer Push Name (`~PushName`)
    /// 4. Formatted E.164 Phone Number (`+62 812-...`)
    pub fn resolve_contact_label(&self, jid_or_id: &str) -> String {
        let key = formatting::strip_jid_user(jid_or_id);
        if key.is_empty() {
            return String::new();
        }
        let (saved, uname, push, phone) = self.lookup_contact_parts(key);
        if saved.is_some() || uname.is_some() || push.is_some() || phone.is_some() {
            return formatting::pick_mention_label(
                saved,
                uname,
                push,
                phone.filter(|p| !jid_or_id.ends_with("@lid") || *p != key),
                if jid_or_id.ends_with("@lid") {
                    "WhatsApp user"
                } else {
                    key
                },
            );
        }
        if let Some(name) = self.chat_names.get(jid_or_id) {
            let cn = name.trim();
            if !cn.is_empty()
                && !cn.contains('@')
                && !formatting::is_redacted_phone_mask(cn)
                && !cn
                    .chars()
                    .all(|ch| ch.is_ascii_digit() || matches!(ch, '+' | '-' | ' '))
            {
                return cn.to_owned();
            }
        }
        formatting::format_jid_human(jid_or_id)
    }

    pub fn resolve_contact_phone_or_username(&self, jid_or_id: &str) -> String {
        let key = formatting::strip_jid_user(jid_or_id);
        if let Some(rec) = self.contact_records.get(key) {
            if !rec.phone.is_empty() && !(jid_or_id.ends_with("@lid") && rec.phone == key) {
                let formatted = formatting::format_e164_digits(&rec.phone);
                if !rec.username.is_empty() {
                    return format!("{formatted} · @{}", rec.username);
                }
                return formatted;
            }
            if !rec.username.is_empty() {
                return format!("@{}", rec.username);
            }
        }
        formatting::format_jid_human(jid_or_id)
    }

    pub fn resolve_group_sender_header(&self, sender_jid: &str) -> (String, Option<String>) {
        if self.is_own_jid(sender_jid) {
            return ("You".to_string(), None);
        }
        let key = formatting::strip_jid_user(sender_jid);
        let (saved, username, push, phone) = self.lookup_contact_parts(key);
        formatting::group_header(sender_jid, saved.or(username), push, phone)
    }

    /// Resolves `@<lid>` / `@<pn>` mentions inside any message body using exact Operator priority.
    pub fn resolve_message_body(&self, body: &str) -> String {
        formatting::resolve_mentions_in_text(body, |id_str| {
            Some(self.resolve_contact_label(&format!("{id_str}@lid")))
        })
    }

    /// FIX FOR SCREENSHOT 8: Never display raw `6281216881093@s.whatsapp.net` on Status Story Viewer!
    pub fn resolve_status_sender_name(&self, st: &StatusUpdateItem) -> String {
        let resolved = self.resolve_contact_label(&st.sender_jid);
        let resolved_is_phone_or_digits = resolved.starts_with('+')
            || resolved
                .chars()
                .all(|c| c.is_ascii_digit() || matches!(c, ' ' | '-' | '+'));
        if !resolved.is_empty() && !resolved.contains('@') && !resolved_is_phone_or_digits {
            return resolved;
        }
        if !st.sender_name.is_empty()
            && !st.sender_name.contains('@')
            && !formatting::is_redacted_phone_mask(&st.sender_name)
            && !st.sender_name.starts_with('+')
            && !st
                .sender_name
                .chars()
                .all(|c| c.is_ascii_digit() || matches!(c, ' ' | '-' | '+'))
        {
            return st.sender_name.clone();
        }
        if !resolved.is_empty() {
            return resolved;
        }
        formatting::format_jid_human(&st.sender_jid)
    }

    fn stop_typing(&mut self) {
        let Some((jid, _)) = self.typing_idle.take() else { return };
        if self.selected_jid.as_ref() == Some(&jid) { self.last_typing_sent_at = 0; }
        if self.other.selected_jid.as_ref() == Some(&jid) { self.other.last_typing_sent_at = 0; }
        if self.link_status == LinkStatus::Connected {
            self.send_cmd(WaCommand::SendChatState { chat_jid: jid, activity: ChatActivityKind::Idle });
        }
    }

    fn renew_typing(&mut self, jid: &Jid, cx: &mut Context<Self>) {
        if !self.window_active || self.app_locked || self.link_status != LinkStatus::Connected
            || self.active_tab != SidebarTab::Chats || self.voice_recorder.is_some() { return; }
        if self.typing_idle.as_ref().is_some_and(|(old, _)| old != jid) { self.stop_typing(); }
        let now = now_unix_secs();
        if self.typing_idle.is_none() || now.saturating_sub(self.last_typing_sent_at) >= 3 {
            self.last_typing_sent_at = now;
            self.send_cmd(WaCommand::SendChatState {
                chat_jid: jid.clone(), activity: ChatActivityKind::Typing,
            });
        }
        let wait = cx.background_executor().timer(Duration::from_secs(4));
        let target = jid.clone();
        let task = cx.spawn(async move |weak, cx| {
            wait.await;
            let _ = weak.update(cx, |app, _| {
                if app.typing_idle.as_ref().is_some_and(|(j, _)| j == &target) {
                    app.stop_typing();
                }
            });
        });
        self.typing_idle = Some((jid.clone(), task));
    }

    fn schedule_activity_expiry(&mut self, cx: &mut Context<Self>) {
        if self.activity_timer.is_some() { return; }
        let Some(deadline) = self.activities.next_deadline() else { return };
        let wait = cx.background_executor().timer(deadline.saturating_duration_since(std::time::Instant::now()));
        let epoch = self.session_epoch;
        self.activity_timer = Some(cx.spawn(async move |weak, cx| {
            wait.await;
            let _ = weak.update(cx, |app, cx| {
                if epoch != app.session_epoch { return; }
                app.activity_timer = None;
                if app.activities.expire(std::time::Instant::now()) { cx.notify(); }
                app.schedule_activity_expiry(cx);
            });
        }));
    }

    pub(crate) fn activity_label(&self, chat: &str) -> Option<String> {
        let key = self.avatar_key(chat);
        let mut labels = Vec::new();
        for (sender, kind) in self.activities.active(&key, std::time::Instant::now()) {
            let action = match kind {
                ChatActivityKind::RecordingAudio => "recording audio…",
                ChatActivityKind::Typing => "typing…",
                ChatActivityKind::Idle => continue,
            };
            if !chat.ends_with("@g.us") { return Some(action.into()); }
            let name = self.resolve_group_sender_header(sender).0;
            labels.push(format!("{name} {action}"));
        }
        if labels.is_empty() { return None; }
        labels.sort_unstable();
        Some(labels.join(", "))
    }

    fn update_activity(&mut self, chat: &str, sender: &str, kind: ChatActivityKind) -> bool {
        let chat = self.avatar_key(chat);
        let sender = if chat.ends_with("@g.us") { self.avatar_key(sender) } else { chat.clone() };
        if sender.is_empty() || self.is_own_jid(&sender) { return false; }
        self.activities.update(&chat, sender, kind, std::time::Instant::now())
    }

    pub(crate) fn sidebar_avatars(&mut self, indices: &Arc<Vec<usize>>, range: std::ops::Range<usize>, cx: &mut Context<Self>) {
        // uniform_list calls the processor for a single sizing row before the real viewport.
        if (range == (0..1) && indices.len() > 1) || !self.window_active
            || self.sidebar_avatar_range.as_ref() == Some(&range) { return; }
        self.sidebar_avatar_range = Some(range.clone());
        let indices = indices.clone();
        let wait = cx.background_executor().timer(Duration::from_millis(65));
        self.sidebar_settle = Some(cx.spawn(async move |weak, cx| {
            wait.await;
            let _ = weak.update(cx, |app, cx| {
                if !app.window_active || app.active_tab != SidebarTab::Chats || app.directory.open
                    || !app.sidebar_rows.as_ref().is_some_and(|rows| Arc::ptr_eq(&rows.indices, &indices)) {
                    app.sidebar_avatar_range = None;
                    return;
                }
                let Some(indices) = indices.get(range) else { return };
                let keys: Vec<_> = indices.iter().filter_map(|&ix| app.chats.get(ix))
                    .map(|chat| app.avatar_key(chat.jid.as_str())).collect();
                for key in &keys {
                    if let Some(ix) = app.avatar_order.iter().position(|old| old == key) {
                        app.avatar_order.remove(ix);
                        app.avatar_order.push_back(key.clone());
                    }
                }
                app.queue_visible_avatars(keys, cx);
            });
        }));
    }

    pub(crate) fn queue_visible_avatars(
        &mut self,
        jids: impl IntoIterator<Item = String>,
        cx: &mut Context<Self>,
    ) {
        if self.link_status != LinkStatus::Connected || self.app_locked {
            return;
        }
        let mut missing = false;
        for jid in jids {
            let jid = self.avatar_key(&jid);
            if !jid.contains('@') { continue; }
            if let Some(lid) = jid.strip_suffix("@lid")
                && self.lid_requested.insert(lid.to_owned())
                && self.cmd_tx.try_send(WaCommand::ResolveLid { jid: jid.clone() }).is_err()
            {
                self.lid_requested.remove(lid);
            }
            if self.lookup_avatar(&jid).is_none() {
                self.avatar_queue.enqueue(jid, true);
                missing = true;
            }
        }
        if missing && !self.avatar_deferred {
            self.avatar_deferred = true;
            let weak = cx.weak_entity();
            cx.defer(move |cx| {
                let _ = weak.update(cx, |app, _| {
                    app.avatar_deferred = false;
                    app.pump_avatars();
                });
            });
        }
    }

    fn pump_avatars(&mut self) {
        if self.app_locked || self.link_status != LinkStatus::Connected {
            return;
        }
        while let Some(jid) = self.avatar_queue.next() {
            if self.lookup_avatar(&jid).is_some() {
                self.avatar_queue.finish(&jid, None);
                continue;
            }
            let root = self.community_roots.contains(&jid);
            let cmd = WaCommand::FetchAvatarsBatch {
                jids: vec![(jid.clone(), root)],
            };
            if self.cmd_tx.try_send(cmd).is_err() {
                self.avatar_queue.finish(&jid, None);
                self.avatar_queue.enqueue(jid, true);
                break;
            }
        }
    }

    pub(crate) fn avatar_key(&self, raw: &str) -> String {
        let jid = if matches!(raw, "me" | "You") {
            self.own_jid.as_deref().or(self.own_lid.as_deref()).unwrap_or(raw)
        } else { raw };
        let user = formatting::strip_jid_user(jid);
        if jid.ends_with("@lid") {
            if let Some(record) = self.contact_records.get(user)
                && !record.phone.is_empty()
            {
                return format!("{}@s.whatsapp.net", record.phone);
            }
            return format!("{user}@lid");
        }
        if jid.ends_with("@s.whatsapp.net") || (!jid.contains('@') && !jid.is_empty() && jid.bytes().all(|b| b.is_ascii_digit())) {
            return format!("{user}@s.whatsapp.net");
        }
        jid.to_owned()
    }

    fn cached_avatar(&self, jid: &str, cache: &HashMap<String, Arc<RenderImage>>) -> Option<Arc<RenderImage>> {
        let key = self.avatar_key(jid);
        cache.get(&key).or_else(|| {
            let phone = key.strip_suffix("@s.whatsapp.net")?;
            let lid = self.alias_by_phone.get(phone)?;
            cache.get(&format!("{lid}@lid"))
        }).cloned()
    }

    pub fn lookup_avatar(&self, jid: &str) -> Option<Arc<RenderImage>> {
        self.cached_avatar(jid, &self.avatars)
    }

    pub fn lookup_blurred_avatar(&self, jid: &str) -> Option<Arc<RenderImage>> {
        self.cached_avatar(jid, &self.blurred_avatars)
    }

    /// Returns a real Gaussian-blurred media `RenderImage` for Privacy Blur media preview / gallery.
    pub fn lookup_blurred_media(&self, path: &Path) -> Option<Arc<RenderImage>> {
        self.blurred_media.get(path).cloned()
    }

    pub(crate) fn sidebar_indices(&mut self, cx: &App) -> (Arc<Vec<usize>>, usize, usize) {
        let minute = now_unix_secs() / 60;
        if minute != self.sidebar_minute || self.sidebar_rows.is_none() {
            self.sidebar_minute = minute;
            self.sidebar_text.clear();
            self.sidebar_avatar_range = None;
        }
        let key = SidebarFilter {
            query: self.search_input.read(cx).value().to_lowercase(),
            filter: self.chat_filter,
            archived: self.show_archived,
            hidden: self.settings.chat_lock_hide_chats,
            label: self.active_label_filter.clone(),
            custom: self.active_custom_list_filter.clone(),
        };
        if let Some(rows) = &self.sidebar_rows
            && rows.key == key
        {
            return (rows.indices.clone(), rows.archived, rows.unread);
        }
        let _timer = crate::profile::Timer::new("sidebar_filter");
        self.sidebar_avatar_range = None;
        let q = &key.query;
        let active_cl_jids: Option<HashSet<&str>> =
            self.active_custom_list_filter.as_ref().and_then(|id| {
                self.custom_lists
                    .iter()
                    .find(|cl| &cl.id == id)
                    .map(|cl| cl.chat_jids.iter().map(String::as_str).collect())
            });
        let indices: Arc<Vec<usize>> = Arc::new(
            self.chats
                .iter()
                .enumerate()
                .filter(|(_, c)| c.archived == self.show_archived)
                .filter(|(_, c)| match self.chat_filter {
                    ChatFilter::Locked => c.locked,
                    _ => !(c.locked && self.settings.chat_lock_hide_chats),
                })
                .filter(|(_, c)| match self.chat_filter {
                    ChatFilter::All => true,
                    ChatFilter::Unread => c.unread > 0,
                    ChatFilter::Favorites => c.favorite,
                    ChatFilter::Groups => c.jid.as_str().ends_with("@g.us"),
                    ChatFilter::Locked => c.locked,
                })
                .filter(|(_, c)| {
                    if let Some(jids) = &active_cl_jids {
                        jids.contains(c.jid.as_str())
                    } else {
                        true
                    }
                })
                .filter(|(_, c)| {
                    if let Some(lid) = &self.active_label_filter {
                        self.chat_labels
                            .get(c.jid.as_str())
                            .is_some_and(|s| s.contains(lid))
                    } else {
                        true
                    }
                })
                .filter(|(_, c)| {
                    if q.is_empty() {
                        true
                    } else {
                        let t = self.resolve_chat_title(c).to_lowercase();
                        t.contains(q.as_str()) || c.last_preview.to_lowercase().contains(q.as_str())
                    }
                })
                .map(|(i, _)| i)
                .collect(),
        );
        let archived = self.chats.iter().filter(|c| c.archived).count();
        let unread = self
            .chats
            .iter()
            .filter(|c| !c.archived && c.unread > 0)
            .count();
        self.sidebar_rows = Some(SidebarRows {
            key,
            indices: indices.clone(),
            archived,
            unread,
        });
        (indices, archived, unread)
    }

    /// Load a bounded page, then hydrate the rows visible in the selected pane.
    pub fn select_chat(&mut self, jid: Jid, window: &mut Window, cx: &mut Context<Self>) {
        let split = self.picking_split || self.right_focused;
        self.open_chat(jid, split, window, cx);
    }

    fn load_chat(&mut self, jid: Jid, messages: Vec<MessageRow>, cx: &mut Context<Self>) {
        self.stop_typing();
        self.once_media = None;
        self.close_file_preview();
        self.active_group_info = None;
        self.hovered_header = false;
        self.message_actions_target = None;
        self.show_header_menu = false;
        self.active_group_join_requests.clear();
        self.media_caption_input
            .update(cx, |input, cx| input.clear(cx));
        self.media_composer_idx = 0;
        self.show_media_composer = false;
        self.last_typing_sent_at = 0;
        self.viewport = None;
        self.show_picker = false;
        self.browser.search.update(cx, |input, cx| input.clear(cx));
        self.browser.reset_results();
        self.browser.tab = StickerTab::Recent;
        self.show_attach_menu = false;
        self.in_chat_search_input.update(cx, |i, cx| i.clear(cx));
        self.in_chat_date_input.update(cx, |i, cx| i.clear(cx));
        self.in_chat_search_match_ix = 0;
        self.in_chat_search_filter = InChatSearchFilter::All;
        self.in_chat_date_preset = InChatDatePreset::Any;
        if let Some(prev_jid) = self.selected_jid.as_ref()
            && prev_jid != &jid
            && !prev_jid.as_str().ends_with("@g.us")
        {
            self.send_cmd(WaCommand::UnsubscribePresence {
                jid: prev_jid.as_str().to_string(),
            });
        }
        self.selected_jid = Some(jid.clone());
        self.inspected_contact_jid = None;
        self.reply_target = None;
        self.context_menu = None;
        self.multi_select_mode = false;
        self.selected_message_ids.clear();
        self.jumped_message_id = None;
        self.smart_replies.clear();
        self.active_tab = SidebarTab::Chats;

        self.messages = messages;
        self.message_list_state.reset(self.messages.len());
        self.reload_reads(&jid, true);
        if let Some(first) = &self.unread_divider_msg_id {
            if !self.messages.iter().any(|m| m.id.as_str() == first) {
                match self.store.forward_page(&jid, None, MESSAGE_PAGE_SIZE) {
                    Ok((rows, more)) if !rows.is_empty() => {
                        self.messages = rows;
                        self.reads.more_recent = more;
                        self.reads.above_bottom = more;
                        self.message_list_state.reset(self.messages.len());
                    }
                    Err(e) => self.notice_banner = Some(format!("Could not load unread messages: {e}")),
                    _ => {}
                }
            }
            let ix = self.messages.iter().position(|m| m.id.as_str() == first).unwrap_or(0);
            self.message_list_state.scroll_to(gpui::ListOffset { item_ix: ix, offset_in_item: px(0.) });
        }
        if self.chats.iter().any(|c| c.jid == jid && c.unread > self.unread_divider_count && !c.locked)
            && self.store.set_chat_unread(&jid, 0).is_ok() {
            self.refresh_row(&jid);
            self.refresh_tray_unread();
        }

        let saved_draft = self
            .drafts_by_jid
            .get(jid.as_str())
            .cloned()
            .unwrap_or_default();
        self.composer_input
            .update(cx, |inp, cx| inp.set_value(saved_draft, cx));

        if let Some(assign) = self.chat_assignments.get_mut(jid.as_str())
            && !assign.opened
            && !assign.agent_id.is_empty()
        {
            assign.opened = true;
            let agent_id = assign.agent_id.clone();
            let _ = self.store.upsert_chat_assignment(assign);
            self.send_cmd(WaCommand::SetChatAssignmentOpened {
                chat_jid: jid.as_str().to_string(),
                agent_id,
                opened: true,
            });
        }


        if jid.as_str().ends_with("@g.us") {
            self.active_group_info = self.groups.get(jid.as_str());
            if let Some(serial) = self.groups.request(jid.as_str()) {
                self.send_cmd(WaCommand::FetchGroupInfo {
                    jid: jid.to_string(),
                    serial,
                });
            }
        } else {
            self.send_cmd(WaCommand::SubscribePresence {
                jid: jid.as_str().to_string(),
            });
        }
        self.hydrate_visible_chat_media_and_mentions(cx);
        self.ensure_motion_loop_if_needed(cx);
        cx.notify();
    }

    pub(crate) fn resume_visible_chats(&mut self, cx: &mut Context<Self>) {
        self.pump_media_sync(cx);
        if self.active_tab != SidebarTab::Chats || self.app_locked || !self.window_active {
            return;
        }
        self.hydrate_visible_chat_media_and_mentions(cx);
        cx.notify();
    }

    pub fn toggle_voice_pause(&mut self, cx: &mut Context<Self>) {
        if let Some(rec) = &self.voice_recorder {
            rec.set_paused(!rec.is_paused());
            cx.notify();
        }
    }

    pub fn preview_voice_recording(&mut self, cx: &mut Context<Self>) {
        if let Some(rec) = &self.voice_recorder {
            rec.set_paused(true);
            if let Some(decoded) = rec.preview_decoded()
                && let Ok(player) = ActiveAudioPlayer::start(
                    "voice_rec_preview".to_string(),
                    decoded,
                    self.voice_speed_x10,
                    &self.settings.audio_output_device,
                )
            {
                if let Some(prev) = self.active_audio_player.take() {
                    prev.stop();
                }
                self.active_audio_player = Some(player);
                self.playing_audio_id = Some("voice_rec_preview".to_string());
                self.notice_banner = Some("Previewing voice recording…".into());
            }
            cx.notify();
        }
    }

    pub fn discard_voice_recording(&mut self, cx: &mut Context<Self>) {
        if let Some(rec) = self.voice_recorder.take() {
            rec.discard();
            if let Some(chat_jid) = self.selected_jid.clone() {
                self.send_cmd(WaCommand::SendChatState {
                    chat_jid,
                    activity: ChatActivityKind::Idle,
                });
            }
            self.notice_banner = Some("Voice recording discarded.".into());
            cx.notify();
        }
    }

    pub fn cycle_voice_speed(&mut self, cx: &mut Context<Self>) {
        self.voice_speed_x10 = match self.voice_speed_x10 {
            10 => 15,
            15 => 20,
            _ => 10,
        };
        if let Some(p) = &self.active_audio_player {
            p.set_speed_x10(self.voice_speed_x10);
        }
        cx.notify();
    }

    pub fn scrub_voice_playback(&mut self, msg_id: &MessageId, frac: f32, cx: &mut Context<Self>) {
        if self.playing_audio_id.as_deref() != Some(msg_id.as_str()) {
            self.toggle_voice_playback(msg_id, cx);
        }
        if let Some(p) = &self.active_audio_player {
            p.seek_fraction(frac.clamp(0.0, 1.0));
        }
        cx.notify();
    }

    pub fn jump_to_message(&mut self, msg_id: &str, cx: &mut Context<Self>) {
        if let Some(ix) = self.messages.iter().position(|m| m.id.as_str() == msg_id) {
            self.message_list_state.scroll_to_reveal_item(ix);
            self.jumped_message_id = Some(msg_id.to_string());
            self.viewport = Some(ix.saturating_sub(5)..(ix + 6).min(self.messages.len()));
            self.hydrate_visible_chat_media_and_mentions(cx);
            cx.notify();
        }
    }

    pub fn scroll_to_bottom(&mut self, cx: &mut Context<Self>) {
        if self.reads.more_recent && let Some(jid) = &self.selected_jid {
            match self.store.load_messages(jid, MESSAGE_PAGE_SIZE) {
                Ok(latest) => {
                    self.messages = latest;
                    self.message_list_state.reset(self.messages.len());
                    self.reads.generation = self.reads.generation.wrapping_add(1);
                    self.reads.more_recent = false;
                }
                Err(e) => {
                    self.notice_banner = Some(format!("Could not load latest messages: {e}"));
                    cx.notify();
                    return;
                }
            }
        }
        if !self.messages.is_empty() {
            self.message_list_state.scroll_to(gpui::ListOffset {
                item_ix: self.messages.len(), offset_in_item: px(0.),
            });
            self.viewport = None;
            self.hydrate_visible_chat_media_and_mentions(cx);
            cx.notify();
        }
    }

    pub(crate) fn pick_attachments(&mut self, document: bool, media_only: bool, cx: &mut Context<Self>) {
        if self.attachment_busy { return; }
        self.show_attach_menu = false;
        cx.notify();
        let Some(chat) = self.selected_jid.clone() else { return };
        self.preview_generation = self.preview_generation.wrapping_add(1);
        let generation = self.preview_generation;
        cx.spawn(async move |weak, cx| {
            let mut dialog = rfd::AsyncFileDialog::new();
            if media_only {
                dialog = dialog.add_filter("Media", &["png", "jpg", "jpeg", "webp", "gif", "mp4", "mov", "mkv"]);
            }
            let Some(files) = dialog.pick_files().await else { return };
            let paths = files.into_iter().map(|file| file.path().to_owned()).collect();
            let _ = weak.update(cx, |app, cx| {
                if app.preview_generation == generation && app.selected_jid.as_ref() == Some(&chat) {
                    app.check_attachments(paths, document, cx);
                }
            });
        }).detach();
    }

    pub fn stage_external_paths(&mut self, paths: &[PathBuf], cx: &mut Context<Self>) {
        self.check_attachments(paths.to_vec(), false, cx);
    }

    pub(crate) fn paste_chat_image(
        &mut self,
        snapshot: Option<Arc<gpui::Image>>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.show_attach_menu = false;
        let Some(chat) = self.selected_jid.clone() else { return };
        if self.app_locked
            || self.active_tab != SidebarTab::Chats
            || self.inline_modal != InlineModal::None
        {
            return;
        }
        let generation = self.preview_generation;
        let session = self.session_epoch;
        let directory = self.paths.media_dir.clone();
        cx.spawn_in(window, async move |weak, cx| {
            let image = cx
                .background_executor()
                .spawn(async move {
                    if let Some(snapshot) = snapshot
                        && matches!(
                            snapshot.format,
                            gpui::ImageFormat::Png | gpui::ImageFormat::Jpeg
                                | gpui::ImageFormat::Webp | gpui::ImageFormat::Gif
                        )
                    {
                        UploadPath::clipboard_bytes(&directory, &snapshot.bytes)
                    } else {
                        os_integration::read_clipboard_image_to_png(&directory)
                    }
                })
                .await;
            let _ = weak.update_in(cx, |app, window, cx| {
                if app.preview_generation != generation
                    || app.session_epoch != session
                    || app.selected_jid.as_ref() != Some(&chat)
                    || app.app_locked
                    || app.active_tab != SidebarTab::Chats
                    || app.inline_modal != InlineModal::None
                {
                    return;
                }
                match image {
                    Ok(path) => {
                        app.show_picker = false;
                        app.stage_files([path], false, cx);
                        window.focus(&app.media_caption_input.read(cx).focus_handle(cx));
                    }
                    Err(err) => {
                        app.notice_banner = Some(format!("Could not paste image: {err}"));
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    fn check_attachments(&mut self, paths: Vec<PathBuf>, document: bool, cx: &mut Context<Self>) {
        let Some(chat) = self.selected_jid.clone() else { return };
        let generation = self.preview_generation;
        cx.spawn(async move |weak, cx| {
            let files = cx.background_executor().spawn(async move {
                paths.into_iter().filter(|p| p.metadata().is_ok_and(|m| m.is_file() && m.len() > 0))
                    .collect::<Vec<_>>()
            }).await;
            let _ = weak.update(cx, |app, cx| {
                if app.preview_generation != generation || app.selected_jid.as_ref() != Some(&chat)
                    || app.app_locked || app.active_tab != SidebarTab::Chats { return; }
                app.is_dragging_files = false;
                if files.is_empty() {
                    app.notice_banner = Some("No readable, non-empty files selected.".into());
                    cx.notify();
                    return;
                }
                app.stage_files(files.into_iter().map(UploadPath::from), document, cx);
            });
        }).detach();
    }

    fn stage_files(
        &mut self,
        paths: impl IntoIterator<Item = UploadPath>,
        document: bool,
        cx: &mut Context<Self>,
    ) {
        for p in paths {
            let fname = p
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("attachment")
                .to_string();
            let ext = p
                .extension()
                .and_then(|e| e.to_str())
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_default();
            let is_media = !document && matches!(
                ext.as_str(),
                "png" | "jpg" | "jpeg" | "webp" | "gif" | "mp4" | "mov" | "mkv"
            );
            self.staged_files.push(StagedAttachment {
                original: p.clone(),
                path: p,
                file_name: fname,
                as_document: !is_media,
                hd_quality: self.staged_hd_default,
                caption: String::new(),
                view_once: false,
                ptv: false,
                history: Default::default(),
                tool: EditTool::None,
                drag: Default::default(),
            });
        }
        if !self.staged_files.is_empty() {
            self.is_dragging_files = false;
            self.select_attachment(self.staged_files.len() - 1, cx);
            self.show_media_composer = true;
            self.notice_banner = None;
        }
        cx.notify();
    }

    pub(crate) fn select_attachment(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(item) = self.staged_files.get_mut(self.media_composer_idx) {
            item.drag = Default::default();
            item.tool = EditTool::None;
        }
        self.media_composer_idx = index.min(self.staged_files.len().saturating_sub(1));
        let Some(item) = self.staged_files.get(self.media_composer_idx) else {
            self.show_media_composer = false;
            return;
        };
        self.media_caption_input.update(cx, |input, cx| input.set_value(item.caption.clone(), cx));
        if !item.as_document && crate::types::is_image_extension(&item.path) {
            self.decode_image_async(item.path.to_path_buf(), Some(crate::media_cache::EDITOR_MAX_EDGE), cx);
        }
    }

    pub(crate) fn select_edit_tool(&mut self, tool: EditTool, cx: &mut Context<Self>) {
        if self.attachment_busy { return; }
        if let Some(item) = self.staged_files.get_mut(self.media_composer_idx) {
            item.tool = if item.tool == tool { EditTool::None } else { tool };
            item.drag = Default::default();
            cx.notify();
        }
    }

    pub fn send_staged_files(&mut self, cx: &mut Context<Self>) {
        if self.staged_files.iter().any(|item| item.tool == EditTool::Crop || item.drag.dragging) {
            self.notice_banner = Some("Finish editing or cancel the selection before sending.".into());
            cx.notify();
            return;
        }
        if self.attachment_busy {
            self.notice_banner = Some("Wait for the current image edit to finish.".into());
            cx.notify();
            return;
        }
        let Some(chat_jid) = self.selected_jid.clone() else {
            return;
        };
        if self.staged_files.is_empty() {
            return;
        }
        if self.app_locked
            || self.link_status != LinkStatus::Connected
            || self
                .active_group_info
                .as_ref()
                .is_some_and(|g| !g.i_am_participant || (g.is_announcement() && !g.i_am_admin))
        {
            self.notice_banner = Some("Cannot send attachments in this chat right now.".into());
            cx.notify();
            return;
        }
        let tx = self.cmd_tx.clone();
        let Ok(permits) = tx.try_reserve_many(self.staged_files.len()) else {
            self.notice_banner = Some("Send queue busy. Your attachments are still here.".into());
            cx.notify();
            return;
        };
        if let Some(item) = self.staged_files.get_mut(self.media_composer_idx) {
            item.caption = self.media_caption_input.read(cx).value().trim().to_owned();
        }
        let caption_text = self.composer_input.read(cx).value().trim().to_string();
        let ephemeral_secs = self
            .chats
            .iter()
            .find(|c| c.jid.as_str() == chat_jid.as_str())
            .map(|c| c.disappearing_secs)
            .unwrap_or(0);
        let batch = std::mem::take(&mut self.staged_files);
        self.show_media_composer = false;
        self.media_composer_idx = 0;
        self.media_caption_input.update(cx, |inp, cx| inp.clear(cx));
        let count = batch.len();
        let uses_draft = batch[0].caption.trim().is_empty() && !caption_text.is_empty();
        for (idx, (item, permit)) in batch.into_iter().zip(permits).enumerate() {
            let cap = if !item.caption.trim().is_empty() {
                Some(item.caption.trim().to_string())
            } else if idx == 0 && !caption_text.is_empty() {
                Some(caption_text.clone())
            } else {
                None
            };
            let local_id = MessageId::new(format!("stg_{}_{}", now_unix_secs_ms(), idx));
            if item.as_document {
                let file_name = if item.history.operations().is_empty() {
                    item.file_name
                } else {
                    Path::new(&item.file_name).with_extension("png").to_string_lossy().into_owned()
                };
                permit.send(WaCommand::SendDocument {
                    local_id,
                    chat_jid: chat_jid.clone(),
                    path: item.path,
                    file_name,
                    mime_type: None,
                    caption: cap,
                    view_once: false,
                    ephemeral_secs,
                });
            } else {
                let is_vid = item
                    .path
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| {
                        e.eq_ignore_ascii_case("mp4")
                            || e.eq_ignore_ascii_case("mov")
                            || e.eq_ignore_ascii_case("mkv")
                    });
                if is_vid {
                    permit.send(WaCommand::SendVideo {
                        local_id,
                        chat_jid: chat_jid.clone(),
                        path: item.path.to_path_buf(),
                        caption: cap,
                        mime_type: Some("video/mp4".into()),
                        view_once: item.view_once,
                        ptv: item.ptv,
                        ephemeral_secs,
                    });
                } else {
                    permit.send(WaCommand::SendImage {
                        local_id,
                        chat_jid: chat_jid.clone(),
                        path: item.path,
                        caption: cap,
                        mime_type: None,
                        jpeg_thumbnail: None,
                        view_once: item.view_once,
                        ephemeral_secs,
                        hd_quality: item.hd_quality,
                    });
                }
            }
        }
        self.notice_banner = Some(format!("Sending {count} staged file(s)…"));
        if uses_draft {
            self.composer_input.update(cx, |inp, cx| inp.clear(cx));
            self.drafts_by_jid.remove(chat_jid.as_str());
            if self.store.save_draft(&chat_jid, "").is_err() {
                self.notice_banner = Some("Could not clear saved draft.".into());
            }
        }
        cx.notify();
    }

    pub fn toggle_message_selection(&mut self, msg_id: &str, cx: &mut Context<Self>) {
        self.multi_select_mode = true;
        if !self.selected_message_ids.remove(msg_id) {
            self.selected_message_ids.insert(msg_id.to_string());
        }
        if self.selected_message_ids.is_empty() {
            self.multi_select_mode = false;
        }
        cx.notify();
    }

    pub fn bulk_star_selected(&mut self, cx: &mut Context<Self>) {
        let Some(chat_jid) = self.selected_jid.clone() else {
            return;
        };
        let ids: Vec<String> = self.selected_message_ids.drain().collect();
        for id in &ids {
            let update_info = self
                .messages
                .iter_mut()
                .find(|m| m.id.as_str() == id)
                .map(|m| {
                    m.starred = !m.starred;
                    (
                        m.id.clone(),
                        m.direction == MessageDirection::Outgoing,
                        m.starred,
                    )
                });
            if let Some((mid, from_me, starred)) = update_info {
                let _ = self.store.set_message_starred(&mid, starred);
                self.send_cmd(WaCommand::StarMessage {
                    chat_jid: chat_jid.clone(),
                    message_id: mid,
                    from_me,
                    starred,
                });
            }
        }
        self.multi_select_mode = false;
        self.notice_banner = Some(format!("Updated star on {} message(s).", ids.len()));
        cx.notify();
    }

    pub fn bulk_copy_selected(&mut self, cx: &mut Context<Self>) {
        let combined: String = self
            .messages
            .iter()
            .filter(|m| self.selected_message_ids.contains(m.id.as_str()))
            .map(|m| {
                let who = self.resolve_contact_label(&m.sender);
                format!("[{who}] {}", formatting::strip_mention_markers(&m.body))
            })
            .collect::<Vec<_>>()
            .join("\n");
        if let Ok(mut cb) = arboard::Clipboard::new() {
            let _ = cb.set_text(combined);
        }
        let n = self.selected_message_ids.len();
        self.selected_message_ids.clear();
        self.multi_select_mode = false;
        self.notice_banner = Some(format!("Copied {n} message(s) to clipboard."));
        cx.notify();
    }

    pub fn bulk_delete_selected(&mut self, for_everyone: bool, cx: &mut Context<Self>) {
        let Some(chat_jid) = self.selected_jid.clone() else {
            return;
        };
        let ids: Vec<String> = self.selected_message_ids.drain().collect();
        for id in &ids {
            if let Some(m) = self.messages.iter().find(|m| m.id.as_str() == id).cloned() {
                if for_everyone && m.direction == MessageDirection::Outgoing {
                    self.send_cmd(WaCommand::RevokeMessage {
                        chat_jid: chat_jid.clone(),
                        message_id: m.id.clone(),
                    });
                    let _ = self.store.mark_message_deleted(&m.id);
                } else {
                    self.send_cmd(WaCommand::DeleteMessageForMe {
                        chat_jid: chat_jid.clone(),
                        message_id: m.id.clone(),
                        from_me: m.direction == MessageDirection::Outgoing,
                        ts: m.ts,
                    });
                    let _ = self.store.delete_message_local(&m.id);
                }
            }
        }
        self.messages
            .retain(|m| !ids.iter().any(|id| id == m.id.as_str()));
        self.message_list_state.reset(self.messages.len());
        self.multi_select_mode = false;
        self.notice_banner = Some(format!("Deleted {} message(s).", ids.len()));
        cx.notify();
    }

    pub fn toggle_chat_favorite(&mut self, jid: &Jid, cx: &mut Context<Self>) {
        if let Some(c) = self.chats.iter_mut().find(|c| &c.jid == jid) {
            c.favorite = !c.favorite;
            self.sidebar_rows = None;
            let _ = self.store.set_chat_favorite(jid, c.favorite);
        }
        let fav_jids: Vec<String> = self
            .chats
            .iter()
            .filter(|c| c.favorite)
            .map(|c| c.jid.as_str().to_string())
            .collect();
        self.send_cmd(WaCommand::SyncFavorites {
            chat_jids: fav_jids,
        });
        cx.notify();
    }

    pub fn toggle_chat_locked(&mut self, jid: &Jid, cx: &mut Context<Self>) {
        if let Some(c) = self.chats.iter_mut().find(|c| &c.jid == jid) {
            c.locked = !c.locked;
            self.sidebar_rows = None;
            let locked = c.locked;
            let _ = self.store.set_chat_locked(jid, locked);
            self.send_cmd(WaCommand::SetChatLocked {
                chat_jid: jid.clone(),
                locked,
            });
            self.notice_banner = Some(if locked {
                "Chat locked and synced.".into()
            } else {
                "Chat unlocked and synced.".into()
            });
        }
        cx.notify();
    }

    pub fn apply_composer_format(&mut self, prefix: &str, suffix: &str, cx: &mut Context<Self>) {
        let current = self.composer_input.read(cx).value().to_string();
        let updated = if current.trim().is_empty() {
            format!("{prefix}{suffix}")
        } else {
            format!("{prefix}{current}{suffix}")
        };
        self.composer_input
            .update(cx, |inp, cx| inp.set_value(updated, cx));
        cx.notify();
    }

    pub fn run_cross_account_super_search(&mut self, cx: &mut Context<Self>) {
        let q = self.super_search_input.read(cx).value().trim().to_string();
        if q.is_empty() {
            self.super_search_hits.clear();
            cx.notify();
            return;
        }
        if !self.settings.fts5_super_search_enabled {
            self.notice_banner = Some("Enable FTS5 Super Search in Power Lab first.".into());
            cx.notify();
            return;
        }
        self.super_search_hits = LocalStore::search_cross_account_fts5(
            &self.account_registry,
            &self.root_data_dir,
            &q,
            self.super_search_voice_only,
            60,
        );
        cx.notify();
    }

    pub fn refresh_unified_inbox(&mut self, cx: &mut Context<Self>) {
        if self.settings.unified_inbox_enabled {
            self.unified_chats =
                LocalStore::load_unified_inbox(&self.account_registry, &self.root_data_dir, 40);
        } else {
            self.unified_chats.clear();
            self.show_unified_inbox = false;
        }
        cx.notify();
    }

    pub(crate) fn refresh_tray_unread(&mut self) {
        // The sidebar is paginated, but the tray represents the entire account.
        if let Ok(total) = self.store.unread_total() {
            self.tray.update_unread(total);
        }
    }

    pub fn toggle_voice_recording(&mut self, cx: &mut Context<Self>) {
        self.stop_typing();
        let Some(chat_jid) = self.selected_jid.clone() else {
            return;
        };
        if let Some(rec) = self.voice_recorder.take() {
            self.send_cmd(WaCommand::SendChatState {
                chat_jid: chat_jid.clone(),
                activity: ChatActivityKind::Idle,
            });
            match rec.finish_encode() {
                Ok(note) => {
                    let local_id = MessageId::new(format!("ptt_{}", now_unix_secs_ms()));
                    self.send_cmd(WaCommand::SendAudio {
                        local_id,
                        chat_jid,
                        path: note.path,
                        mime_type: Some("audio/ogg; codecs=opus".into()),
                        ptt: true,
                        view_once: false,
                        duration_secs: Some(note.duration_secs.max(1)),
                        waveform: Some(note.waveform),
                        ephemeral_secs: 0,
                    });
                    self.notice_banner = Some("Voice note sent.".into());
                }
                Err(e) => {
                    self.notice_banner = Some(format!("Voice note error: {e}"));
                }
            }
            cx.notify();
            return;
        }
        let out_path = self
            .paths
            .media_dir
            .join(format!("ptt_{}.ogg", now_unix_secs_ms()));
        match NativeVoiceRecorder::start(out_path, &self.settings.audio_input_device) {
            Ok(rec) => {
                self.voice_recorder = Some(rec);
                self.send_cmd(WaCommand::SendChatState {
                    chat_jid,
                    activity: ChatActivityKind::RecordingAudio,
                });
                self.notice_banner = Some("Recording voice note… click Mic again to send.".into());
            }
            Err(e) => {
                self.notice_banner = Some(format!("Microphone unavailable: {e}"));
            }
        }
        cx.notify();
    }

    fn hydrate_visible_chat_media_and_mentions(&mut self, cx: &mut Context<Self>) {
        if self.active_tab != SidebarTab::Chats
            || self.app_locked
            || !self.window_active
            || self.show_narrow_sidebar
        {
            return;
        }
        let mut stickers = HashSet::new();
        let previous = std::mem::take(&mut self.image_queue.timeline);
        self.hydrate_pane(false, &mut stickers, cx);
        if self.other.selected_jid.is_some() && !self.compact_split {
            self.hydrate_pane(true, &mut stickers, cx);
        }
        self.timeline_stickers = stickers;
        self.refresh_stickers(cx);
        self.trim_old_jobs(&previous);
        self.schedule_idle_trim(cx);
    }
    fn hydrate_pane(&mut self, other: bool, stickers: &mut HashSet<PathBuf>, cx: &mut Context<Self>) {
        let (selected, messages, viewport) = if other {
            (&self.other.selected_jid, &self.other.messages, &self.other.viewport)
        } else {
            (&self.selected_jid, &self.messages, &self.viewport)
        };
        let mut avatars = Vec::new();
        if let Some(jid) = selected
            && self.lookup_avatar(jid.as_str()).is_none()
        {
            avatars.push(jid.to_string());
        }
        let mut paths_to_decode = Vec::new();
        let mut dl_queue = Vec::new();
        let mut lids_to_resolve = Vec::new();

        let n = messages.len();
        let range = viewport.clone().unwrap_or(0..0);
        for m in messages[range.start.min(n)..range.end.min(n)]
            .iter()
            .rev()
        {
            // Resolve unresolved group sender LIDs AND quoted reply sender LIDs (GitHub parity!)
            for raw_s in std::iter::once(m.sender.as_str())
                .chain(m.reply_to.as_ref().map(|q| q.sender.as_str()))
            {
                if raw_s.ends_with("@lid")
                    || (!raw_s.contains('@')
                        && raw_s.len() >= 13
                        && raw_s.chars().all(|c| c.is_ascii_digit()))
                {
                    let su = formatting::strip_jid_user(raw_s).to_string();
                    let has_pn = self
                        .contact_records
                        .get(&su)
                        .is_some_and(|r| !r.phone.is_empty());
                    if !has_pn
                        && lids_to_resolve.len() < 12
                        && self.lid_requested.insert(su.clone())
                    {
                        lids_to_resolve.push(format!("{su}@lid"));
                    }
                }
                if raw_s.contains('@') || (!raw_s.is_empty() && raw_s.bytes().all(|b| b.is_ascii_digit())) {
                    let av_k = if raw_s.contains('@') {
                        raw_s.to_string()
                    } else {
                        format!("{raw_s}@s.whatsapp.net")
                    };
                    if self.lookup_avatar(&av_k).is_none() {
                        avatars.push(av_k);
                    }
                }
            }
            for num_id in formatting::extract_numeric_mentions(&m.body) {
                if !self.contact_records.contains_key(&num_id)
                    && lids_to_resolve.len() < 12
                    && self.lid_requested.insert(num_id.clone())
                {
                    lids_to_resolve.push(format!("{num_id}@lid"));
                }
            }
            if let Some(att) = &m.media
                && !m.rich.view_once && !m.rich.view_once_opened && !m.rich.view_once_unavailable
                && !m.deleted
            {
                if let Some(tp) = &att.thumb_path {
                    self.image_queue.timeline.insert(tp.clone());
                    if !self.media_images.contains_key(tp) && att.local_path.as_ref() != Some(tp) {
                        paths_to_decode.push(tp.clone());
                    }
                }
                if let Some(lp) = &att.local_path {
                    self.image_queue.timeline.insert(lp.clone());
                    if !self.media_images.contains_key(lp)
                        && matches!(att.kind, MediaKind::Image | MediaKind::Sticker)
                    {
                        paths_to_decode.push(lp.clone());
                    }
                    if matches!(att.kind, MediaKind::Sticker | MediaKind::Gif)
                        && !(self.privacy_blur.enabled
                            && self.privacy_blur.blur_media
                            && !self.privacy_blur.unblur_on_hover)
                    {
                        stickers.insert(lp.clone());
                    }
                } else if m.rich.download_meta.is_some()
                    && att.file_size <= crate::runtime::AUTO_MEDIA_LIMIT
                    && self.settings.auto_download_config().allows(att.kind)
                    && !self
                        .media_failed
                        .contains(&format!("{}/{}", m.chat_jid, m.id.as_str()))
                {
                    dl_queue.push((
                        m.chat_jid.clone(),
                        m.id.clone(),
                        att.kind,
                        att.mime_type.clone(),
                        att.file_name.clone(),
                        m.rich.download_meta.clone(),
                        m.sender.clone(),
                        m.direction == MessageDirection::Outgoing,
                    ));
                }
            }
        }

        if !avatars.is_empty() {
            self.queue_visible_avatars(avatars, cx);
        }
        for lid in lids_to_resolve.into_iter().take(12) {
            self.send_cmd(WaCommand::ResolveLid { jid: lid });
        }
        for (chat_jid, message_id, kind, mime_type, file_name, descriptor, sender, from_me) in dl_queue
        {
            self.submit_media(WaCommand::DownloadMedia {
                background: false,
                chat_jid,
                message_id,
                kind,
                mime_type,
                file_name,
                sender_jid: Some(sender),
                from_me,
                view_once_meta: descriptor,
            }, cx);
        }
        for p in paths_to_decode {
            self.decode_image_async(p, Some(640), cx);
        }
    }

    fn pause_visual_media(&mut self) {
        if self.selected_status_id.is_some() {
            self.story_paused = true;
            if let Some(audio) = &self.story_audio { audio.set_playing(false); }
        }
        for player in [
            &mut self.story_video_player,
            &mut self.lightbox_video_player,
            &mut self.video_pip_player,
        ].into_iter().flatten() {
            if player.playing { player.toggle_play(); }
        }
    }

    fn motion_delay(&self) -> Option<u64> {
        if !self.window_active || self.app_locked {
            return None;
        }
        let video = matches!(&self.once_media, Some(OnceMedia::Video(v)) if v.playing)
            || (self.active_tab == SidebarTab::Status && self.story_video_player.as_ref().is_some_and(|v| v.playing))
            || self
                .lightbox_video_player
                .as_ref()
                .is_some_and(|v| v.playing)
            || self.video_pip_player.as_ref().is_some_and(|v| v.playing)
            || (self.status_ready() && !self.story_paused);
        let stickers = self.active_tab == SidebarTab::Chats
            && !self.stickers_covered
            && !self.settings.reduced_motion
            && !self.show_narrow_sidebar
            && !(self.privacy_blur.enabled && self.privacy_blur.blur_media);
        let delay = if stickers {
            self.anim_cache.delay(&self.image_queue.visible)
        } else {
            None
        };
        delay
            .into_iter()
            .chain(video.then_some(40))
            .min()
            .map(|ms| ms.clamp(1, 250))
    }

    pub(crate) fn ensure_motion_loop_if_needed(&mut self, cx: &mut Context<Self>) {
        if self.motion_loop_running {
            return;
        }
        let Some(mut delay) = self.motion_delay() else {
            return;
        };
        self.motion_loop_running = true;
        cx.spawn(async move |weak, cx| {
            let mut previous = std::time::Instant::now();
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(delay))
                    .await;
                let next = weak
                    .update(cx, |this, cx| {
                        if this.motion_delay().is_none() {
                            this.motion_loop_running = false;
                            return None;
                        }
                        let dt = previous.elapsed().as_millis().max(1) as u64;
                        previous = std::time::Instant::now();
                        let mut redraw = false;
                        if this.active_tab == SidebarTab::Chats
                            && !this.stickers_covered
                            && !this.settings.reduced_motion
                            && !this.show_narrow_sidebar
                            && !(this.privacy_blur.enabled && this.privacy_blur.blur_media)
                        {
                            redraw = this.anim_cache.advance(&this.image_queue.visible, dt, cx);
                        }
                        if let Some(OnceMedia::Video(video)) = &mut this.once_media && video.playing {
                            redraw |= video.advance(dt);
                        }
                        for video in [
                            &mut this.story_video_player,
                            &mut this.lightbox_video_player,
                            &mut this.video_pip_player,
                        ]
                        .into_iter()
                        .flatten()
                        {
                            if video.playing {
                                let _ = video.advance(dt);
                                redraw = true;
                            }
                        }
                        if !this.story_paused && this.status_ready() {
                            this.story_progress = if let Some(v) = &this.story_video_player {
                                if v.playing { v.progress() } else { 1. }
                            } else if let Some(a) = &this.story_audio {
                                if a.is_finished() { 1. } else { a.progress() }
                            } else {
                                let duration = this
                                    .current_status()
                                    .map_or(5000., |s| crate::status::reading_ms(&s.body));
                                this.story_progress + dt as f32 / duration
                            };
                            if this.story_progress >= 1. {
                                this.step_status(1, cx);
                            }
                            redraw = true;
                        }
                        if redraw {
                            cx.notify();
                        }
                        let next = this.motion_delay();
                        this.motion_loop_running = next.is_some();
                        next
                    })
                    .ok()
                    .flatten();
                let Some(ms) = next else { break };
                delay = ms;
            }
        })
        .detach();
    }

    // ---- Messaging & Action Helpers ----

    pub fn send_composer_text(&mut self, cx: &mut Context<Self>) {
        let Some(chat_jid) = self.selected_jid.clone() else {
            return;
        };
        let raw_text = self.composer_input.read(cx).value().trim().to_string();
        let text = if self.settings.replace_text_with_emoji {
            formatting::replace_emoticons(&raw_text)
        } else {
            raw_text
        };
        if text.is_empty() {
            return;
        }
        if self.active_group_info.as_ref().is_some_and(|g| {
            g.jid == chat_jid.as_str()
                && (!g.i_am_participant || (g.is_announcement() && !g.i_am_admin))
        }) {
            self.notice_banner = Some("You cannot post in this group.".into());
            cx.notify();
            return;
        }
        if self.app_locked || self.link_status != LinkStatus::Connected {
            self.notice_banner = Some("Reconnect to send your draft.".into());
            cx.notify();
            return;
        }
        let tx = self.cmd_tx.clone();
        let Ok(permit) = tx.try_reserve() else {
            self.notice_banner = Some("Send queue busy. Your draft is still here.".into());
            cx.notify();
            return;
        };
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let local_id = MessageId::new(format!(
            "loc_{}_{}",
            now_unix_secs_ms(),
            SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        let reply_to = self.reply_target.take();
        let ephemeral_secs = self
            .chats
            .iter()
            .find(|c| c.jid.as_str() == chat_jid.as_str())
            .map(|c| c.disappearing_secs)
            .unwrap_or(0);
        // Insert optimistic outgoing message immediately so it renders with zero latency!
        let optimistic = MessageRow {
            id: local_id.clone(),
            chat_jid: chat_jid.clone(),
            sender: "You".into(),
            direction: MessageDirection::Outgoing,
            body: text.clone(),
            ts: now_unix_secs(),
            media: None,
            starred: false,
            status: MessageStatus::Pending,
            reply_to: reply_to.clone(),
            reactions: Vec::new(),
            edited: false,
            deleted: false,
            forwarded: false,
            rich: RichMessagePayload::default(),
        };
        if let Err(e) = self.store.insert_message(&optimistic, false) {
            self.reply_target = reply_to;
            self.notice_banner = Some(format!("Could not save message: {e}"));
            cx.notify();
            return;
        }
        self.composer_input.update(cx, |inp, cx| inp.clear(cx));
        self.drafts_by_jid.remove(chat_jid.as_str());
        if self.store.save_draft(&chat_jid, "").is_err() {
            self.notice_banner = Some("Could not clear saved draft.".into());
        }
        self.stop_typing();

        if self.reads.more_recent {
            self.scroll_to_bottom(cx);
        } else {
            let end = self.messages.len();
            self.messages.push(optimistic);
            self.message_list_state.splice(end..end, 1);
            self.message_list_state.scroll_to_reveal_item(end);
        }
        self.viewport = None;
        self.refresh_row(&chat_jid);
        if self.settings.outgoing_sounds {
            os_integration::play_sound_cue(false, &self.settings.audio_output_device);
        }

        permit.send(WaCommand::SendText {
            local_id,
            chat_jid,
            text,
            reply_to,
            forwarded: false,
            mentioned_jids: Vec::new(),
            ephemeral_secs,
            disable_link_preview: self.settings.disable_link_previews,
        });
        cx.notify();
    }

    pub fn send_reaction(&mut self, msg_id: &MessageId, emoji: &str, cx: &mut Context<Self>) {
        if let Some(m) = self.messages.iter_mut().find(|m| &m.id == msg_id && !m.deleted) {
            if m.status == MessageStatus::Pending || self.link_status != LinkStatus::Connected {
                self.notice_banner = Some("Wait for the message to finish sending and reconnect to react.".into());
                cx.notify();
                return;
            }
            let from_me = m.direction == MessageDirection::Outgoing;
            let participant = (!from_me && m.chat_jid.as_str().ends_with("@g.us"))
                .then(|| m.sender.clone()).filter(|s| s.contains('@'));
            let remove = m.reactions.iter().any(|r| r.sender_jid == "You" && r.emoji == emoji);
            let emoji = if remove { "" } else { emoji };
            let cmd = WaCommand::SendReaction {
                chat_jid: m.chat_jid.clone(),
                message_id: m.id.clone(),
                from_me,
                participant,
                emoji: emoji.to_string(),
            };
            if self.cmd_tx.try_send(cmd).is_ok() {
                crate::types::MessageReaction::set(&mut m.reactions, "You", emoji);
                self.invalidate_message(msg_id);
            } else {
                self.notice_banner = Some("Could not queue the reaction. Please try again.".into());
            }
            cx.notify();
        }
    }

    pub fn start_reply(&mut self, msg_id: &MessageId, cx: &mut Context<Self>) {
        if let Some(m) = self.messages.iter().chain(&self.gallery).find(|m| &m.id == msg_id) {
            self.reply_target = Some(ReplyQuote {
                message_id: m.id.as_str().to_string(),
                sender: m.sender.clone(),
                preview: m.body.clone(),
            });
            cx.notify();
        }
    }

    pub fn toggle_star(&mut self, msg_id: &MessageId, cx: &mut Context<Self>) {
        let cmd = if let Some(m) = self.messages.iter_mut().chain(&mut self.gallery).find(|m| &m.id == msg_id) {
            if self.store.set_message_starred(&m.id, !m.starred).is_err() {
                self.notice_banner = Some("Could not save star.".into());
                cx.notify();
                return;
            }
            m.starred = !m.starred;
            Some(WaCommand::StarMessage {
                chat_jid: m.chat_jid.clone(),
                message_id: m.id.clone(),
                from_me: m.direction == MessageDirection::Outgoing,
                starred: m.starred,
            })
        } else {
            None
        };
        if let Some(cmd) = cmd {
            if let WaCommand::StarMessage { starred, .. } = &cmd
                && let Some(item) = self.gallery.iter_mut().find(|m| &m.id == msg_id) {
                item.starred = *starred;
            }
            self.send_cmd(cmd);
            cx.notify();
        }
    }

    fn submit_media(&mut self, cmd: WaCommand, cx: &mut Context<Self>) {
        let WaCommand::DownloadMedia {
            chat_jid,
            message_id,
            ..
        } = &cmd
        else {
            return;
        };
        let key = format!("{chat_jid}/{}", message_id.as_str());
        if self.media_dl_requested.insert(key.clone()) {
            self.media_failed.remove(&key);
            if self.cmd_tx.try_send(cmd).is_err() {
                self.media_dl_requested.remove(&key);
                self.media_failed.insert(key);
                self.notice_banner = Some("Download queue busy. Try again.".into());
                return;
            }
            // The bridge normally reports success or failure within 75 seconds.
            // A dropped event or disconnect must not leave the last frame stuck.
            cx.spawn(async move |weak, cx| {
                cx.background_executor().timer(Requests::TIMEOUT).await;
                let _ = weak.update(cx, |app, cx| {
                    if app.media_dl_requested.expire(&key) {
                        if app.pending_document.as_ref().is_some_and(|(chat, id)| {
                            format!("{chat}/{}", id.as_str()) == key
                        }) {
                            app.pending_document = None;
                        }
                        app.media_failed.insert(key.clone());
                        app.finish_media_sync(&key, cx);
                        cx.notify();
                    }
                });
            }).detach();
        }
    }

    pub(crate) fn media_label(&self, m: &MessageRow) -> &'static str {
        let key = format!("{}/{}", m.chat_jid, m.id.as_str());
        if m.deleted || m.rich.view_once_opened || m.rich.view_once_unavailable { return "Unavailable"; }
        if self.media_dl_requested.active(&key) { return "Downloading…"; }
        if self.media_failed.contains(&key) { return "Retry download"; }
        let Some(att) = &m.media else { return "Unavailable"; };
        let Some(path) = &att.local_path else { return "Download"; };
        if self.image_queue.failed.contains(path) { return "Retry download"; }
        if matches!(att.kind, MediaKind::Image | MediaKind::Sticker) && !self.media_images.contains_key(path) {
            return self.image_queue.decode_state(path);
        }
        "Open"
    }

    pub fn request_download_media(&mut self, msg_id: &MessageId, cx: &mut Context<Self>) {
        if let Some(m) = self.messages.iter().chain(&self.gallery).find(|m| &m.id == msg_id && self.selected_jid.as_ref() == Some(&m.chat_jid))
            && !m.deleted
            && !m.rich.view_once_opened
            && !m.rich.view_once_unavailable
            && let Some(att) = &m.media
        {
            if matches!(att.kind, MediaKind::Image | MediaKind::Sticker)
                && let Some(path) = att.local_path.clone()
                && !self.image_queue.failed.contains(&path)
                && !m.rich.view_once
            {
                self.decode_image_async(path, Some(640), cx);
                return;
            }
            self.submit_media(WaCommand::DownloadMedia {
                background: false,
                chat_jid: m.chat_jid.clone(),
                message_id: m.id.clone(),
                kind: att.kind,
                mime_type: att.mime_type.clone(),
                file_name: att.file_name.clone(),
                sender_jid: Some(m.sender.clone()),
                from_me: m.direction == MessageDirection::Outgoing,
                view_once_meta: if m.rich.view_once { m.rich.view_once_meta.clone() } else { m.rich.download_meta.clone() },
            }, cx);
            cx.notify();
        }
    }

    pub(crate) fn load_gallery(&mut self, page: usize, cx: &mut Context<Self>) {
        let Some(jid) = self.selected_jid.clone() else { return };
        self.hovered_media_gallery_id = None;
        self.pending_document = None;
        self.preview_generation = self.preview_generation.wrapping_add(1);
        self.right_drawer = RightDrawerMode::MediaGallery;
        self.gallery_request = self.gallery_request.wrapping_add(1);
        let request = self.gallery_request;
        let kind = match self.media_gallery_tab {
            MediaGalleryTab::Media => "media", MediaGalleryTab::Docs => "docs", MediaGalleryTab::Links => "links",
        };
        let path = self.paths.messages_db.clone();
        self.gallery_busy = true;
        self.gallery_page = page;
        self.gallery.clear();
        self.gallery_more = false;
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let key = jid.clone();
            let result = cx.background_executor().spawn(async move {
                LocalStore::gallery_page(&path, &key, kind, page)
            }).await;
            let _ = weak.update(cx, |app, cx| {
                if app.gallery_request != request || app.selected_jid.as_ref() != Some(&jid)
                    || app.right_drawer != RightDrawerMode::MediaGallery || app.app_locked { return; }
                app.gallery_busy = false;
                match result {
                    Ok((rows, more)) => { app.gallery = rows; app.gallery_more = more; }
                    Err(e) => app.notice_banner = Some(format!("Gallery unavailable: {e}")),
                }
                cx.notify();
            });
        }).detach();
    }

    pub(crate) fn open_message_info(&mut self, id: MessageId, cx: &mut Context<Self>) {
        if let Some(media) = self.messages.iter().find(|m| m.id == id && !m.deleted && !m.rich.view_once
            && !m.rich.view_once_opened && !m.rich.view_once_unavailable).and_then(|m| m.media.as_ref()) {
            let path = match media.kind {
                MediaKind::Image | MediaKind::Sticker => media.local_path.clone().or_else(|| media.thumb_path.clone()),
                _ => media.thumb_path.clone(),
            };
            if let Some(path) = path { self.decode_image_async(path, Some(640), cx); }
        }
        self.message_receipts.clear();
        let entries = self.store.list_message_receipts(id.as_str());
        self.queue_visible_avatars(entries.iter().map(|e| e.participant_jid.clone()), cx);
        self.message_receipts.insert(id.as_str().to_owned(), entries);
        self.inspected_message_id = Some(id);
        self.right_drawer = RightDrawerMode::MessageInfo;
        cx.notify();
    }

    pub fn open_lightbox(&mut self, path: PathBuf, msg_id: MessageId, cx: &mut Context<Self>) {
        if self.messages.iter().chain(&self.gallery).any(|m| m.id == msg_id &&
            (m.deleted || m.rich.view_once || m.rich.view_once_opened || m.rich.view_once_unavailable)) {
            return;
        }
        self.close_file_preview();
        self.lightbox_view = Default::default();
        self.lightbox_path = Some(path.clone());
        self.lightbox_msg_id = Some(msg_id.clone());
        let is_video = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("mp4"));
        if is_video {
            self.lightbox_video_player = InlineVideoPlayer::open_with_audio(
                msg_id.as_str().to_string(),
                path,
                false,
                1080,
                &self.settings.audio_output_device,
                false,
            )
            .ok();
            self.ensure_motion_loop_if_needed(cx);
        } else {
            self.lightbox_video_player = None;
            self.decode_image_async(path, Some(1600), cx);
        }
        cx.notify();
    }

    pub(crate) fn request_document(&mut self, id: &MessageId, cx: &mut Context<Self>) {
        let Some(msg) = self.messages.iter().chain(&self.gallery).find(|m| &m.id == id
            && self.selected_jid.as_ref() == Some(&m.chat_jid)
            && !m.deleted && !m.rich.view_once
            && m.media.as_ref().is_some_and(|att| att.kind == MediaKind::Document)
        ).cloned() else { return; };
        if let Some(path) = msg.media.as_ref().and_then(|att| att.local_path.clone())
            && self.media_label(&msg) == "Open"
        {
            self.open_file_preview_with_context(path, &msg, cx);
            return;
        }
        self.preview_generation = self.preview_generation.wrapping_add(1);
        self.pending_document = Some((msg.chat_jid.clone(), msg.id.clone()));
        self.request_download_media(&msg.id, cx);
        if !self.media_dl_requested.active(&format!("{}/{}", msg.chat_jid, msg.id.as_str())) {
            self.pending_document = None;
        }
    }

    pub(crate) fn close_file_preview(&mut self) {
        self.pending_document = None;
        if let Some(fp) = self.file_preview.take() {
            use file_preview::{DocBlock, FilePreviewContent as Content};
            let retired = &mut self.retired_preview_images;
            match fp.content {
                Content::Pdf(doc) => retired.extend(doc.tiles.into_values().flatten()),
                Content::Vector(image) => retired.push(image),
                Content::Cards(cards) => retired.extend(cards.into_iter().filter_map(|c| c.photo)),
                Content::RichDoc { blocks, .. } => {
                    for block in blocks {
                        if let DocBlock::Image(pic) = block {
                            retired.push(pic.image);
                        }
                    }
                }
                Content::Slides { slides, .. } => {
                    for slide in slides {
                        retired.extend(slide.picture.map(|pic| pic.image));
                        retired.extend(
                            slide
                                .shapes
                                .into_iter()
                                .filter_map(|s| s.picture.map(|pic| pic.image)),
                        );
                    }
                }
                _ => {}
            }
        }
        self.pdf_scroll = Default::default();
        self.pdf_thumbs = Default::default();
        self.preview_generation = self.preview_generation.wrapping_add(1);
    }

    fn open_file_preview_with_context(
        &mut self,
        path: PathBuf,
        msg: &MessageRow,
        cx: &mut Context<Self>,
    ) {
        if msg.deleted || msg.rich.view_once {
            return;
        }
        let Some(media) = &msg.media else {
            return;
        };
        let name =
            formatting::document_name(media.file_name.as_deref(), None, media.mime_type.as_deref());
        let sender = if msg.direction == MessageDirection::Outgoing {
            "You".into()
        } else {
            self.resolve_contact_label(&msg.sender)
        };
        let sender_key = msg.sender.clone();
        let time = formatting::format_local_time(msg.ts);
        let starred = msg.starred;
        let id = msg.id.clone();
        let jid = msg.chat_jid.clone();
        self.close_file_preview();
        let generation = self.preview_generation;
        self.file_preview_search_input
            .update(cx, |i, cx| i.clear(cx));
        self.file_preview = Some(FilePreviewState::loading(&path, &name));
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let preview = cx
                .background_executor()
                .spawn(async move {
                    std::fs::File::open(&path)
                        .ok()
                        .map(|_| FilePreviewState::open(&path, &name))
                })
                .await;
            let _ = weak.update(cx, |app, cx| {
                if app.preview_generation != generation {
                    return;
                }
                if app.app_locked
                    || app.active_tab != SidebarTab::Chats
                    || app.selected_jid.as_ref() != Some(&jid)
                    || !app
                        .messages
                        .iter()
                        .chain(&app.gallery)
                        .any(|m| m.id == id && !m.deleted && !m.rich.view_once)
                {
                    app.close_file_preview();
                    cx.notify();
                    return;
                }
                let key = format!("{jid}/{}", id.as_str());
                if let Some(state) = preview {
                    app.media_failed.remove(&key);
                    let state = state.with_context(sender, sender_key, time, Some(id), starred);
                    app.file_preview = Some(state);
                } else {
                    app.close_file_preview();
                    app.media_failed.insert(key);
                    app.notice_banner = Some("File missing or unreadable. Click the document to download it again.".into());
                }
                cx.notify();
            });
        }).detach();
    }

    pub fn open_video_pip(&mut self, path: PathBuf, msg_id: &MessageId, cx: &mut Context<Self>) {
        if let Ok(player) = InlineVideoPlayer::open_with_audio(
            msg_id.as_str().to_string(),
            path,
            false,
            420,
            &self.settings.audio_output_device,
            false,
        ) {
            self.video_pip_player = Some(player);
            self.ensure_motion_loop_if_needed(cx);
            cx.notify();
        }
    }

    pub(crate) fn step_pdf_preview(&mut self, delta: i32, cx: &mut Context<Self>) {
        let index = self
            .pdf_scroll
            .top_item()
            .saturating_add_signed(delta as isize);
        self.jump_pdf_preview(index, cx);
    }

    pub(crate) fn jump_pdf_preview(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(bounds) = self.pdf_scroll.bounds_for_item(index) {
            // Set the offset before render, so a distant jump schedules the correct tiles.
            let mut offset = self.pdf_scroll.offset();
            offset.y = self.pdf_scroll.bounds().top() - bounds.top() - px(0.5);
            self.pdf_scroll.set_offset(offset);
            self.pdf_thumbs.scroll_to_item(index);
            cx.notify();
        }
    }

    pub(crate) fn zoom_pdf_preview(&mut self, delta: i16, cx: &mut Context<Self>) {
        if let Some(fp) = &mut self.file_preview {
            fp.zoom_pct = if delta == 0 {
                100
            } else {
                fp.zoom_pct.saturating_add_signed(delta).clamp(50, 250)
            };
            self.pdf_scroll
                .scroll_to_top_of_item(self.pdf_scroll.top_item());
            cx.notify();
        }
    }

    // ---- Inline Modals, Image Editor & Chat Export ----

    pub fn open_modal(&mut self, modal: InlineModal, cx: &mut Context<Self>) {
        self.inline_modal = modal;
        self.show_attach_menu = false;
        self.show_picker = false;
        self.modal_target_msg = None;
        self.modal_input_a.update(cx, |i, cx| i.clear(cx));
        self.modal_input_b.update(cx, |i, cx| i.clear(cx));
        self.modal_input_c.update(cx, |i, cx| i.clear(cx));
        cx.notify();
    }

    pub fn open_modal_for_msg(
        &mut self,
        modal: InlineModal,
        msg_id: MessageId,
        payload: String,
        cx: &mut Context<Self>,
    ) {
        self.inline_modal = modal;
        self.show_attach_menu = false;
        self.show_picker = false;
        self.modal_target_msg = Some((msg_id, payload.clone()));
        self.modal_input_a.update(cx, |i, cx| {
            if modal == InlineModal::EditMessage {
                i.set_value(payload, cx);
            } else {
                i.clear(cx);
            }
        });
        self.modal_input_b.update(cx, |i, cx| i.clear(cx));
        self.modal_input_c.update(cx, |i, cx| i.clear(cx));
        cx.notify();
    }

    pub fn close_modal(&mut self, cx: &mut Context<Self>) {
        self.inline_modal = InlineModal::None;
        self.modal_target_msg = None;
        cx.notify();
    }

    pub fn open_image_editor_picker(&mut self, cx: &mut Context<Self>) {
        let chat = self.selected_jid.clone();
        let generation = self.preview_generation;
        cx.spawn(async move |weak, cx| {
            let Some(file) = rfd::AsyncFileDialog::new()
                .add_filter("Images", &["png", "jpg", "jpeg", "webp", "gif"])
                .pick_file().await else { return };
            let _ = weak.update(cx, |app, cx| {
                if generation != app.preview_generation || app.selected_jid != chat || app.app_locked
                    || app.active_tab != SidebarTab::Chats || app.inline_modal != InlineModal::None { return; }
                app.show_picker = false;
                app.stage_files([UploadPath::from(file.path().to_owned())], false, cx);
            });
        }).detach();
    }

    pub fn export_chat_txt(&mut self, chat_jid: &Jid, cx: &mut Context<Self>) {
        let rows = match self.store.list_all_messages_for_export(chat_jid) {
            Ok(r) => r,
            Err(e) => {
                self.notice_banner = Some(format!("Export failed: {e}"));
                cx.notify();
                return;
            }
        };
        let safe_name =
            formatting::strip_jid_user(chat_jid.as_str()).replace(['/', '\\', ':'], "_");
        let default_name = format!("rustwisp_chat_{safe_name}.txt");
        if let Some(save_path) = rfd::FileDialog::new()
            .set_file_name(&default_name)
            .add_filter("Text", &["txt"])
            .save_file()
        {
            let mut out = String::new();
            for (ts, sender, from_me, body, media_name) in rows {
                let who = if from_me {
                    "You".to_string()
                } else {
                    self.resolve_contact_label(&sender)
                };
                let line_body = if body.is_empty() {
                    media_name
                        .map(|m| format!("[Media: {m}]"))
                        .unwrap_or_default()
                } else {
                    formatting::strip_mention_markers(&self.resolve_message_body(&body))
                };
                out.push_str(&format!(
                    "[{}] {}: {}\n",
                    formatting::format_chat_list_time(ts),
                    who,
                    line_body
                ));
            }
            match std::fs::write(&save_path, out) {
                Ok(_) => {
                    self.notice_banner = Some(format!("Chat exported to {}", save_path.display()));
                }
                Err(e) => {
                    self.notice_banner = Some(format!("Export write error: {e}"));
                }
            }
            cx.notify();
        }
    }

    pub fn toggle_voice_playback(&mut self, msg_id: &MessageId, cx: &mut Context<Self>) {
        if self.playing_audio_id.as_deref() == Some(msg_id.as_str()) {
            if let Some(p) = self.active_audio_player.take() {
                p.stop();
            }
            self.playing_audio_id = None;
            cx.notify();
            return;
        }
        if let Some(m) = self.messages.iter().find(|m| &m.id == msg_id)
            && let Some(p) = m.media.as_ref().and_then(|a| a.local_path.as_ref())
        {
            if let Ok(decoded) = audio_engine::decode_audio_file(p) {
                let peaks = audio_engine::compute_waveform_peaks(&decoded.samples, 28);
                self.audio_peaks_cache
                    .insert(msg_id.as_str().to_string(), peaks);
                if let Ok(player) = ActiveAudioPlayer::start(
                    msg_id.as_str().to_string(),
                    decoded,
                    self.voice_speed_x10,
                    &self.settings.audio_output_device,
                ) {
                    self.active_audio_player = Some(player);
                    self.playing_audio_id = Some(msg_id.as_str().to_string());
                    cx.notify();
                }
            }
        }
    }

    pub fn vote_poll(&mut self, msg_id: &MessageId, option_name: &str, cx: &mut Context<Self>) {
        if let Some(m) = self.messages.iter().find(|m| &m.id == msg_id)
            && let Some(poll) = &m.rich.poll
        {
            self.send_cmd(WaCommand::VotePoll {
                chat_jid: m.chat_jid.clone(),
                poll_msg_id: m.id.clone(),
                creator_jid: if poll.creator_jid.is_empty() {
                    m.sender.clone()
                } else {
                    poll.creator_jid.clone()
                },
                message_secret: poll.message_secret.clone(),
                option_names: vec![option_name.to_string()],
            });
            cx.notify();
        }
    }

    pub fn rsvp_event(&mut self, msg_id: &MessageId, response: &str, cx: &mut Context<Self>) {
        if let Some(m) = self.messages.iter().find(|m| &m.id == msg_id)
            && let Some(ev) = &m.rich.event
        {
            self.send_cmd(WaCommand::RsvpEvent {
                chat_jid: m.chat_jid.clone(),
                event_msg_id: m.id.clone(),
                creator_jid: if ev.creator_jid.is_empty() {
                    m.sender.clone()
                } else {
                    ev.creator_jid.clone()
                },
                message_secret: ev.message_secret.clone(),
                response: response.to_string(),
            });
            cx.notify();
        }
    }

    pub fn send_interactive_reply(
        &mut self,
        kind: InteractiveReplyKind,
        selected_id: String,
        display_text: String,
        cx: &mut Context<Self>,
    ) {
        if let Some(chat_jid) = self.selected_jid.clone() {
            self.send_cmd(WaCommand::SendInteractiveReply {
                local_id: MessageId::new(format!("ir_{}", now_unix_secs_ms())),
                chat_jid,
                kind,
                selected_id,
                display_text,
            });
            cx.notify();
        }
    }

    pub fn send_quick_live_location(&mut self, cx: &mut Context<Self>) {
        if let Some(chat_jid) = self.selected_jid.clone() {
            self.send_cmd(WaCommand::SendLiveLocation {
                local_id: MessageId::new(format!("ll_{}", now_unix_secs_ms())),
                chat_jid,
                latitude: -6.200000,
                longitude: 106.816666,
                caption: Some("Live location (15 min)".into()),
                duration_secs: 900,
            });
            cx.notify();
        }
    }

    pub fn request_smart_composer_replies(&mut self, cx: &mut Context<Self>) {
        if let Some(chat_jid) = self.selected_jid.clone() {
            let last = self
                .messages
                .last()
                .map(|m| m.body.clone())
                .unwrap_or_default();
            self.send_cmd(WaCommand::FetchSmartComposerReply {
                chat_jid: chat_jid.as_str().to_string(),
                last_message: last,
            });
            cx.notify();
        }
    }

    #[allow(dead_code)]
    pub(crate) fn pick_local_gif(&mut self, cx: &mut Context<Self>) {
        let Some(chat_jid) = self.selected_jid.clone() else { return };
        let generation = self.preview_generation;
        let epoch = self.session_epoch;
        cx.spawn(async move |weak, cx| {
            let Some(file) = rfd::AsyncFileDialog::new().add_filter("GIF", &["gif", "mp4", "m4v", "webm"])
                .pick_file().await else { return };
            let _ = weak.update(cx, |app, _| {
                if app.preview_generation != generation || app.session_epoch != epoch || app.app_locked
                    || app.selected_jid.as_ref() != Some(&chat_jid) || !app.show_picker { return; }
                app.send_cmd(WaCommand::SendLocalGif {
                    local_id: MessageId::new(format!("lgif_{}", now_ms())),
                    chat_jid, path: file.path().to_owned(),
                });
            });
        }).detach();
    }

    pub fn start_call(
        &mut self,
        peer_jid: &str,
        peer_name: &str,
        video: bool,
        is_group: bool,
        cx: &mut Context<Self>,
    ) {
        if video {
            self.send_cmd(WaCommand::StartVideoCall {
                peer_jid: peer_jid.to_string(),
                peer_name: peer_name.to_string(),
                is_group,
            });
        } else {
            self.send_cmd(WaCommand::StartVoiceCall {
                peer_jid: peer_jid.to_string(),
                peer_name: peer_name.to_string(),
                is_group,
            });
        }
        cx.notify();
    }

    // ---- Status (Stories) Actions ----

    pub(crate) fn prepare_status_thumbnail(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if self.active_tab == SidebarTab::Status && self.window_active && !self.app_locked
            && !(self.privacy_blur.enabled && (self.privacy_blur.blur_media || self.privacy_blur.blur_profile_pics))
        {
            self.queue_status_thumbnail(path, cx);
        }
    }

    pub fn select_status(&mut self, status_id: &str, cx: &mut Context<Self>) {
        if !self.status_updates.iter().any(|s| s.id == status_id && s.ts > now_unix_secs() - 86_400) {
            self.expire_statuses(cx);
            return;
        }
        if self.selected_status_id.as_deref() != Some(status_id) {
            self.status_reply_input.update(cx, |input, cx| input.clear(cx));
        }
        self.status_editing = false;
        self.cancel_status_pick();
        self.status_attachment = None;
        self.cancel_audience();
        self.selected_status_id = Some(status_id.to_string());
        self.status_viewers = self.store.list_status_viewers(status_id);
        self.show_status_viewers = false;
        self.story_progress = 0.0;
        self.story_paused = false;
        self.story_video_player = None;
        self.story_audio = None;
        self.story_audio_pending = None;
        if !self.window_active || self.app_locked || (self.privacy_blur.enabled && self.privacy_blur.blur_media) {
            cx.notify();
            return;
        }

        if let Some(st) = self
            .status_updates
            .iter()
            .find(|u| u.id == status_id)
            .cloned()
            && let Some(att) = st.media
        {
            if let Some(tp) = att.thumb_path {
                self.decode_image_async(tp, Some(640), cx);
            }
            if let Some(lp) = att.local_path {
                self.open_status_media(st.id, lp, att.kind, cx);
            } else if self.status_downloads.insert(st.id.clone())
                && self
                    .cmd_tx
                    .try_send(WaCommand::DownloadStatusMedia {
                        status_id: st.id.clone(),
                        kind: att.kind,
                        mime_type: att.mime_type,
                    })
                    .is_err()
            {
                self.status_downloads.remove(&st.id);
            }
        }
        cx.notify();
    }

    pub(crate) fn retry_status(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(st) = self.status_updates.iter_mut().find(|s| s.id == id)
            && let Some(media) = st.media.as_mut()
        {
            media.local_path = None;
        }
        self.select_status(id, cx);
    }

    pub(crate) fn image_failed(&self, path: &Path) -> bool {
        self.image_queue.failed.contains(path)
    }

    pub fn step_status(&mut self, delta: i32, cx: &mut Context<Self>) {
        let Some(id) = self.selected_status_id.as_deref() else { return };
        if let Some(next) = crate::status::adjacent(&self.status_groups(), id, delta > 0).map(str::to_owned) {
            self.select_status(&next, cx);
        } else {
            self.close_status(cx);
        }
    }

    pub fn toggle_story_pause(&mut self, cx: &mut Context<Self>) {
        self.story_paused = !self.story_paused;
        if let Some(audio) = &self.story_audio { audio.set_playing(!self.story_paused); }
        if let Some(v) = self.story_video_player.as_mut() {
            if v.playing == self.story_paused { v.toggle_play(); }
        }
        self.ensure_motion_loop_if_needed(cx);
        cx.notify();
    }

    pub fn like_status(&mut self, status_id: &str, sender_jid: &str, cx: &mut Context<Self>) {
        self.queue_status(WaCommand::LikeStatus {
            status_id: status_id.to_string(),
            sender_jid: sender_jid.to_string(),
            liked: !self.liked_status_ids.contains(status_id),
        });
        cx.notify();
    }

    pub fn react_to_status(
        &mut self,
        status_id: &str,
        sender_jid: &str,
        emoji: &str,
        cx: &mut Context<Self>,
    ) {
        let preview = self.current_status().map(|s| s.body.clone()).unwrap_or_default();
        self.queue_status(WaCommand::ReplyToStatus {
            sender_jid: sender_jid.to_owned(),
            status_id: status_id.to_owned(),
            status_preview: preview,
            reply_text: emoji.to_owned(),
        });
        cx.notify();
    }

    pub fn send_status_reply(
        &mut self,
        sender_jid: &str,
        status_id: &str,
        preview: &str,
        cx: &mut Context<Self>,
    ) {
        let txt = self.status_reply_input.read(cx).value().trim().to_string();
        if txt.is_empty() || self.selected_status_id.as_deref() != Some(status_id) || self.is_own_jid(sender_jid) {
            return;
        }
        if self.queue_status(WaCommand::ReplyToStatus {
            sender_jid: sender_jid.to_string(),
            status_id: status_id.to_string(),
            status_preview: preview.to_string(),
            reply_text: txt,
        }) {
            self.status_reply_input.update(cx, |i, cx| i.clear(cx));
        }
        cx.notify();
    }

    pub fn mute_status_sender(&mut self, sender_jid: &str, cx: &mut Context<Self>) {
        self.queue_status(WaCommand::SetUserStatusMute {
            jid: sender_jid.to_string(),
            muted: !self.status_muted(sender_jid),
        });
        cx.notify();
    }

    pub fn publish_status(&mut self, cx: &mut Context<Self>) {
        if self.status_picking || self.status_picker_open || !self.status_editing {
            return;
        }
        let text = self.status_draft_input.read(cx).value().trim().to_string();
        if text.is_empty() && self.status_attachment.is_none() {
            self.notice_banner = Some("Write an update or choose a file first.".into());
            cx.notify();
            return;
        }
        let Some(recipients) = self.status_recipients(cx) else { return };
        let audience = self.status_audience.mode;
        let command = if let Some(attachment) = self.status_attachment.as_ref() {
            let caption = (!text.is_empty()).then_some(text);
            match attachment {
                StatusAttachment::Video(path, _, thumbnail, seconds) => {
                    WaCommand::PostVideoStatus {
                        path: path.clone(),
                        caption,
                        thumbnail: thumbnail.clone(),
                        seconds: *seconds,
                        recipients,
                        audience,
                    }
                }
                StatusAttachment::Voice(path) => WaCommand::PostAudioStatus {
                    path: path.clone(),
                    recipients,
                    audience,
                },
                StatusAttachment::Photo(path, _) => WaCommand::PostImageStatus {
                    path: path.clone(),
                    caption,
                    recipients,
                    audience,
                },
            }
        } else {
            WaCommand::PostTextStatus {
                text,
                background_argb: self.status_bg_argb,
                recipients,
                audience,
                font: self.status_font,
            }
        };
        if self.queue_status(command) {
            self.close_status(cx);
            self.notice_banner = Some("Sending status…".into());
        }
        cx.notify();
    }

    pub fn pick_status_file(&mut self, kind: MediaKind, cx: &mut Context<Self>) {
        let epoch = self.session_epoch;
        self.cancel_status_pick();
        self.status_picking = true;
        let serial = self.status_pick_serial;
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let dialog = rfd::AsyncFileDialog::new();
            let dialog = match kind {
                MediaKind::Video => dialog.add_filter("Video", &["mp4", "mov"]),
                MediaKind::Audio => dialog.add_filter("Opus voice note", &["ogg", "opus"]),
                _ => dialog.add_filter("Photos", &["jpg", "jpeg", "png", "webp"]),
            };
            let Some(file) = dialog.pick_file().await else {
                let _ = weak.update(cx, |app, cx| {
                    if app.status_pick_serial == serial {
                        app.status_picking = false;
                        cx.notify();
                    }
                });
                return;
            };
            let path = file.path().to_owned();
            let attachment = cx
                .background_executor()
                .spawn(async move {
                    match kind {
                        MediaKind::Video => InlineVideoPlayer::status_poster(path.clone())
                            .map(|(frame, thumbnail, seconds)| {
                                StatusAttachment::Video(path, frame, thumbnail, seconds)
                            })
                            .map_err(
                                |_| "Can't preview this video. Choose an H.264 MP4 or MOV file.",
                            ),
                        MediaKind::Audio => Ok(StatusAttachment::Voice(path)),
                        _ => gpui_image::from_path(&path, Some(720))
                            .map(|frame| StatusAttachment::Photo(path, frame))
                            .ok_or("Can't read the photo. Choose another image."),
                    }
                })
                .await;
            let _ = weak.update(cx, |app, cx| {
                if app.status_pick_serial != serial {
                    return;
                }
                app.status_picking = false;
                cx.notify();
                if app.session_epoch != epoch
                    || app.active_tab != SidebarTab::Status
                    || app.app_locked
                    || !app.status_editing
                {
                    return;
                }
                match attachment {
                    Ok(attachment) => app.status_attachment = Some(attachment),
                    Err(reason) => app.notice_banner = Some(reason.into()),
                }
            });
        }).detach();
    }

    pub fn toggle_privacy_blur(&mut self, field: PrivacyBlurField, cx: &mut Context<Self>) {
        match field {
            PrivacyBlurField::Master => self.privacy_blur.enabled = !self.privacy_blur.enabled,
            PrivacyBlurField::Messages => {
                self.privacy_blur.blur_messages = !self.privacy_blur.blur_messages
            }
            PrivacyBlurField::Previews => {
                self.privacy_blur.blur_previews = !self.privacy_blur.blur_previews
            }
            PrivacyBlurField::Contacts => {
                self.privacy_blur.blur_contacts = !self.privacy_blur.blur_contacts
            }
            PrivacyBlurField::ProfilePics => {
                self.privacy_blur.blur_profile_pics = !self.privacy_blur.blur_profile_pics
            }
            PrivacyBlurField::Media => self.privacy_blur.blur_media = !self.privacy_blur.blur_media,
            PrivacyBlurField::MediaGallery => {
                self.privacy_blur.blur_media_gallery = !self.privacy_blur.blur_media_gallery
            }
            PrivacyBlurField::Composer => {
                self.privacy_blur.blur_composer = !self.privacy_blur.blur_composer
            }
            PrivacyBlurField::UnblurOnHover => {
                self.privacy_blur.unblur_on_hover = !self.privacy_blur.unblur_on_hover
            }
        }
        self.sync_blurs(cx);
        self.hydrate_visible_chat_media_and_mentions(cx);
        let _ = self.store.save_privacy_blur(self.privacy_blur);
        cx.notify();
    }

    pub fn set_privacy_blur_all(&mut self, enable: bool, cx: &mut Context<Self>) {
        self.privacy_blur.enabled = enable;
        self.privacy_blur.blur_messages = enable;
        self.privacy_blur.blur_previews = enable;
        self.privacy_blur.blur_contacts = enable;
        self.privacy_blur.blur_profile_pics = enable;
        self.privacy_blur.blur_media = enable;
        self.privacy_blur.blur_media_gallery = enable;
        self.privacy_blur.blur_composer = enable;
        self.sync_blurs(cx);
        self.hydrate_visible_chat_media_and_mentions(cx);
        let _ = self.store.save_privacy_blur(self.privacy_blur);
        cx.notify();
    }

    pub fn switch_account(
        &mut self,
        account_id: &str,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut next = self.account_registry.clone();
        next.active_id = account_id.to_string();
        next.save(&self.root_data_dir);
        self.anim_cache.clear();
        self.store.shrink_memory();
        self.notice_banner = Some(
            "Restart RustWisp to open the chosen account. The current account is still active."
                .into(),
        );
        cx.notify();
    }

    /// Evaluates Business Away/Greeting Auto-Reply rules with real schedule & recipient filters.
    fn maybe_trigger_auto_reply(&mut self, chat_jid: &Jid, sender: &str) {
        if chat_jid.as_str().ends_with("@g.us")
            || self.auto_replied_jids.contains(chat_jid.as_str())
        {
            return;
        }
        let key = formatting::strip_jid_user(sender);
        let is_saved = self
            .contact_records
            .get(key)
            .is_some_and(|r| !r.saved_name.is_empty());
        let audience_matches = |aud: AutoReplyAudience, list: &[String]| match aud {
            AutoReplyAudience::Everyone => true,
            AutoReplyAudience::NotInContacts => !is_saved,
            AutoReplyAudience::EveryoneExcept => !list.iter().any(|x| x == chat_jid.as_str()),
            AutoReplyAudience::OnlySendTo => list.iter().any(|x| x == chat_jid.as_str()),
        };
        let schedule_ok = match self.settings.away_schedule {
            AutoReplySchedule::Always => true,
            AutoReplySchedule::OutsideBusinessHours => true,
            AutoReplySchedule::CustomWindow {
                start_mins,
                end_mins,
            } => {
                let mins_now = ((now_unix_secs() % 86400) / 60) as u16;
                if start_mins <= end_mins {
                    mins_now >= start_mins && mins_now <= end_mins
                } else {
                    mins_now >= start_mins || mins_now <= end_mins
                }
            }
        };
        let reply_text = if self.settings.away_message_enabled
            && schedule_ok
            && audience_matches(
                self.settings.away_audience,
                &self.settings.away_audience_jids,
            )
            && !self.settings.away_message_text.trim().is_empty()
        {
            Some(self.settings.away_message_text.trim().to_string())
        } else if self.settings.greeting_message_enabled
            && audience_matches(
                self.settings.greeting_audience,
                &self.settings.greeting_audience_jids,
            )
            && !self.settings.greeting_message_text.trim().is_empty()
        {
            Some(self.settings.greeting_message_text.trim().to_string())
        } else {
            None
        };
        if let Some(txt) = reply_text {
            self.auto_replied_jids.insert(chat_jid.as_str().to_string());
            self.send_cmd(WaCommand::SendText {
                local_id: MessageId::new(format!("auto_{}", now_unix_secs_ms())),
                chat_jid: chat_jid.clone(),
                text: txt,
                reply_to: None,
                forwarded: false,
                mentioned_jids: Vec::new(),
                ephemeral_secs: 0,
                disable_link_preview: true,
            });
        }
    }

    // ---- WhatsApp Bridge Event Handler ----

    pub fn fetch_posts(&mut self, jid: String, before: Option<u64>, cx: &mut Context<Self>) {
        if self.channel_loading && self.selected_channel_jid.as_ref() == Some(&jid) {
            return;
        }
        if self.selected_channel_jid.as_ref() != Some(&jid) {
            self.active_channel_posts.clear();
            self.channel_next = None;
            self.channel_admin_summary.clear();
            self.channel_insights_summary.clear();
            self.channel_followers.clear();
            self.channel_enforcements.clear();
        }
        self.selected_channel_jid = Some(jid.clone());
        self.channel_serial += 1;
        self.channel_posts_error = None;
        if let Err(e) = self.store.mark_channel_read(&jid) {
            self.notice_banner = Some(format!("Could not save unread count: {e}"));
        } else if let Some(c) = self.channels.iter_mut().find(|c| c.jid == jid) {
            c.unread_count = 0;
        }
        self.channel_loading = self
            .cmd_tx
            .try_send(WaCommand::FetchChannelPosts {
                jid,
                serial: self.channel_serial,
                before,
            })
            .is_ok();
        if !self.channel_loading {
            self.channel_posts_error = Some("Could not request updates. Try again.".into());
        }
        cx.notify();
    }
    pub fn select_community(&mut self, jid: String, cx: &mut Context<Self>) {
        if self.selected_community_jid.as_ref() != Some(&jid) {
            self.community_subgroups.clear();
        }
        self.community_create = false;
        self.selected_community_jid = Some(jid.clone());
        self.queue_visible_avatars([jid.clone()], cx);
        if let Some(serial) = self.groups.request(&jid) {
            self.send_cmd(WaCommand::FetchGroupInfo {
                jid: jid.clone(),
                serial,
            });
        }
        self.send_cmd(WaCommand::FetchCommunitySubgroups { community_jid: jid });
        cx.notify();
    }
    pub fn community_admin(&self, jid: &str) -> bool {
        self.groups
            .get(jid)
            .is_some_and(|i| i.i_am_admin && i.i_am_participant)
    }
    fn handle_wa_event(&mut self, ev: WaEvent, cx: &mut Context<Self>) {
        if matches!(&ev, WaEvent::Connecting | WaEvent::Connected { .. } | WaEvent::LoggedOut) {
            if !self.pending_settings.is_empty() || self.pending_default_timer.is_some() {
                self.pending_settings.clear();
                self.pending_default_timer = None;
                self.notice_banner =
                    Some("Connection interrupted. Check your settings after reconnecting.".into());
            }
            self.session_epoch = self.session_epoch.wrapping_add(1);
            self.media_sync = Default::default();
            self.once_media = None;
            self.close_file_preview();
            self.sticker_serial = self.sticker_serial.wrapping_add(1);
            self.sticker_preview = None;
            self.activity_timer = None;
            self.typing_idle = None;
            self.activities = Default::default();
            self.presence_by_jid.clear();
        }
        let other = match &ev {
            WaEvent::MessageReceived { chat_jid, .. }
            | WaEvent::ChatSettingChanged { chat_jid, .. }
            | WaEvent::MessageSentId { chat_jid, .. }
            | WaEvent::MessageSendFailed { chat_jid, .. }
            | WaEvent::MessageRevoked { chat_jid, .. }
            | WaEvent::MessageEdited { chat_jid, .. }
            | WaEvent::ReactionReceived { chat_jid, .. }
            | WaEvent::ReactionFailed { chat_jid, .. }
            | WaEvent::ReceiptUpdate { chat_jid, .. }
            | WaEvent::PollVoteReceived { chat_jid, .. }
            | WaEvent::MediaFailed { chat_jid, .. }
            | WaEvent::MediaDownloaded { chat_jid, .. }
            | WaEvent::MessageDeletedForMeSynced { chat_jid, .. } => {
                crate::runtime::routes_to_other(chat_jid, self.other.selected_jid.as_ref())
            }
            WaEvent::GroupInfoLoaded(_, info) => self
                .other
                .selected_jid
                .as_ref()
                .is_some_and(|j| j.as_str() == info.jid),
            WaEvent::GroupMembershipChanged { jid, .. }
            | WaEvent::GroupJoinRequestHandled { jid, .. }
            | WaEvent::GroupJoinRequestsLoaded { jid, .. } => self
                .other
                .selected_jid
                .as_ref()
                .is_some_and(|j| j.as_str() == jid),
            WaEvent::StarSynced { message_id, .. }
            | WaEvent::PollCreatedMeta { message_id, .. }
            | WaEvent::EventCreatedMeta { message_id, .. } => {
                self.other.messages.iter().any(|m| &m.id == message_id)
            }
            _ => false,
        };
        let visible = self.window_active
            && !self.app_locked
            && !self.show_narrow_sidebar
            && self.active_tab == SidebarTab::Chats
            && !(other && self.compact_split);
        if other {
            self.swap_panes();
        }
        self.apply_event(ev, visible, cx);
        if other {
            self.swap_panes();
        }
    }
    fn apply_event(&mut self, ev: WaEvent, visible: bool, cx: &mut Context<Self>) {
        match ev {
            WaEvent::Connecting => self.link_status = LinkStatus::Connecting,
            WaEvent::QrCode { code, timeout_secs } => {
                self.new_link = true;
                self.link_status = LinkStatus::WaitingForQr(timeout_secs);
                self.qr_image = gpui_image::render_qr_code(&code, 256);
            }
            WaEvent::PairCode { code, timeout_secs } => {
                self.new_link = true;
                self.link_status = LinkStatus::WaitingForQr(timeout_secs);
                self.pair_code = Some(code);
            }
            WaEvent::Connected {
                account_kind,
                own_jid,
                own_lid,
                push_name,
            } => {
                self.link_status = LinkStatus::Connected;
                self.sidebar_avatar_range = None;
                self.avatar_queue = Default::default();
                self.media_dl_requested = Default::default();
                self.media_failed.clear();
                self.account_kind = account_kind;
                self.own_jid = own_jid;
                self.own_lid = own_lid;
                self.refresh_status_counts();
                self.own_push_name = push_name;
                self.directory.dirty = true;
                let phone_hint = self
                    .own_jid
                    .as_deref()
                    .map(formatting::format_jid_human)
                    .unwrap_or_default();
                self.account_registry.update_active_meta(
                    &self.root_data_dir,
                    &self.own_push_name,
                    &phone_hint,
                    self.account_kind.is_business(),
                );
                self.qr_image = None;
                self.pair_code = None;
                if std::mem::take(&mut self.new_link) {
                    self.send_cmd(WaCommand::RequestFullHistorySync { duration_days: Some(365) });
                }
                self.schedule_media_sync(cx);
                self.send_cmd(WaCommand::SyncParticipatingGroups);
                self.send_cmd(WaCommand::FetchLabels);
                self.queue_visible_avatars(["me".to_owned()], cx);
                self.hydrate_visible_chat_media_and_mentions(cx);
                self.refresh_tray_unread();
            }
            WaEvent::LoggedOut => {
                self.groups = Groups::default();
                self.link_status = LinkStatus::LoggedOut;
            }
            WaEvent::MessageSentId {
                local_id,
                server_id,
                chat_jid,
            } => {
                self.failed_sends.remove(&local_id);
                if let Err(e) = self.store.replace_message_id_with_status(
                    &local_id,
                    &server_id,
                    MessageStatus::Sent,
                ) {
                    self.notice_banner = Some(format!("Could not save sent status: {e}"));
                    cx.notify();
                    return;
                }
                if self
                    .selected_jid
                    .as_ref()
                    .is_some_and(|s| s.as_str() == chat_jid.as_str())
                {
                    if local_id != server_id
                        && self.messages.iter().any(|m| m.id == server_id)
                        && let Some(ix) = self
                            .messages
                            .iter()
                            .position(|m| m.id == local_id && m.status == MessageStatus::Pending)
                    {
                        self.messages.remove(ix);
                        self.message_list_state.splice(ix..ix + 1, 0);
                    } else if let Some(m) = self.messages.iter_mut().find(|m| m.id == local_id) {
                        m.id = server_id;
                        m.status = m.status.max(MessageStatus::Sent);
                    }
                }
                self.refresh_row(&chat_jid);
            }
            WaEvent::ReactionFailed { chat_jid, target_id, reason } => {
                if let Some(m) = self.messages.iter_mut().find(|m| m.chat_jid == chat_jid && m.id == target_id) {
                    m.reactions = self.store.message_reactions(&chat_jid, &target_id).unwrap_or_default();
                    self.invalidate_message(&target_id);
                }
                self.notice_banner = Some(format!("Reaction failed: {reason}"));
            }
            WaEvent::ReactionReceived {
                incoming,
                chat_jid,
                target_id,
                sender_jid,
                emoji,
            } => {
                if incoming
                    && !emoji.trim().is_empty()
                    && self.settings.notify_reactions
                    && !(visible && self.selected_jid.as_ref() == Some(&chat_jid))
                    && self
                        .store
                        .is_outgoing_message(&chat_jid, &target_id)
                        .unwrap_or(false)
                {
                    let chat = self.chats.iter().find(|c| c.jid == chat_jid);
                    if !chat.is_some_and(|c| c.muted_until < 0 || c.muted_until > now_unix_secs()) {
                        let hidden = self.app_locked
                            || !self.settings.notify_previews
                            || self.privacy_blur.enabled
                            || chat.is_none_or(|c| c.locked);
                        let (title, body) = if hidden {
                            ("RustWisp".to_owned(), "New reaction".to_owned())
                        } else {
                            (
                                self.resolve_group_sender_header(&sender_jid).0,
                                format!("Reacted {emoji} to your message"),
                            )
                        };
                        os_integration::send_chat_notification(chat_jid.as_str(), title, body);
                    }
                }
                let actor = if !incoming || self.is_own_jid(&sender_jid) { "You" } else { &sender_jid };
                if let Ok(updated) = self.store.upsert_reaction(&chat_jid, &target_id, actor, &emoji)
                    && self
                        .selected_jid
                        .as_ref()
                        .is_some_and(|s| s.as_str() == chat_jid.as_str())
                {
                    if let Some(m) = self.messages.iter_mut().find(|m| m.id == target_id) {
                        m.reactions = updated;
                        self.invalidate_message(&target_id);
                    }
                }
            }
            WaEvent::MessageEdited {
                chat_jid,
                target_id,
                new_body,
            } => {
                let _ = self.store.apply_message_edit(&target_id, &new_body);
                if self
                    .selected_jid
                    .as_ref()
                    .is_some_and(|s| s.as_str() == chat_jid.as_str())
                {
                    if let Some(m) = self.messages.iter_mut().find(|m| m.id == target_id) {
                        m.body = new_body;
                        m.edited = true;
                        self.invalidate_message(&target_id);
                    }
                }
            }
            WaEvent::MessageRevoked {
                chat_jid,
                target_id,
            } => {
                if chat_jid.as_str() == "status@broadcast" {
                    self.remove_status(target_id.as_str(), cx);
                    return;
                }
                if self.settings.anti_revoke_enabled {
                    let orig_opt = self
                        .messages
                        .iter()
                        .find(|m| m.id == target_id && m.chat_jid == chat_jid)
                        .cloned();
                    if let Some(orig) = orig_opt {
                        let entry = RevokedArchiveEntry {
                            msg_id: orig.id.as_str().to_string(),
                            chat_jid: chat_jid.as_str().to_string(),
                            sender: orig.sender.clone(),
                            original_body: orig.body.clone(),
                            media_path: orig
                                .media
                                .as_ref()
                                .and_then(|a| a.local_path.as_ref())
                                .map(|p| p.to_string_lossy().to_string()),
                            original_ts: orig.ts,
                            revoked_at: now_unix_secs(),
                        };
                        let _ = self.store.archive_revoked_message(&entry);
                        self.revoked_originals
                            .insert(entry.msg_id.clone(), entry.original_body.clone());
                        self.revoked_archive.insert(0, entry);
                    }
                } else {
                    let _ = self.store.mark_message_deleted(&target_id);
                }
                if self
                    .selected_jid
                    .as_ref()
                    .is_some_and(|s| s.as_str() == chat_jid.as_str())
                {
                    if let Some(m) = self.messages.iter_mut().find(|m| m.id == target_id) {
                        m.deleted = true;
                        if !self.settings.anti_revoke_enabled {
                            m.body.clear();
                            m.media = None;
                        }
                        self.invalidate_message(&target_id);
                    }
                }
            }
            WaEvent::ReadElsewhere { chat_jid, ids } => {
                if chat_jid.as_str() == "status@broadcast" {
                    for id in ids {
                        if self.status_updates.iter().any(|s| s.id == id) {
                            let _ = self.store.mark_status_viewed(&id);
                            self.viewed_status_ids.insert(id);
                        }
                    }
                    self.refresh_status_counts();
                    cx.notify();
                    return;
                }
                if let Err(e) = self.store.read_messages(&chat_jid, &ids) {
                    self.notice_banner = Some(format!("Read sync failed: {e}"));
                }
                self.reload_reads(&chat_jid, false);
                self.refresh_row(&chat_jid);
                self.refresh_tray_unread();
            }
            WaEvent::ReceiptUpdate {
                chat_jid,
                message_ids,
                status,
                participant_jid,
                ts,
            } => {
                let participant_jid = self.avatar_key(&participant_jid);
                if chat_jid.as_str() == "status@broadcast" {
                    if matches!(status, MessageStatus::Read | MessageStatus::Played)
                        && !participant_jid.is_empty() && !self.is_own_jid(&participant_jid)
                    {
                        for mid in message_ids {
                            if self.status_updates.iter().any(|s| s.id == mid.as_str() && self.is_own_jid(&s.sender_jid)) {
                                let _ = self.store.record_status_viewer(mid.as_str(), &participant_jid, ts);
                                if self.selected_status_id.as_deref() == Some(mid.as_str()) {
                                    self.status_viewers = self.store.list_status_viewers(mid.as_str());
                                    cx.notify();
                                }
                            }
                        }
                    }
                    return;
                }
                if let Err(e) = self.store.write_batch(|| {
                    for mid in &message_ids {
                        self.store.update_message_status(mid, status)?;
                        if !participant_jid.is_empty() {
                            self.store.upsert_message_receipt(
                                mid.as_str(),
                                &participant_jid,
                                status,
                                ts,
                            )?;
                        }
                    }
                    Ok(())
                }) {
                    self.notice_banner = Some(format!("Could not save receipts: {e}"));
                    cx.notify();
                    return;
                }
                if self
                    .selected_jid
                    .as_ref()
                    .is_some_and(|s| s.as_str() == chat_jid.as_str())
                {
                    for m in &mut self.messages {
                        if message_ids.contains(&m.id) && status.as_i64() > m.status.as_i64() {
                            m.status = status;
                        }
                    }
                }
                if self.right_drawer == RightDrawerMode::MessageInfo
                    && let Some(id) = self.inspected_message_id.as_ref()
                    && message_ids.contains(id) {
                    self.message_receipts.insert(id.as_str().to_owned(), self.store.list_message_receipts(id.as_str()));
                    self.queue_visible_avatars([participant_jid], cx);
                }
                self.refresh_row(&chat_jid);
            }
            WaEvent::PollVoteReceived {
                chat_jid,
                poll_msg_id,
                voter_jid,
                selected_options,
                ts,
            } => {
                let _ = self
                    .store
                    .apply_poll_vote(&poll_msg_id, &voter_jid, &selected_options, ts);
                if self
                    .selected_jid
                    .as_ref()
                    .is_some_and(|s| s.as_str() == chat_jid.as_str())
                {
                    match self
                        .store
                        .load_messages(&chat_jid, self.messages.len().max(MESSAGE_PAGE_SIZE))
                    {
                        Ok(rows) => {
                            if let Some(row) = rows.into_iter().find(|m| m.id == poll_msg_id)
                                && let Some(m) =
                                    self.messages.iter_mut().find(|m| m.id == poll_msg_id)
                            {
                                *m = row;
                            }
                        }
                        Err(err) => {
                            self.notice_banner = Some(format!("Could not load poll: {err}"))
                        }
                    }
                }
            }
            WaEvent::PresenceChanged {
                jid,
                online,
                last_seen,
            } => {
                let jid = self.avatar_key(&jid);
                if !online { self.activities.clear_chat(&jid); }
                let entry = self.presence_by_jid.entry(jid).or_default();
                entry.online = online;
                if last_seen.is_some() {
                    entry.last_seen = last_seen;
                }
            }
            WaEvent::ChatStateChanged {
                chat_jid,
                sender,
                activity,
            } => {
                if self.link_status != LinkStatus::Connected { return; }
                let changed = self.update_activity(&chat_jid, &sender, activity);
                self.schedule_activity_expiry(cx);
                if !changed { return; }
            }
            WaEvent::ChatActionSynced {
                chat_jid,
                pinned,
                archived,
                muted_until,
                mark_read,
                deleted,
                cleared,
            } => {
                // Also resolve alias JID (LID <-> PN) so PinUpdate/ArchiveUpdate always updates the visible row.
                let mut target_jids = vec![chat_jid.clone()];
                let cj_u = formatting::strip_jid_user(chat_jid.as_str());
                let (_, _, _, mapped_pn) = self.lookup_contact_parts(cj_u);
                if let Some(pn) = mapped_pn {
                    let pn_jid = Jid::new(format!("{pn}@s.whatsapp.net"));
                    if pn_jid.as_str() != chat_jid.as_str() {
                        target_jids.push(pn_jid);
                    }
                }
                for tj in &target_jids {
                    if let Some(p) = pinned {
                        let _ = self.store.set_chat_pinned(tj, p);
                    }
                    if let Some(a) = archived {
                        let _ = self.store.set_chat_archived(tj, a);
                    }
                    if let Some(m) = muted_until {
                        let _ = self.store.set_chat_muted_until(tj, m);
                    }
                    if let Some((read, through)) = mark_read {
                        let result = if read { self.store.sync_read(tj, through) }
                            else { self.store.set_chat_unread(tj, 1) };
                        if let Err(e) = result { self.notice_banner = Some(format!("Read sync failed: {e}")); }
                        self.reload_reads(tj, false);
                    }
                    if cleared {
                        let _ = self.store.clear_chat_messages(tj);
                    }
                    if deleted {
                        let _ = self.store.delete_chat(tj);
                    }
                }
                self.refresh_chats();
                self.refresh_tray_unread();
            }
            WaEvent::StarSynced {
                message_id,
                starred,
            } => {
                let _ = self.store.set_message_starred(&message_id, starred);
                if let Some(m) = self.messages.iter_mut().find(|m| m.id == message_id) {
                    m.starred = starred;
                }
            }
            WaEvent::FavoritesSynced(jids) => {
                let _ = self.store.apply_favorites_sync(&jids);
                self.refresh_chats();
            }
            WaEvent::ChatLockedSynced { chat_jid, locked } => {
                let _ = self.store.set_chat_locked(&chat_jid, locked);
                self.refresh_chats();
            }
            WaEvent::ChatThemeSynced { chat_jid, theme_id } => {
                let _ = self.store.set_chat_theme(&chat_jid, &theme_id);
                self.refresh_chats();
            }
            WaEvent::ContactNoteSynced {
                id,
                chat_jid,
                content,
                deleted,
                ts,
            } => {
                if deleted {
                    let _ = self.store.delete_contact_note(&id);
                    self.contact_notes.remove(&chat_jid);
                } else {
                    let note = ContactNote {
                        id,
                        chat_jid: chat_jid.clone(),
                        content,
                        updated_at: ts,
                    };
                    let _ = self.store.upsert_contact_note(&note);
                    self.contact_notes.insert(chat_jid, note);
                }
            }
            WaEvent::QuickReplySynced {
                id,
                shortcut,
                message,
                deleted,
            } => {
                if deleted {
                    let _ = self.store.delete_quick_reply(&shortcut);
                } else {
                    let _ = self.store.upsert_quick_reply(&id, &shortcut, &message);
                }
                self.quick_replies = self.store.list_quick_replies();
            }
            WaEvent::VoiceTranscriptReady {
                message_id,
                transcript,
            } => {
                let _ = self.store.save_message_transcript(
                    message_id.as_str(),
                    &transcript,
                    now_unix_secs(),
                );
                self.voice_transcripts
                    .insert(message_id.as_str().to_string(), transcript.clone());
                self.notice_banner = Some(format!("Transcript: {transcript}"));
            }
            WaEvent::GroupTitlesResolved(titles) => {
                if let Err(err) = self.store.write_batch(|| {
                    for (jid, title) in &titles {
                        self.store.update_chat_title(jid, title)?;
                    }
                    Ok(())
                }) {
                    self.notice_banner = Some(format!("Could not save group names: {err}"));
                }
                for (j, name) in &titles {
                    if self.groups.get(j).is_some_and(|g| g.subject != *name) {
                        self.groups.invalidate(j);
                    }
                }
                self.group_titles.extend(titles);
                self.refresh_chats();
            }
            WaEvent::ContactsDiscovered(items) => {
                let mut merged = false;
                let changed: Vec<_> = items
                    .into_iter()
                    .filter(|(key, pn, name)| {
                        !self
                            .contact_records
                            .get(formatting::strip_jid_user(key))
                            .is_some_and(|r| {
                                (pn.is_empty() || r.phone == *pn)
                                    && (name.is_empty() || r.push_name == *name)
                            })
                    })
                    .collect();
                if changed.is_empty() {
                    return;
                }
                if let Err(e) = self.store.write_batch(|| {
                    for (k, pn, name) in &changed {
                        self.store.upsert_contact_alias(k, pn, name)?;
                        let ck = formatting::strip_jid_user(k);
                        let cp = formatting::strip_jid_user(pn);
                        if !ck.is_empty() && !cp.is_empty() && ck != cp {
                            merged |= self.store.merge_lid_chat_into_pn(
                                &format!("{ck}@lid"),
                                &format!("{cp}@s.whatsapp.net"),
                            )?;
                        }
                    }
                    Ok(())
                }) {
                    self.notice_banner = Some(format!("Could not save contacts: {e}"));
                } else {
                    self.contact_index.invalidate();
                    self.directory.dirty = true;
                    self.sidebar_rows = None;
                    for (key, pn, _) in changed {
                        for k in [
                            formatting::strip_jid_user(&key),
                            formatting::strip_jid_user(&pn),
                        ] {
                            if k.is_empty() {
                                continue;
                            }
                            match self.store.contact(k) {
                                Ok(Some(r)) => {
                                    if !r.phone.is_empty() && r.key != r.phone {
                                        self.alias_by_phone.insert(r.phone.clone(), r.key.clone());
                                    }
                                    self.contact_records.insert(r.key.clone(), r);
                                }
                                Ok(None) => {}
                                Err(e) => {
                                    self.notice_banner =
                                        Some(format!("Could not load contact: {e}"))
                                }
                            }
                        }
                    }
                    if merged {
                        self.refresh_chats();
                    }
                }
            }
            WaEvent::SavedContactsDiscovered(items) => {
                for (k, pn, saved) in items {
                    let _ = self.store.upsert_saved_contact(&k, &pn, &saved);
                    let ck = formatting::strip_jid_user(&k);
                    let cp = formatting::strip_jid_user(&pn);
                    if !ck.is_empty() && !cp.is_empty() && ck != cp {
                        let _ = self.store.merge_lid_chat_into_pn(
                            &format!("{ck}@lid"),
                            &format!("{cp}@s.whatsapp.net"),
                        );
                    }
                }
                self.refresh_contacts();
                self.refresh_chats();
            }
            WaEvent::ContactUsernamesDiscovered(items) => {
                for (k, pn, uname) in items {
                    let _ = self.store.upsert_contact_username(&k, &pn, &uname);
                }
                self.refresh_contacts();
            }
            WaEvent::HistoryBatch(batch, _permit) => {
                let partial_only = batch.iter().all(|chat| chat.partial);
                let update_other = batch
                    .iter()
                    .any(|chat| Some(&chat.jid) == self.other.selected_jid.as_ref());
                let update_selected = batch
                    .iter()
                    .any(|chat| Some(&chat.jid) == self.selected_jid.as_ref());
                let result = self.store.write_batch(|| {
                    for sc in batch {
                        // Participating group names can arrive before the first history page.
                        let name = self.group_titles.get(sc.jid.as_str()).unwrap_or(&sc.name);
                        self.store.upsert_history_chat(
                            &sc.jid,
                            name,
                            sc.unread,
                            &sc.last_preview,
                            sc.last_ts,
                            sc.pinned,
                            sc.archived,
                            sc.muted_until,
                        )?;
                        if sc.locked {
                            self.store.set_chat_locked(&sc.jid, true)?;
                        }
                        if let Some(secs) = sc.ephemeral_secs {
                            self.store
                                .sync_history_timer(&sc.jid, secs, sc.last_ts)?;
                        }
                        for sm in sc.messages {
                            let row = MessageRow {
                                id: sm.id,
                                chat_jid: sc.jid.clone(),
                                sender: sm.sender,
                                direction: sm.direction,
                                body: sm.body,
                                ts: sm.ts,
                                media: sm.media,
                                starred: false,
                                status: MessageStatus::Delivered,
                                reply_to: sm.reply_to,
                                reactions: sm.reactions,
                                edited: false,
                                deleted: false,
                                forwarded: sm.forwarded,
                                rich: sm.rich,
                            };
                            self.store.insert_message(&row, false)?;
                        }
                        if !sc.partial {
                            self.store.seed_history_unread(&sc.jid)?;
                        }
                    }
                    Ok(())
                });
                if let Err(err) = result {
                    self.notice_banner = Some(format!("Could not save chat history: {err}"));
                    cx.notify();
                    return;
                }
                if partial_only { return; }
                self.schedule_media_sync(cx);
                self.refresh_chats();
                for (other, changed) in [(false, update_selected), (true, update_other)] {
                    if !changed {
                        continue;
                    }
                    if other {
                        self.swap_panes();
                    }
                    if !self.reads.more_recent && let Some(sel) = &self.selected_jid {
                        let offset = self.message_list_state.logical_scroll_top();
                        let anchor = self.messages.get(offset.item_ix).map(|m| m.id.clone());
                        match self
                            .store
                            .load_messages(sel, self.messages.len().max(MESSAGE_PAGE_SIZE))
                        {
                            Ok(page) => {
                                self.messages = page;
                                self.message_list_state.reset(self.messages.len());
                                if let Some(id) = anchor
                                    && let Some(ix) = self.messages.iter().position(|m| m.id == id)
                                {
                                    self.message_list_state.scroll_to(gpui::ListOffset {
                                        item_ix: ix,
                                        ..offset
                                    });
                                }
                            }
                            Err(e) => {
                                self.notice_banner = Some(format!("Could not load history: {e}"))
                            }
                        }
                    }
                    if other {
                        self.swap_panes();
                    }
                }
                if update_selected || update_other {
                    for jid in [self.selected_jid.clone(), self.other.selected_jid.clone()].into_iter().flatten() {
                        self.reload_reads(&jid, false);
                    }
                    self.hydrate_visible_chat_media_and_mentions(cx);
                }
                self.refresh_tray_unread();
            }
            WaEvent::MessageReceived {
                id,
                chat_jid,
                sender,
                direction,
                body,
                ts,
                media,
                reply_to,
                forwarded,
                rich,
            } => {
                let row = MessageRow {
                    id,
                    chat_jid: chat_jid.clone(),
                    sender: sender.clone(),
                    direction,
                    body,
                    ts,
                    media,
                    starred: false,
                    status: if direction == MessageDirection::Outgoing {
                        MessageStatus::Sent
                    } else {
                        MessageStatus::Delivered
                    },
                    reply_to,
                    reactions: Vec::new(),
                    edited: false,
                    deleted: false,
                    forwarded,
                    rich,
                };
                let open = self.selected_jid.as_ref() == Some(&chat_jid);
                if direction == MessageDirection::Incoming && self.update_activity(chat_jid.as_str(), &sender, ChatActivityKind::Idle) {
                    cx.notify();
                }
                let reading = visible && open && !self.reads.above_bottom && self.can_read(false);
                let incoming = direction == MessageDirection::Incoming;
                let fresh = match self.store.insert_live(&row, incoming) {
                    Ok(new) => new,
                    Err(e) => {
                        self.notice_banner = Some(format!("Could not save message: {e}"));
                        cx.notify();
                        return;
                    }
                };
                if !fresh {
                    if open && row.media.is_some()
                        && let Some(existing) = self.messages.iter_mut().find(|m| m.id == row.id)
                        && !existing.deleted && !existing.rich.view_once_opened
                        && existing.rich.view_once == row.rich.view_once
                    {
                        if let Some(new) = row.media {
                            if let Some(old) = &mut existing.media {
                                if new.file_name.is_some() && ((row.rich.original_document_name && !existing.rich.original_document_name)
                                    || old.file_name.as_deref().is_none_or(|n| !formatting::document_label(n)))
                                {
                                    old.file_name = new.file_name;
                                }
                                if old.file_size == 0 { old.file_size = new.file_size; }
                                if old.mime_type.as_deref().is_none_or(str::is_empty) { old.mime_type = new.mime_type; }
                                old.local_path = old.local_path.take().or(new.local_path);
                                old.thumb_path = old.thumb_path.take().or(new.thumb_path);
                                old.width = old.width.filter(|&w| w > 0).or(new.width);
                                old.height = old.height.filter(|&h| h > 0).or(new.height);
                            } else {
                                existing.media = Some(new);
                            }
                            existing.rich.original_document_name |= row.rich.original_document_name;
                            existing.rich.doc_page_count = existing.rich.doc_page_count.max(row.rich.doc_page_count);
                            if let Some(meta) = row.rich.download_meta {
                                if existing.rich.download_meta.is_none() {
                                    self.media_failed.remove(&format!("{chat_jid}/{}", row.id.as_str()));
                                }
                                existing.rich.download_meta = Some(meta);
                            }
                        }
                        self.invalidate_message(&row.id);
                        if visible { self.hydrate_visible_chat_media_and_mentions(cx); }
                    }
                    return;
                }
                self.refresh_row(&chat_jid);
                self.refresh_tray_unread();
                if incoming {
                    self.maybe_trigger_auto_reply(&chat_jid, &sender);
                    let chat = self.chats.iter().find(|c| c.jid == chat_jid);
                    let muted =
                        chat.is_some_and(|c| c.muted_until > now_unix_secs() || c.muted_until < 0);
                    if !muted && self.settings.incoming_sounds {
                        os_integration::play_sound_cue(true, &self.settings.audio_output_device);
                    }
                    let group = chat_jid.as_str().ends_with("@g.us");
                    let enabled = if group {
                        self.settings.notify_groups
                    } else {
                        self.settings.notify_messages
                    };
                    if !reading && !muted && enabled {
                        let hidden = !self.settings.notify_previews
                            || self.app_locked
                            || chat.is_some_and(|c| c.locked)
                            || self.privacy_blur.enabled;
                        let sender = self.resolve_group_sender_header(&sender).0;
                        let title = chat.map(|c| self.resolve_chat_title(c)).unwrap_or_else(|| {
                            if chat_jid.as_str().ends_with("@g.us") {
                                "WhatsApp Group".into()
                            } else {
                                sender.clone()
                            }
                        });
                        let body = if row.rich.view_once || row.body.trim().is_empty() {
                            "New message".into()
                        } else {
                            formatting::strip_mention_markers(&self.resolve_message_body(&row.body))
                        };
                        let (title, body) = formatting::notification_text(
                            &title,
                            &sender,
                            &body,
                            chat_jid.as_str().ends_with("@g.us"),
                            hidden,
                            self.settings.notify_previews,
                        );
                        os_integration::send_chat_notification(chat_jid.as_str(), title, body);
                    }
                }
                if open {
                    if incoming { self.add_pending_read(&row); }
                    self.insert_timeline_row(row);
                    if visible {
                        self.hydrate_visible_chat_media_and_mentions(cx);
                    }
                }
            }
            WaEvent::MediaFailed { chat_jid, id } => {
                if self.pending_document.as_ref().is_some_and(|(j, mid)| j == &chat_jid && mid == &id) {
                    self.pending_document = None;
                }
                let key = format!("{chat_jid}/{}", id.as_str());
                self.media_dl_requested.remove(&key);
                if self.media_failed.len() >= 1024
                    && let Some(old) = self.media_failed.iter().next().cloned()
                {
                    self.media_failed.remove(&old);
                }
                self.media_failed.insert(key.clone());
                self.finish_media_sync(&key, cx);
            }
            WaEvent::MediaDownloaded {
                id,
                chat_jid,
                local_path,
                thumb_path,
                width,
                height,
            } => {
                let key = format!("{chat_jid}/{}", id.as_str());
                self.media_dl_requested.remove(&key);
                self.media_failed.remove(&key);
                self.invalidate_image(&local_path);
                if let Some(path) = &thumb_path && path != &local_path {
                    self.invalidate_image(path);
                }
                if let Err(err) = self.store.update_message_media(
                    &chat_jid, &id,
                    &local_path,
                    thumb_path.as_deref(),
                    width,
                    height,
                ) {
                    self.notice_banner = Some(format!("Could not save media location: {err}"));
                }
                let mut should_auto_transcribe = false;
                for m in self.messages.iter_mut().chain(&mut self.gallery) {
                    if m.chat_jid == chat_jid && !m.deleted && !m.rich.view_once_opened
                        && m.id == id
                        && let Some(att) = m.media.as_mut()
                    {
                        att.local_path = Some(local_path.clone());
                        if let Some(tp) = &thumb_path {
                            att.thumb_path = Some(tp.clone());
                        }
                        att.width = width.or(att.width);
                        att.height = height.or(att.height);
                        if att.kind == MediaKind::Audio && !m.rich.view_once
                            && self.settings.auto_transcribe_voice_notes
                            && !self.settings.whisper_cli_path.is_empty()
                        {
                            should_auto_transcribe = true;
                        }
                    }
                }
                self.invalidate_message(&id);
                if self.pending_document.as_ref().is_some_and(|(j, mid)| j == &chat_jid && mid == &id) {
                    self.pending_document = None;
                    if visible && let Some(msg) = self.messages.iter().chain(&self.gallery).find(|m| m.chat_jid == chat_jid && m.id == id).cloned() {
                        self.open_file_preview_with_context(local_path.clone(), &msg, cx);
                    }
                }
                if should_auto_transcribe {
                    self.send_cmd(WaCommand::TranscribeVoiceNote {
                        message_id: id.clone(),
                        path: local_path.clone(),
                        whisper_cli: self.settings.whisper_cli_path.clone(),
                    });
                }
                if visible && self.selected_jid.as_ref() == Some(&chat_jid) {
                    self.hydrate_visible_chat_media_and_mentions(cx);
                }
                self.finish_media_sync(&key, cx);
            }
            WaEvent::StatusUpdateReceived(st) => {
                if st.ts <= now_unix_secs() - 86_400 { return; }
                let _ = self.store.insert_status_update(&st);
                self.upsert_status(st);
            }
            WaEvent::StatusPublished { mut item, recipients } => {
                item.sender_jid = self.own_jid.clone().or_else(|| self.own_lid.clone()).unwrap_or_else(|| "You".into());
                if !item.body.is_empty() && self.status_draft_input.read(cx).value().trim() == item.body {
                    self.status_draft_input.update(cx, |input, cx| input.clear(cx));
                }
                self.notice_banner = Some(if self.store.save_published_status(&item, &recipients).is_ok() {
                    format!("Status shared with {} contacts.", recipients.len())
                } else {
                    "Status sent, but the recipient list could not be saved on this device.".into()
                });
                self.viewed_status_ids.insert(item.id.clone());
                self.upsert_status(item);
            }
            WaEvent::StatusRevoked(id) => {
                self.remove_status(&id, cx);
                self.notice_banner = Some("Status deleted.".into());
            }
            WaEvent::StatusLiked { id, liked } => {
                if !self
                    .status_updates
                    .iter()
                    .any(|s| s.id == id && !self.is_own_jid(&s.sender_jid))
                {
                    return;
                }
                let _ = self.store.set_status_liked(&id, liked);
                if liked {
                    self.liked_status_ids.insert(id);
                } else {
                    self.liked_status_ids.remove(&id);
                }
            }
            WaEvent::StatusViewerLike {
                id,
                viewer,
                ts,
                liked,
            } => {
                let viewer = self.avatar_key(&viewer);
                if !viewer.is_empty()
                    && !self.is_own_jid(&viewer)
                    && self
                        .status_updates
                        .iter()
                        .any(|s| s.id == id && self.is_own_jid(&s.sender_jid))
                {
                    let _ = self.store.set_viewer_like(&id, &viewer, ts, liked);
                    if self.selected_status_id.as_ref() == Some(&id) {
                        self.status_viewers = self.store.list_status_viewers(&id);
                    }
                }
            }
            WaEvent::StatusMediaFailed { status_id } => {
                self.status_downloads.remove(&status_id);
            }
            WaEvent::StatusMediaDownloaded {
                status_id,
                local_path,
            } => {
                self.status_downloads.remove(&status_id);
                self.invalidate_image(&local_path);
                let Some(st) = self.status_updates.iter_mut().find(|u| u.id == status_id) else { return };
                let Some(att) = st.media.as_mut() else { return };
                att.local_path = Some(local_path.clone());
                let kind = att.kind;
                let _ = self.store.insert_status_update(st);
                if self.selected_status_id.as_deref() != Some(status_id.as_str())
                    || self.active_tab != SidebarTab::Status || self.app_locked || !self.window_active
                    || (self.privacy_blur.enabled && self.privacy_blur.blur_media)
                {
                    return;
                }
                self.open_status_media(status_id, local_path, kind, cx);
            }
            WaEvent::AvatarUnavailable { jid, reason } => {
                self.avatar_queue.finish(&jid, Some(reason));
                self.pump_avatars();
                return;
            }
            WaEvent::AvatarLoaded { jid, bytes } => {
                self.queue_avatar(jid, bytes, cx);
                return;
            }
            WaEvent::GroupInfoLoaded(serial, info) => {
                let Some(info) = self.groups.complete(serial, info) else {
                    return;
                };
                if !info.subject.trim().is_empty() {
                    self.sidebar_rows = None;
                    self.group_titles
                        .insert(info.jid.clone(), info.subject.clone());
                    if let Err(e) = self.store.update_chat_title(&info.jid, &info.subject) {
                        self.notice_banner = Some(format!("Could not update group title: {e}"));
                    }
                    if let Some(c) = self.chats.iter_mut().find(|c| c.jid.as_str() == info.jid) {
                        c.name = info.subject.clone();
                    }
                }
                self.group_announcement_only
                    .insert(info.jid.clone(), info.is_announcement());
                let group = Jid::new(&info.jid);
                if let Some(chat) = self.chats.iter_mut().find(|chat| chat.jid == group)
                    && chat.disappearing_secs != info.disappearing_secs
                {
                    chat.disappearing_secs = info.disappearing_secs;
                    if let Err(e) = self
                        .store
                        .set_chat_disappearing(&group, info.disappearing_secs)
                    {
                        self.notice_banner = Some(format!("Could not save the group timer: {e}"));
                    }
                }
                if self
                    .selected_jid
                    .as_ref()
                    .is_some_and(|j| j.as_str() == info.jid)
                {
                    self.active_group_info = Some(info);
                }
            }
            WaEvent::UserInfoLoaded {
                jid, status_text, ..
            } => {
                if let Some(about) = status_text {
                    self.user_about_by_jid.insert(jid, about);
                }
            }
            WaEvent::IncomingCallRinging(offer) => {
                if self.settings.notify_calls
                    && self
                        .incoming_call
                        .as_ref()
                        .is_none_or(|old| old.call_id != offer.call_id)
                {
                    let description = if offer.is_video {
                        "Incoming video call"
                    } else {
                        "Incoming voice call"
                    };
                    let title = if self.app_locked
                        || !self.settings.notify_previews
                        || self.privacy_blur.enabled
                        || self
                            .chats
                            .iter()
                            .any(|c| c.jid.as_str() == offer.from_jid && c.locked)
                    {
                        "RustWisp".to_string()
                    } else {
                        self.resolve_contact_label(&offer.from_jid)
                    };
                    os_integration::send_desktop_notification(title, description.into());
                }
                self.incoming_call = Some(offer);
            }
            WaEvent::IncomingCallDismissed { .. } => self.incoming_call = None,
            WaEvent::ActiveCallUpdated(state) => {
                if state.is_none() {
                    self.call_remote_frames.clear();
                    self.call_local_frame = None;
                }
                self.active_call = state;
            }
            WaEvent::CallVideoFrame {
                participant_jid,
                width,
                height,
                rgba,
            } => {
                if let Some(h) = gpui_image::from_rgba(width, height, rgba) {
                    self.call_remote_frames.insert(participant_jid, h);
                }
            }
            WaEvent::LocalCallVideoFrame {
                width,
                height,
                rgba,
            } => {
                self.call_local_frame = gpui_image::from_rgba(width, height, rgba);
            }
            WaEvent::CallLinkCreated(link) => self.last_call_link = Some(link),
            WaEvent::CallLogged(entry) => {
                let _ = self.store.upsert_call_log(&entry);
                if let Some(existing) = self
                    .call_logs
                    .iter_mut()
                    .find(|c| c.call_id == entry.call_id)
                {
                    *existing = entry;
                } else {
                    self.call_logs.insert(0, entry);
                }
                self.call_logs.sort_by(|a, b| b.ts.cmp(&a.ts));
            }
            WaEvent::ChannelsLoaded(list) => {
                let _ = self.store.upsert_channels(&list);
                self.channels = self.store.list_channels();
                if self.channels.is_empty() {
                    self.channels = list;
                }
            }
            WaEvent::ChannelCategoriesLoaded(cats) => self.channel_categories = cats,
            WaEvent::CommunitiesLoaded(list) => {
                for item in &list {
                    if self.community_roots.insert(item.jid.clone()) {
                        self.avatar_queue.finish(&item.jid, None);
                    }
                }
                self.communities = list;
            }
            WaEvent::LabelsLoaded {
                labels,
                memberships,
            } => {
                self.labels = labels;
                self.sidebar_rows = None;
                self.chat_labels.clear();
                for (cj, lid) in memberships {
                    self.chat_labels.entry(cj).or_default().insert(lid);
                }
            }
            WaEvent::CatalogLoaded(prods) => self.catalog_products = prods,
            WaEvent::CatalogProductMutated {
                product,
                deleted_id,
            } => {
                if let Some(del) = deleted_id {
                    self.catalog_products.retain(|p| p.id != del);
                }
                if let Some(prod) = product {
                    self.catalog_products.push(prod);
                }
            }
            WaEvent::SharableEventsLoaded(evs) => {
                for e in &evs {
                    let _ = self.store.upsert_sharable_event(e);
                }
                self.sharable_events = self.store.load_sharable_events();
            }
            WaEvent::CrmCustomersLoaded(list) => {
                for c in &list {
                    let _ = self.store.upsert_crm_customer(c);
                }
                self.crm_customers = self.store.load_crm_customers();
            }
            WaEvent::ChatAssignmentSynced(mut item) => {
                if item.agent_name.is_empty()
                    && let Some(prev) = self.chat_assignments.get(&item.chat_jid)
                {
                    item.agent_name = prev.agent_name.clone();
                }
                let _ = self.store.upsert_chat_assignment(&item);
                self.chat_assignments.insert(item.chat_jid.clone(), item);
            }
            WaEvent::TeamInvitesLoaded(list) => self.team_invites = list,
            WaEvent::SmartRepliesLoaded(list) => self.smart_replies = list,
            WaEvent::BotsLoaded(list) => self.bots = list,
            WaEvent::BusinessAddressSuggestionsLoaded(s) => self.business_address_suggestions = s,
            WaEvent::BusinessCustomUrlLoaded(u) => self.business_custom_url = u,
            WaEvent::CtwaAdPagesLoaded(p) => self.ctwa_ad_pages = p,
            WaEvent::CtwaReachLoaded(r) => self.ctwa_reach = Some(r),
            WaEvent::BroadcastCampaignCompleted(c) => {
                let _ = self.store.upsert_broadcast_campaign(&c);
                self.broadcast_campaigns = self.store.load_broadcast_campaigns();
                self.notice_banner = Some(format!(
                    "Campaign '{}' delivered to {}/{} contacts.",
                    c.name, c.delivered_count, c.recipient_count
                ));
            }
            WaEvent::GroupJoinRequestsLoaded { jid, requests } => {
                self.notice_banner = Some(match requests.len() {
                    0 => "No pending join requests.".into(),
                    1 => "1 pending join request.".into(),
                    n => format!("{n} pending join requests."),
                });
                if self
                    .selected_jid
                    .as_ref()
                    .is_some_and(|j| j.as_str() == jid)
                {
                    self.active_group_join_requests = requests;
                }
            }
            WaEvent::GroupJoinRequestHandled {
                jid,
                member_jid,
                approved,
            } => {
                if self
                    .selected_jid
                    .as_ref()
                    .is_some_and(|j| j.as_str() == jid)
                {
                    self.active_group_join_requests
                        .retain(|entry| entry.jid != member_jid);
                }
                self.notice_banner = Some(if approved {
                    "Join request approved.".into()
                } else {
                    "Join request rejected.".into()
                });
            }
            WaEvent::GifsLoaded(list) => {
                self.gifs_loaded = list;
            }
            WaEvent::GifSearchError(msg) => {
                self.notice_banner = Some(format!("GIF search error: {msg}"));
            }
            WaEvent::ScheduledPublished {
                id,
                chat_jid,
                body,
                send_at,
                reveal_key_id,
            } => {
                let item = ScheduledMessage {
                    id,
                    chat_jid,
                    body,
                    send_at,
                    reveal_key_id,
                };
                let _ = self.store.insert_scheduled_message(&item);
                self.scheduled_messages = self.store.list_scheduled_messages();
            }
            WaEvent::ScheduledCompleted { reveal_key_id } => {
                let matching_ids: Vec<String> = self
                    .scheduled_messages
                    .iter()
                    .filter(|s| s.reveal_key_id == reveal_key_id)
                    .map(|s| s.id.clone())
                    .collect();
                for id in matching_ids {
                    let _ = self.store.delete_scheduled_message(&id);
                }
                self.scheduled_messages = self.store.list_scheduled_messages();
            }
            WaEvent::ChannelPostsLoaded {
                jid,
                posts,
                subscribers,
                is_admin,
                next,
                serial,
            } => {
                if !crate::runtime::current_page(
                    self.selected_channel_jid.as_deref(),
                    self.channel_serial,
                    &jid,
                    serial,
                ) {
                    return;
                }
                self.channel_loading = false;
                self.channel_next = next;
                if let Some(ch) = self.channels.iter_mut().find(|ch| ch.jid == jid) {
                    if let Some(count) = subscribers {
                        ch.subscribers = count;
                    }
                    if let Some(admin) = is_admin {
                        ch.is_admin = admin;
                    }
                }
                if self.selected_channel_jid.as_deref() == Some(jid.as_str()) {
                    self.channel_posts_error = None;
                    for post in &posts {
                        let local = post.local_path.as_ref().filter(|_| {
                            matches!(post.media_kind, Some(MediaKind::Image | MediaKind::Sticker))
                        });
                        if let Some(path) = local.or(post.thumb_path.as_ref()) {
                            self.decode_image_async(path.clone(), Some(640), cx);
                        }
                    }
                    crate::runtime::merge_posts(&mut self.active_channel_posts, posts);
                    if let Some(latest) = self.active_channel_posts.first()
                        && let Some(c) = self.channels.iter_mut().find(|c| c.jid == jid)
                        && latest.ts >= c.last_ts
                    {
                        c.last_preview = if latest.body.trim().is_empty() {
                            latest.media_label.clone().unwrap_or_default()
                        } else {
                            latest.body.clone()
                        };
                        c.last_ts = latest.ts;
                        if self.store.upsert_channels(std::slice::from_ref(c)).is_err() {
                            self.notice_banner = Some("Could not save channel update.".into());
                        }
                    }
                }
            }
            WaEvent::DirectoryChannelsLoaded(list) => {
                self.directory_channels = list;
            }
            WaEvent::ChannelInsightsLoaded { summary, .. } => {
                self.channel_insights_summary = summary;
            }
            WaEvent::ChannelAdminInfoLoaded { summary, .. } => {
                self.channel_admin_summary = summary;
            }
            WaEvent::ChannelFollowersLoaded { followers, .. } => {
                self.channel_followers = followers;
            }
            WaEvent::ChannelEnforcementsLoaded { items, .. } => {
                self.channel_enforcements = items;
            }
            WaEvent::CommunitySubgroupsLoaded {
                community_jid,
                mut subgroups,
            } => {
                if self.selected_community_jid.as_ref() != Some(&community_jid) {
                    return;
                }
                crate::runtime::normalize_subgroups(&community_jid, &mut subgroups);
                if let Some(comm) = self.communities.iter_mut().find(|c| c.jid == community_jid) {
                    comm.subgroups = subgroups
                        .iter()
                        .map(|g| {
                            (
                                g.jid.clone(),
                                if g.is_default_announcement {
                                    "Announcements".into()
                                } else {
                                    g.subject.clone()
                                },
                            )
                        })
                        .collect();
                }
                self.community_subgroups = subgroups;
            }
            WaEvent::CollectionsLoaded(list) => {
                self.catalog_collections = list;
            }
            WaEvent::OrderLoaded(ord) => {
                self.notice_banner = Some(format!(
                    "Order {} loaded · {} ({} items)",
                    ord.order_id,
                    ord.total_display,
                    ord.items.len()
                ));
                self.loaded_order = Some(ord);
            }
            WaEvent::CallLinkPreviewLoaded(prev) => {
                let mode = if prev.is_video { "Video" } else { "Voice" };
                let summary = format!(
                    "{mode} call link ({}) · host {}",
                    prev.token, prev.creator_jid
                );
                self.call_link_preview = Some(summary.clone());
                self.notice_banner = Some(summary);
            }
            WaEvent::GroupInvitePreviewLoaded(prev) => {
                self.notice_banner = Some(format!(
                    "Group invite: {} ({} members)",
                    prev.subject, prev.participant_count
                ));
            }
            WaEvent::BusinessCategoriesLoaded(list) => {
                self.business_categories = list;
            }
            WaEvent::BusinessShortLinksLoaded(list) => {
                self.business_short_links = list;
            }
            WaEvent::BusinessComplianceLoaded(text) => {
                self.business_compliance_text = text;
            }
            WaEvent::BusinessPriceTiersLoaded(list) => {
                self.business_price_tiers = list;
            }
            WaEvent::BotProfilesLoaded(list) => {
                self.bot_profiles = list;
            }
            WaEvent::LabelUpdated { label, deleted } => {
                if deleted {
                    self.labels.retain(|l| l.id != label.id);
                } else if let Some(existing) = self.labels.iter_mut().find(|l| l.id == label.id) {
                    *existing = label;
                } else {
                    self.labels.push(label);
                }
            }
            WaEvent::ChatLabelUpdated {
                chat_jid,
                label_id,
                attached,
            } => {
                self.sidebar_rows = None;
                let entry = self.chat_labels.entry(chat_jid).or_default();
                if attached {
                    entry.insert(label_id);
                } else {
                    entry.remove(&label_id);
                }
            }
            WaEvent::SecurityCodeLoaded { jid, code } => {
                self.security_codes.insert(jid.clone(), code.clone());
                self.notice_banner = Some(format!("Security code for {jid}: {code}"));
            }
            WaEvent::UsernameLookupResult {
                query,
                found_jid,
                display_name,
            } => {
                let key = format!("@{}", query.to_lowercase());
                let label = display_name.unwrap_or_else(|| key.clone());
                if !self.directory.finish_lookup(&key, found_jid, label.clone()) {
                    self.notice_banner = Some(format!("Username lookup: {label}"));
                }
            }
            WaEvent::UsernameAvailabilityResult {
                username,
                available,
                detail,
            } => {
                let status = format!(
                    "@{username}: {} ({detail})",
                    if available {
                        "available"
                    } else {
                        "unavailable"
                    }
                );
                self.username_status = Some(status.clone());
                self.notice_banner = Some(status);
            }
            WaEvent::PhoneCheckResult {
                phone,
                registered,
                jid,
            } => {
                if !self.directory.finish_lookup(&phone, jid.filter(|_| registered), format!("+{phone}")) {
                    self.notice_banner = Some(if registered {
                        format!("+{phone} uses WhatsApp.")
                    } else {
                        format!("+{phone} is not registered on WhatsApp.")
                    });
                }
            }
            WaEvent::OwnUsernameLoaded(uname) => {
                self.directory.dirty = true;
                self.own_username = uname.clone();
                if let Some(u) = uname {
                    self.notice_banner = Some(format!("Your username: @{u}"));
                }
            }
            WaEvent::ProfileUpdated { push_name } => {
                if let Some(pn) = push_name {
                    self.own_push_name = pn;
                    self.directory.dirty = true;
                }
            }
            WaEvent::StickerSearchResults { chat, request, paths, more, error } => {
                let browser = if self.selected_jid.as_ref() == Some(&chat) {
                    &mut self.browser
                } else if self.other.selected_jid.as_ref() == Some(&chat) {
                    &mut self.other.browser
                } else { return; };
                if !browser.loading || browser.request != request { return; }
                browser.loading = false;
                browser.status = error.or_else(|| (paths.is_empty() && more.is_none())
                    .then(|| "No matching stickers on GIPHY.".to_owned()));
                browser.more = more;
                for path in paths {
                    self.image_queue.failed.remove(&path);
                    if !browser.remote.contains(&path) { browser.remote.push(path); }
                }
            }
            WaEvent::StickerSent { filehash, local_path } => {
                let item = SyncedStickerItem {
                    is_favorite: self.favorite_sticker_hashes.contains(&filehash),
                    filehash,
                    local_path,
                    updated_at: now_unix_secs(),
                };
                if let Err(error) = self.store.upsert_synced_sticker(&item) {
                    self.notice_banner = Some(format!("Could not save recent sticker: {error}"));
                }
                self.synced_stickers.retain(|s| s.filehash != item.filehash && s.local_path != item.local_path);
                self.synced_stickers.insert(0, item);
            }
            WaEvent::StickerPackLoaded { name, paths } => {
                for path in &paths {
                    self.image_queue.failed.remove(path);
                }
                self.loaded_sticker_paths = paths.clone();
                self.notice_banner = Some(format!(
                    "Sticker pack '{name}' loaded ({} stickers).",
                    paths.len()
                ));
            }
            WaEvent::BlocklistLoaded(list) => {
                self.blocklist = list.clone();
                self.notice_banner = Some(format!("Blocklist synced ({} contacts).", list.len()));
            }
            WaEvent::MessageSendFailed { local_id, .. } => {
                self.failed_sends.insert(local_id);
                self.notice_banner = Some("Message could not be sent.".into());
            }
            WaEvent::IncomingVideoUpgradeRequest => {
                self.notice_banner =
                    Some("Peer requested switching this call to video.".to_string());
            }
            WaEvent::PollCreatedMeta {
                message_id,
                creator_jid,
                message_secret,
            } => {
                if let Ok(Some(rich)) =
                    self.store
                        .save_message_secret(&message_id, &creator_jid, &message_secret)
                    && let Some(m) = self.messages.iter_mut().find(|m| m.id == message_id)
                {
                    m.rich = rich;
                }
            }
            WaEvent::EventCreatedMeta {
                message_id,
                creator_jid,
                message_secret,
            } => {
                if let Ok(Some(rich)) =
                    self.store
                        .save_message_secret(&message_id, &creator_jid, &message_secret)
                    && let Some(m) = self.messages.iter_mut().find(|m| m.id == message_id)
                {
                    m.rich = rich;
                }
            }
            WaEvent::SecurityIdentityChanged { user_jid } => {
                let label = self.resolve_contact_label(&user_jid);
                if self.settings.security_notifications {
                    self.notice_banner = Some(format!(
                        "Security code changed with {label}. Tap Contact Info to verify."
                    ));
                }
                let sys_msg = MessageRow {
                    id: MessageId::new(format!("sec_{}_{}", user_jid, now_unix_secs_ms())),
                    chat_jid: Jid::new(user_jid.clone()),
                    sender: "System".to_string(),
                    direction: MessageDirection::Incoming,
                    body: format!("Your security code with {label} changed."),
                    ts: now_unix_secs(),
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
                let _ = self.store.insert_message(&sys_msg, false);
                if self
                    .selected_jid
                    .as_ref()
                    .is_some_and(|j| j.as_str() == user_jid)
                {
                    self.messages.push(sys_msg);
                    self.message_list_state.reset(self.messages.len());
                }
            }
            WaEvent::PrivacySynced {
                last_seen,
                profile_photo,
                about,
                read_receipts,
                online_everyone,
                group_add,
                call_add_known_only,
                messages_contacts_only,
                defense_mode,
            } => {
                if let Some(v) = last_seen {
                    self.settings.last_seen = v;
                    let _ = self.store.save_setting("last_seen", v.as_str());
                }
                if let Some(v) = profile_photo {
                    self.settings.profile_photo_visibility = v;
                    let _ = self
                        .store
                        .save_setting("profile_photo_visibility", v.as_str());
                }
                if let Some(v) = about {
                    self.settings.about_visibility = v;
                    let _ = self.store.save_setting("about_visibility", v.as_str());
                }
                if let Some(v) = read_receipts {
                    self.settings.read_receipts = v;
                    let _ = self
                        .store
                        .save_setting("read_receipts", if v { "1" } else { "0" });
                }
                if let Some(v) = online_everyone {
                    self.settings.online_visibility_everyone = v;
                    let _ = self
                        .store
                        .save_setting("online_visibility_everyone", if v { "1" } else { "0" });
                }
                if let Some(v) = group_add {
                    self.settings.group_add_visibility = v;
                    let _ = self.store.save_setting("group_add_visibility", v.as_str());
                }
                if let Some(v) = call_add_known_only {
                    self.settings.call_add_known_only = v;
                    let _ = self
                        .store
                        .save_setting("call_add_known_only", if v { "1" } else { "0" });
                }
                if let Some(v) = messages_contacts_only {
                    self.settings.messages_contacts_only = v;
                    let _ = self
                        .store
                        .save_setting("messages_contacts_only", if v { "1" } else { "0" });
                }
                if let Some(v) = defense_mode {
                    self.settings.defense_mode_enabled = v;
                    let _ = self
                        .store
                        .save_setting("defense_mode_enabled", if v { "1" } else { "0" });
                }
                self.notice_banner =
                    Some("Privacy settings synced from WhatsApp server.".to_string());
            }
            WaEvent::LinkPreviewsDisabledSynced(disabled) => {
                self.settings.disable_link_previews = disabled;
                let _ = self
                    .store
                    .save_setting("disable_link_previews", if disabled { "1" } else { "0" });
            }
            WaEvent::KeepChatsArchivedSynced(keep) => {
                self.settings.keep_chats_archived = keep;
                let _ = self
                    .store
                    .save_setting("keep_chats_archived", if keep { "1" } else { "0" });
            }
            WaEvent::GroupInviteLinkLoaded { jid, link } => {
                if let Ok(mut cb) = arboard::Clipboard::new() {
                    let _ = cb.set_text(link.clone());
                }
                self.group_invite_links.insert(jid, link.clone());
                self.notice_banner = Some(format!("Group invite link copied: {link}"));
            }
            WaEvent::GroupReportedMessagesLoaded { jid, reports } => {
                let n = reports.len();
                self.group_reported_messages.insert(jid, reports);
                self.notice_banner = Some(format!("Loaded {n} reported group message(s)."));
            }
            WaEvent::GroupMembershipChanged {
                jid,
                is_participant,
            } => {
                if !is_participant { self.activities.clear_chat(&jid); }
                self.groups.invalidate(&jid);
                if let Some(info) = self.active_group_info.as_mut().map(Arc::make_mut)
                    && info.jid == jid
                {
                    info.i_am_participant = is_participant;
                }
                let title = self.resolve_contact_label(&jid);
                self.notice_banner = Some(if !is_participant {
                    format!("You are no longer a participant in {title}.")
                } else {
                    format!("Group settings updated for {title}.")
                });
            }
            WaEvent::ChannelPostReceived { channel_jid, post } => {
                let preview_text = if !post.body.trim().is_empty() {
                    post.body.clone()
                } else {
                    post.media_label
                        .clone()
                        .unwrap_or_else(|| "Update".to_string())
                };
                if let Some(ch) = self.channels.iter_mut().find(|c| c.jid == channel_jid) {
                    if post.ts >= ch.last_ts {
                        ch.last_preview = preview_text;
                    }
                    ch.last_ts = ch.last_ts.max(post.ts);
                    if self.selected_channel_jid.as_deref() != Some(channel_jid.as_str())
                        || self.active_tab != SidebarTab::Channels
                        || !self.window_active
                        || self.app_locked
                    {
                        ch.unread_count = ch.unread_count.saturating_add(1);
                    }
                    let updated = ch.clone();
                    let _ = self.store.upsert_channels(&[updated]);
                }
                self.channels.sort_by(|a, b| {
                    b.last_ts
                        .cmp(&a.last_ts)
                        .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
                });
                if self.selected_channel_jid.as_deref() == Some(channel_jid.as_str()) {
                    crate::runtime::merge_posts(&mut self.active_channel_posts, vec![post]);
                }
            }
            WaEvent::ChannelMediaDownloaded {
                channel_jid,
                server_id,
                local_path,
            } => {
                if self.selected_channel_jid.as_deref() == Some(channel_jid.as_str())
                    && let Some(p) = self
                        .active_channel_posts
                        .iter_mut()
                        .find(|p| p.server_id == server_id)
                {
                    p.local_path = Some(local_path.clone());
                    if matches!(p.media_kind, Some(MediaKind::Image | MediaKind::Sticker)) {
                        self.decode_image_async(local_path, Some(960), cx);
                    }
                }
            }
            WaEvent::ChannelMyAddOnsLoaded {
                channel_jid,
                my_reactions,
                my_votes_count,
            } => {
                self.channel_my_reactions
                    .insert(channel_jid.clone(), my_reactions);
                self.channel_my_votes_count
                    .insert(channel_jid, my_votes_count);
            }
            WaEvent::ChannelsError(err) => {
                self.channels_error = Some(err.clone());
                self.notice_banner = Some(err);
            }
            WaEvent::ChannelPostsError { jid, error, serial } => {
                if !crate::runtime::current_page(
                    self.selected_channel_jid.as_deref(),
                    self.channel_serial,
                    &jid,
                    serial,
                ) {
                    return;
                }
                self.channel_loading = false;
                if self.selected_channel_jid.as_deref() == Some(jid.as_str()) {
                    self.channel_posts_error = Some(error);
                }
            }
            WaEvent::CommunitiesError(err) => {
                self.communities_error = Some(err.clone());
                self.notice_banner = Some(err);
            }
            WaEvent::CommunityLinkedStatsLoaded {
                community_jid,
                subgroup_counts,
                total_unique_members,
            } => {
                self.community_linked_stats
                    .insert(community_jid, (subgroup_counts, total_unique_members));
            }
            WaEvent::MessageLabelSynced {
                chat_jid: _,
                message_id,
                label_id,
                attached,
            } => {
                let _ = self
                    .store
                    .toggle_message_label(&message_id, &label_id, attached);
                let set = self.message_labels.entry(message_id).or_default();
                if attached {
                    set.insert(label_id);
                } else {
                    set.remove(&label_id);
                }
            }
            WaEvent::FavoriteStickerSynced {
                filehash,
                is_favorite,
            } => {
                self.sticker_overrides.insert(filehash.clone(), is_favorite);
                if is_favorite {
                    self.favorite_sticker_hashes.insert(filehash.clone());
                } else {
                    self.favorite_sticker_hashes.remove(&filehash);
                }
                let _ = self
                    .store
                    .set_synced_sticker_favorite(&filehash, is_favorite);
                if let Some(s) = self
                    .synced_stickers
                    .iter_mut()
                    .find(|s| s.filehash == filehash)
                {
                    s.is_favorite = is_favorite;
                }
            }
            WaEvent::SyncedStickerReady {
                filehash,
                local_path,
                is_favorite,
            } => {
                let is_favorite = self.sticker_overrides.get(&filehash).copied()
                    .unwrap_or(is_favorite || self.favorite_sticker_hashes.contains(&filehash));
                let item = SyncedStickerItem {
                    filehash: filehash.clone(),
                    local_path: local_path.clone(),
                    is_favorite,
                    updated_at: self.synced_stickers.iter().find(|s| s.filehash == filehash)
                        .map_or(0, |s| s.updated_at),
                };
                let _ = self.store.upsert_synced_sticker(&item);
                if is_favorite {
                    self.favorite_sticker_hashes.insert(filehash.clone());
                }
                if let Some(existing) = self
                    .synced_stickers
                    .iter_mut()
                    .find(|s| s.filehash == filehash)
                {
                    existing.local_path = local_path.clone();
                    existing.is_favorite = is_favorite;
                } else {
                    self.synced_stickers.insert(0, item);
                }
                self.image_queue.failed.remove(&local_path);
                self.anim_cache.forget(&local_path);
                self.refresh_stickers(cx);
            }
            WaEvent::RecentStickerRemovedSynced { filehash } => {
                if self.favorite_sticker_hashes.contains(&filehash) {
                    return;
                }
                let _ = self.store.delete_synced_sticker(&filehash);
                self.synced_stickers.retain(|s| s.filehash != filehash);
            }
            WaEvent::MessageDeletedForMeSynced {
                chat_jid,
                message_id,
            } => {
                if self.settings.anti_revoke_enabled {
                    if let Some(orig) = self
                        .messages
                        .iter()
                        .find(|m| m.id == message_id && m.chat_jid == chat_jid)
                        .cloned()
                    {
                        let entry = RevokedArchiveEntry {
                            msg_id: orig.id.as_str().to_string(),
                            chat_jid: chat_jid.as_str().to_string(),
                            sender: orig.sender,
                            original_body: orig.body.clone(),
                            media_path: orig
                                .media
                                .as_ref()
                                .and_then(|a| a.local_path.as_ref())
                                .map(|p| p.to_string_lossy().to_string()),
                            original_ts: orig.ts,
                            revoked_at: now_unix_secs(),
                        };
                        let _ = self.store.archive_revoked_message(&entry);
                        self.revoked_originals
                            .insert(entry.msg_id.clone(), entry.original_body.clone());
                        self.revoked_archive.insert(0, entry);
                    }
                } else {
                    let _ = self.store.delete_message_local(&message_id);
                    if self.selected_jid.as_ref() == Some(&chat_jid) {
                        self.messages.retain(|m| m.id != message_id);
                        self.message_list_state.reset(self.messages.len());
                    }
                    if self.other.selected_jid.as_ref() == Some(&chat_jid) {
                        self.other.messages.retain(|m| m.id != message_id);
                        self.other
                            .message_list_state
                            .reset(self.other.messages.len());
                    }
                    self.gallery.retain(|m| m.id != message_id);
                    self.reload_reads(&chat_jid, false);
                    self.refresh_row(&chat_jid);
                    self.refresh_tray_unread();
                }
            }
            WaEvent::UserStatusMutedSynced { user_jid, muted } => {
                let key = self.avatar_key(&user_jid);
                if muted {
                    self.muted_status_jids.insert(key);
                } else {
                    self.muted_status_jids.remove(&key);
                }
                if let Ok(raw) = serde_json::to_string(&self.muted_status_jids) {
                    let _ = self.store.save_setting("muted_status_jids", &raw);
                }
            }
            WaEvent::ContactRemovedSynced { jid } => {
                let _ = self.store.remove_contact_alias(&jid);
                self.refresh_contacts();
            }
            WaEvent::ContactNumberChangedSynced { old_jid, new_jid } => {
                let old_lbl = self.resolve_contact_label(&old_jid);
                let new_lbl = self.resolve_contact_label(&new_jid);
                self.notice_banner = Some(format!(
                    "{old_lbl} changed their phone number to {new_lbl}."
                ));
                let sys_msg = MessageRow {
                    id: MessageId::new(format!("numchg_{}", now_unix_secs_ms())),
                    chat_jid: Jid::new(old_jid.clone()),
                    sender: "System".to_string(),
                    direction: MessageDirection::Incoming,
                    body: format!("{old_lbl} changed their phone number to {new_lbl}."),
                    ts: now_unix_secs(),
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
                let _ = self.store.insert_message(&sys_msg, false);
            }
            WaEvent::DefaultTimerResult(result) => {
                self.pending_default_timer = None;
                self.notice_banner = Some(match result {
                    Ok(timer) => {
                        self.settings.disappearing_timer = timer;
                        match self
                            .store
                            .save_setting("disappearing_timer", timer.as_str())
                        {
                            Ok(_) => format!("Default message timer: {}.", timer.label()),
                            Err(err) => {
                                format!("Timer changed, but could not save it locally: {err}")
                            }
                        }
                    }
                    Err(err) => format!("Could not change the default message timer: {err}"),
                });
            }
            WaEvent::ChatSettingChanged {
                chat_jid,
                setting,
                author,
                ts,
                event_id,
                local,
            } => {
                if local {
                    self.finish_pending_setting(&chat_jid, setting.key());
                }
                let mine = local
                    || author
                        .as_deref()
                        .is_some_and(|a| a == "You" || self.is_own_jid(a));
                let actor = if mine {
                    "You"
                } else if chat_jid.as_str().ends_with("@g.us") {
                    "A member"
                } else {
                    "Your contact"
                };
                let ts = if ts > 0 { ts } else { now_unix_secs() };
                self.apply_chat_setting(chat_jid, setting, actor, ts, &event_id, cx);
            }
            WaEvent::ChatSettingFailed {
                chat_jid,
                key,
                reason,
            } => {
                self.pending_settings.remove(&(chat_jid, key));
                self.notice_banner = Some(format!(
                    "Could not update {}: {reason}",
                    key.replace('_', " ")
                ));
            }
            WaEvent::ChannelLiveUpdateSynced {
                channel_jid,
                updates,
            } => {
                if self.selected_channel_jid.as_deref() == Some(channel_jid.as_str()) {
                    for (sid, rx) in updates {
                        if let Some(p) = self
                            .active_channel_posts
                            .iter_mut()
                            .find(|p| p.server_id == sid)
                        {
                            p.reactions = rx;
                        }
                    }
                }
            }
            WaEvent::BusinessStatusSynced { jid, verified_name } => {
                if let Some(vname) = verified_name.filter(|s| !s.trim().is_empty()) {
                    let user = formatting::strip_jid_user(&jid);
                    let _ = self.store.upsert_contact_alias(&jid, user, &vname);
                    self.refresh_contacts();
                }
            }
            WaEvent::AccountAlert { kind, detail } => {
                self.account_alert = Some((kind.clone(), detail.clone()));
                self.notice_banner = Some(format!("[{kind}] {detail}"));
            }
            WaEvent::DynamicAiModesLoaded(modes) => {
                self.ai_modes = modes;
            }
            WaEvent::Notice(msg) | WaEvent::Error(msg) => {
                self.notice_banner = Some(msg);
            }
        }
        cx.notify();
    }

    fn render_left_rail(&self, pal: Palette, cx: &mut Context<Self>) -> AnyElement {
        let total_unread_chats = self.sidebar_rows.as_ref().map_or_else(
            || self.chats.iter().filter(|c| !c.archived && c.unread > 0).count(), |rows| rows.unread);
        let mut top = div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(6.0))
            .pt(px(12.0));

        let primary_items: &[(SidebarTab, &str, &str, &str, usize)] = &[
            (
                SidebarTab::Chats,
                "icons/chats.svg",
                "icons/chats_filled.svg",
                "Chats",
                total_unread_chats,
            ),
            (
                SidebarTab::Calls,
                "icons/calls.svg",
                "icons/calls_filled.svg",
                "Calls",
                0,
            ),
            (
                SidebarTab::Status,
                "icons/status.svg",
                "icons/status.svg",
                "Status",
                0,
            ),
            (
                SidebarTab::Channels,
                "icons/channels.svg",
                "icons/channels.svg",
                "Channels",
                0,
            ),
            (
                SidebarTab::Communities,
                "icons/communities.svg",
                "icons/communities.svg",
                "Communities",
                0,
            ),
            (
                SidebarTab::MetaAi,
                "icons/meta_ai.svg",
                "icons/meta_ai.svg",
                "Meta AI",
                0,
            ),
        ];

        let secondary_items: &[(SidebarTab, &str, &str, &str)] = &[
            (
                SidebarTab::BusinessTools,
                "icons/business.svg",
                "icons/business_filled.svg",
                "Business Tools",
            ),
            (
                SidebarTab::Advertise,
                "icons/advertise.svg",
                "icons/advertise.svg",
                "Advertise",
            ),
            (
                SidebarTab::Broadcast,
                "icons/broadcast.svg",
                "icons/broadcast.svg",
                "Broadcast",
            ),
            (
                SidebarTab::Starred,
                "icons/starred.svg",
                "icons/starred.svg",
                "Starred",
            ),
        ];

        for &(tab, outline_icon, filled_icon, label, badge) in primary_items {
            let active = self.active_tab == tab;
            let icon_color = if tab == SidebarTab::MetaAi {
                gpui::rgb(0x3D9EFA)
            } else if active {
                pal.accent
            } else {
                pal.text_muted
            };
            top = top.child(
                div()
                    .id(SharedString::from(format!("rail_{label}")))
                    .relative()
                    .w(px(40.0))
                    .h(px(40.0))
                    .rounded_full()
                    .bg(if active { pal.bg_hover } else { pal.bg_rail })
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(|s| s.bg(pal.bg_hover))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.active_tab == SidebarTab::Status && tab != SidebarTab::Status {
                            this.close_status(cx);
                        }
                        this.active_tab = tab;
                        this.show_privacy_blur_popover = false;
                        this.show_account_switcher = false;
                        this.show_chat_menu = false;
                        this.show_header_menu = false;
                        if this.link_status == LinkStatus::Connected {
                            match tab {
                                SidebarTab::Chats => this.resume_visible_chats(cx),
                                SidebarTab::Channels => {
                                    this.send_cmd(WaCommand::FetchChannels);
                                }
                                SidebarTab::Communities => {
                                    this.send_cmd(WaCommand::FetchCommunities);
                                }
                                SidebarTab::Status => {
                                    this.expire_statuses(cx);
                                }
                                _ => {}
                            }
                        }
                        cx.notify();
                    }))
                    .child(
                        svg()
                            .path(if active { filled_icon } else { outline_icon })
                            .size(px(20.0))
                            .text_color(icon_color),
                    )
                    .when(tab == SidebarTab::Status && self.status_updates.iter().any(|st|
                        !self.viewed_status_ids.contains(&st.id) && !self.status_muted(&st.sender_jid)
                            && !self.is_own_jid(&st.sender_jid)), |d| {
                        d.child(div().absolute().top(px(6.)).right(px(7.)).size(px(9.))
                            .rounded_full().bg(pal.accent).border_1().border_color(pal.bg_rail))
                    })
                    .when(badge > 0, |d| {
                        let txt = if badge > 99 {
                            "99+".to_string()
                        } else {
                            badge.to_string()
                        };
                        d.child(
                            div()
                                .absolute()
                                .top(px(2.0))
                                .right(px(2.0))
                                .min_w(px(17.0))
                                .h(px(17.0))
                                .px(px(4.0))
                                .rounded_full()
                                .bg(pal.accent)
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(px(10.0))
                                .font_weight(gpui::FontWeight::BOLD)
                                .text_color(pal.on_accent)
                                .child(txt),
                        )
                    }),
            );
        }

        top = top.child(
            div()
                .w(px(28.0))
                .h(px(1.0))
                .my(px(2.0))
                .bg(pal.border_hairline),
        );

        for &(tab, outline_icon, filled_icon, label) in secondary_items {
            if !self.account_kind.is_business()
                && matches!(tab, SidebarTab::BusinessTools | SidebarTab::Advertise)
            {
                continue;
            }
            let active = self.active_tab == tab;
            top = top.child(
                div()
                    .id(SharedString::from(format!("rail_{label}")))
                    .w(px(40.0))
                    .h(px(40.0))
                    .rounded_full()
                    .bg(if active { pal.bg_hover } else { pal.bg_rail })
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(|s| s.bg(pal.bg_hover))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.active_tab == SidebarTab::Status && tab != SidebarTab::Status {
                            this.close_status(cx);
                        }
                        this.active_tab = tab;
                        this.show_privacy_blur_popover = false;
                        this.show_account_switcher = false;
                        if tab == SidebarTab::Starred {
                            match this.store.list_starred_messages() {
                                Ok(rows) => this.starred_messages = rows,
                                Err(e) => {
                                    this.notice_banner =
                                        Some(format!("Could not load starred messages: {e}"))
                                }
                            }
                        }
                        cx.notify();
                    }))
                    .child(
                        svg()
                            .path(if active { filled_icon } else { outline_icon })
                            .size(px(20.0))
                            .text_color(if active { pal.accent } else { pal.text_muted }),
                    ),
            );
        }

        let my_initial = self
            .own_push_name
            .chars()
            .find(|c| c.is_alphanumeric())
            .map(|c| c.to_ascii_uppercase().to_string())
            .unwrap_or_else(|| {
                if self.account_kind.is_business() {
                    "WB".into()
                } else {
                    "ME".into()
                }
            });
        let own_av = self
            .own_jid
            .as_deref()
            .and_then(|j| self.lookup_avatar(j))
            .or_else(|| self.lookup_avatar("me"));
        let profile_active = self.active_tab == SidebarTab::Profile || self.show_account_switcher;
        let multi_acc_count = self.account_registry.accounts.len();

        let bottom = div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(8.0))
            .pb(px(14.0))
            .child(
                div()
                    .id("rail_power_lab")
                    .w(px(40.0))
                    .h(px(40.0))
                    .rounded_full()
                    .bg(if self.active_tab == SidebarTab::PowerFeatures {
                        pal.accent_dim
                    } else {
                        pal.bg_rail
                    })
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(|s| s.bg(pal.bg_hover))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.active_tab = SidebarTab::PowerFeatures;
                        this.show_privacy_blur_popover = false;
                        this.show_account_switcher = false;
                        this.revoked_archive = this.store.list_revoked_archive(100);
                        this.refresh_unified_inbox(cx);
                    }))
                    .child(svg().path("icons/power_lab.svg").size(px(19.5)).text_color(
                        if self.active_tab == SidebarTab::PowerFeatures {
                            pal.accent
                        } else {
                            pal.text_muted
                        },
                    )),
            )
            .child(
                div()
                    .id("rail_blur")
                    .w(px(40.0))
                    .h(px(40.0))
                    .rounded_full()
                    .bg(
                        if self.privacy_blur.enabled || self.show_privacy_blur_popover {
                            pal.accent_dim
                        } else {
                            pal.bg_rail
                        },
                    )
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(|s| s.bg(pal.bg_hover))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.show_privacy_blur_popover = !this.show_privacy_blur_popover;
                        this.show_account_switcher = false;
                        cx.notify();
                    }))
                    .child(
                        svg()
                            .path(if self.privacy_blur.enabled {
                                "icons/eye_off.svg"
                            } else {
                                "icons/eye.svg"
                            })
                            .size(px(19.5))
                            .text_color(
                                if self.privacy_blur.enabled || self.show_privacy_blur_popover {
                                    pal.accent
                                } else {
                                    pal.text_muted
                                },
                            ),
                    ),
            )
            .child(
                div()
                    .id("rail_settings")
                    .w(px(40.0))
                    .h(px(40.0))
                    .rounded_full()
                    .bg(if self.active_tab == SidebarTab::Settings {
                        pal.bg_hover
                    } else {
                        pal.bg_rail
                    })
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(|s| s.bg(pal.bg_hover))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.active_tab = SidebarTab::Settings;
                        this.show_privacy_blur_popover = false;
                        this.show_account_switcher = false;
                        cx.notify();
                    }))
                    .child(
                        svg()
                            .path(if self.active_tab == SidebarTab::Settings {
                                "icons/settings_filled.svg"
                            } else {
                                "icons/settings.svg"
                            })
                            .size(px(20.0))
                            .text_color(if self.active_tab == SidebarTab::Settings {
                                pal.accent
                            } else {
                                pal.text_muted
                            }),
                    ),
            )
            .child(
                div()
                    .id("rail_profile")
                    .relative()
                    .w(px(36.0))
                    .h(px(36.0))
                    .rounded_full()
                    .border_2()
                    .border_color(if profile_active {
                        pal.accent
                    } else {
                        pal.border_hairline
                    })
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.show_privacy_blur_popover = false;
                        if this.active_tab == SidebarTab::Profile {
                            this.show_account_switcher = !this.show_account_switcher;
                        } else {
                            this.active_tab = SidebarTab::Profile;
                            this.show_account_switcher = false;
                        }
                        cx.notify();
                    }))
                    .on_mouse_down(
                        gpui::MouseButton::Right,
                        cx.listener(|this, _, _, cx| {
                            this.show_account_switcher = !this.show_account_switcher;
                            this.show_privacy_blur_popover = false;
                            cx.notify();
                        }),
                    )
                    .child(if let Some(h) = own_av {
                        img(h)
                            .w(px(32.0))
                            .h(px(32.0))
                            .rounded_full()
                            .object_fit(ObjectFit::Cover)
                            .into_any_element()
                    } else {
                        div()
                            .w(px(32.0))
                            .h(px(32.0))
                            .rounded_full()
                            .bg(pal.bg_hover)
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(12.0))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(pal.text_primary)
                            .child(my_initial)
                            .into_any_element()
                    })
                    .when(multi_acc_count > 1, |d| {
                        d.child(
                            div()
                                .absolute()
                                .bottom(px(-2.0))
                                .right(px(-2.0))
                                .w(px(15.0))
                                .h(px(15.0))
                                .rounded_full()
                                .bg(pal.accent)
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(px(9.0))
                                .font_weight(gpui::FontWeight::BOLD)
                                .text_color(pal.on_accent)
                                .child(multi_acc_count.to_string()),
                        )
                    }),
            );

        div()
            .flex()
            .flex_col()
            .justify_between()
            .w(px(RAIL))
            .flex_shrink_0()
            .h_full()
            .bg(pal.bg_rail)
            .border_r_1()
            .border_color(pal.border_hairline)
            .child(
                div()
                    .id("rail_scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(top),
            )
            .child(bottom.flex_shrink_0())
            .into_any_element()
    }

    /// 2-Column Profile pane matching GitHub `view_profile_sidebar` + account switcher trigger.
    fn render_profile_split_view(&mut self, pal: Palette, cx: &mut Context<Self>) -> AnyElement {
        let my_initial = self
            .own_push_name
            .chars()
            .find(|c| c.is_alphanumeric())
            .map(|c| c.to_ascii_uppercase().to_string())
            .unwrap_or_else(|| {
                if self.account_kind.is_business() {
                    "WB".into()
                } else {
                    "ME".into()
                }
            });
        let own_av = self
            .own_jid
            .as_deref()
            .and_then(|j| self.lookup_avatar(j))
            .or_else(|| self.lookup_avatar("me"));
        let phone_fmt = self
            .own_jid
            .as_deref()
            .map(formatting::format_jid_human)
            .unwrap_or_else(|| "Not connected".to_string());
        let active_label = self.account_registry.active().label.clone();

        let left = div()
            .id("profile_sidebar_scroll")
            .flex()
            .flex_col()
            .w(px(380.0))
            .h_full()
            .bg(pal.bg_list)
            .border_r_1()
            .border_color(pal.border_hairline)
            .overflow_y_scroll()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(18.0))
                    .py(px(16.0))
                    .child(
                        div()
                            .text_size(px(21.0))
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(pal.text_primary)
                            .child("Profile"),
                    )
                    .child(
                        div()
                            .id("prof_open_switcher")
                            .px(px(10.0))
                            .py(px(5.0))
                            .rounded(px(8.0))
                            .bg(pal.bg_chrome)
                            .border_1()
                            .border_color(pal.border_hairline)
                            .text_size(px(12.0))
                            .text_color(pal.accent)
                            .cursor_pointer()
                            .hover(|s| s.bg(pal.bg_hover))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.show_account_switcher = !this.show_account_switcher;
                                cx.notify();
                            }))
                            .child(format!("Switch ({active_label})")),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(10.0))
                    .py(px(14.0))
                    .child(if let Some(h) = own_av {
                        img(h)
                            .w(px(120.0))
                            .h(px(120.0))
                            .rounded_full()
                            .object_fit(ObjectFit::Cover)
                            .into_any_element()
                    } else {
                        div()
                            .w(px(120.0))
                            .h(px(120.0))
                            .rounded_full()
                            .bg(pal.bg_hover)
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(40.0))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(pal.text_secondary)
                            .child(my_initial)
                            .into_any_element()
                    })
                    .child(
                        div()
                            .id("prof_change_photo")
                            .px(px(12.0))
                            .py(px(5.0))
                            .rounded(px(8.0))
                            .cursor_pointer()
                            .hover(|s| s.bg(pal.bg_hover))
                            .text_size(px(12.5))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(pal.accent)
                            .on_click(cx.listener(|this, _, _, _| {
                                if let Some(path) = rfd::FileDialog::new()
                                    .add_filter("Images", &["png", "jpg", "jpeg", "webp"])
                                    .pick_file()
                                    && let Ok(img_dyn) = ::image::open(&path)
                                    && let Ok(jpeg) = crate::media_cache::encode_jpeg_with_quality(
                                        &img_dyn, 640, 88,
                                    )
                                {
                                    this.send_cmd(WaCommand::UpdateOwnProfile {
                                        push_name: None,
                                        about: None,
                                        avatar_jpeg: Some(jpeg),
                                    });
                                }
                            }))
                            .child("Change photo"),
                    ),
            )
            .child(div().h(px(10.0)).w_full().bg(pal.bg_gutter))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .px(px(18.0))
                    .py(px(14.0))
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(pal.accent)
                            .child("Your name"),
                    )
                    .child(
                        div()
                            .px(px(10.0))
                            .py(px(7.0))
                            .rounded(px(8.0))
                            .bg(pal.bg_chrome)
                            .border_1()
                            .border_color(pal.border_hairline)
                            .child(self.profile_name_input.clone()),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .px(px(18.0))
                    .py(px(10.0))
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(pal.accent)
                            .child("About"),
                    )
                    .child(
                        div()
                            .px(px(10.0))
                            .py(px(7.0))
                            .rounded(px(8.0))
                            .bg(pal.bg_chrome)
                            .border_1()
                            .border_color(pal.border_hairline)
                            .child(self.profile_about_input.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .text_size(px(11.5))
                                    .text_color(pal.text_muted)
                                    .child("Timed:"),
                            )
                            .children(
                                [
                                    ("24h", Some(86_400u64)),
                                    ("3d", Some(259_200)),
                                    ("7d", Some(604_800)),
                                    ("Always", None),
                                ]
                                .into_iter()
                                .map(|(lbl, exp)| {
                                    div()
                                        .id(SharedString::from(format!("prof_t_{lbl}")))
                                        .px(px(8.0))
                                        .py(px(3.0))
                                        .rounded(px(6.0))
                                        .bg(pal.bg_chrome)
                                        .border_1()
                                        .border_color(pal.border_hairline)
                                        .text_size(px(11.0))
                                        .text_color(if exp.is_some() {
                                            pal.accent
                                        } else {
                                            pal.text_muted
                                        })
                                        .cursor_pointer()
                                        .hover(|s| s.bg(pal.bg_hover))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            let txt = this
                                                .profile_about_input
                                                .read(cx)
                                                .value()
                                                .trim()
                                                .to_string();
                                            if !txt.is_empty() {
                                                this.send_cmd(WaCommand::SetTimedAbout {
                                                    text: txt,
                                                    emoji: None,
                                                    expiry_secs: exp,
                                                });
                                            }
                                        }))
                                        .child(lbl)
                                }),
                            ),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .px(px(18.0))
                    .py(px(12.0))
                    .child(
                        div()
                            .id("prof_save_btn")
                            .flex_1()
                            .py(px(9.0))
                            .rounded(px(8.0))
                            .bg(pal.accent)
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(13.0))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(pal.on_accent)
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                let name =
                                    this.profile_name_input.read(cx).value().trim().to_string();
                                let about =
                                    this.profile_about_input.read(cx).value().trim().to_string();
                                this.send_cmd(WaCommand::UpdateOwnProfile {
                                    push_name: (!name.is_empty()).then_some(name),
                                    about: (!about.is_empty()).then_some(about),
                                    avatar_jpeg: None,
                                });
                            }))
                            .child("Save profile"),
                    )
                    .child(
                        div()
                            .id("prof_rm_photo_btn")
                            .px(px(12.0))
                            .py(px(9.0))
                            .rounded(px(8.0))
                            .bg(pal.bg_chrome)
                            .border_1()
                            .border_color(pal.border_hairline)
                            .text_size(px(12.0))
                            .text_color(pal.danger)
                            .cursor_pointer()
                            .hover(|s| s.bg(pal.bg_hover))
                            .on_click(cx.listener(|this, _, _, _| {
                                this.send_cmd(WaCommand::RemoveOwnProfilePicture);
                            }))
                            .child("Remove photo"),
                    ),
            )
            .child(div().h(px(10.0)).w_full().bg(pal.bg_gutter))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .px(px(18.0))
                    .py(px(14.0))
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(pal.accent)
                            .child("Phone"),
                    )
                    .child(
                        div()
                            .text_size(px(14.0))
                            .text_color(pal.text_primary)
                            .child(phone_fmt),
                    )
                    .when_some(self.own_username.as_ref(), |d, u| {
                        d.child(
                            div()
                                .pt(px(8.0))
                                .text_size(px(12.0))
                                .text_color(pal.accent)
                                .child("Username"),
                        )
                        .child(
                            div()
                                .text_size(px(14.0))
                                .text_color(pal.text_primary)
                                .child(format!("@{u}")),
                        )
                    }),
            );

        div()
            .flex()
            .flex_row()
            .flex_1()
            .h_full()
            .child(left)
            .child(self.render_conversation_pane(self.focused_side(), 600., pal, cx))
            .into_any_element()
    }

    fn render_conversation_pane(
        &self,
        side: PaneId,
        width: f32,
        pal: Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let view = self.pane_view(side);
        let Some(active_jid) = view.selected_jid.clone() else {
            return div()
                .w(px(width))
                .min_w_0()
                .h_full()
                .bg(pal.bg_chrome)
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(14.0))
                .p(px(24.0))
                .child(
                    svg()
                        .path("icons/laptop.svg")
                        .size(px(68.0))
                        .text_color(pal.text_muted),
                )
                .child(
                    div()
                        .text_size(px(27.0))
                        .text_color(pal.text_primary)
                        .child("RustWisp"),
                )
                .child(
                    div()
                        .text_size(px(14.0))
                        .text_color(pal.text_muted)
                        .child("Select a chat to see your messages."),
                )
                .child(
                    div()
                        .id("empty_new_chat")
                        .mt(px(8.0))
                        .px(px(20.0))
                        .py(px(10.0))
                        .rounded_full()
                        .bg(pal.accent)
                        .text_color(pal.on_accent)
                        .text_size(px(14.0))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .cursor_pointer()
                        .on_click(cx.listener(|this, _, window, cx| this.open_directory(window, cx)))
                        .child("Start a new chat"),
                )
                .into_any_element();
        };

        let is_group = active_jid.as_str().ends_with("@g.us");
        let chat_title = self
            .chats
            .iter()
            .find(|c| c.jid.as_str() == active_jid.as_str())
            .map(|c| self.resolve_chat_title(c))
            .unwrap_or_else(|| self.resolve_contact_label(active_jid.as_str()));
        let avatar = self.lookup_avatar(active_jid.as_str());
        let blurred_avatar = self.lookup_blurred_avatar(active_jid.as_str());
        let hdr_revealed = self.privacy_blur.unblur_on_hover && view.hovered_header;
        let hover_jid = active_jid.clone();
        let hdr_blur_av =
            self.privacy_blur.enabled && self.privacy_blur.blur_profile_pics && !hdr_revealed;
        let hdr_blur_name =
            self.privacy_blur.enabled && self.privacy_blur.blur_contacts && !hdr_revealed;
        let hdr_sigma = self.privacy_blur.strength.sigma_px();
        let jid_str = active_jid.as_str().to_string();
        let jid_v = jid_str.clone();
        let jid_a = jid_str.clone();
        let t_v = chat_title.clone();
        let t_a = chat_title.clone();
        let activity = self.activity_label(active_jid.as_str());
        let peer_is_typing = activity.is_some();
        let hdr_subtitle_text = {
            if let Some(label) = activity {
                label
            } else if let Some(p) = self.presence_by_jid.get(active_jid.as_str()) {
                if !is_group && p.online {
                    "online".to_string()
                } else if !is_group
                    && let Some(ls) = p.last_seen
                    && ls > 0
                {
                    formatting::format_last_seen(ls)
                } else if is_group {
                    if let Some(gi) = view
                        .active_group_info
                        .as_ref()
                        .filter(|g| g.jid == active_jid.as_str())
                    {
                        if gi.is_announcement() {
                            "Announcements".to_string()
                        } else {
                            let names: Vec<String> = gi
                                .participants
                                .iter()
                                .take(6)
                                .map(|p| {
                                    if self.is_own_jid(&p.jid) {
                                        "You".to_string()
                                    } else {
                                        self.resolve_contact_label(&p.jid)
                                    }
                                })
                                .collect();
                            let extra = gi.participants.len().saturating_sub(names.len());
                            if names.is_empty() {
                                format!("{} participants", gi.participants.len())
                            } else if extra > 0 {
                                format!("{}, +{extra} more", names.join(", "))
                            } else {
                                names.join(", ")
                            }
                        }
                    } else {
                        "Click for group info".to_string()
                    }
                } else {
                    "Click for contact info".to_string()
                }
            } else if is_group {
                if let Some(gi) = view
                    .active_group_info
                    .as_ref()
                    .filter(|g| g.jid == active_jid.as_str())
                {
                    if gi.is_announcement() {
                        "Announcements".to_string()
                    } else {
                        let names: Vec<String> = gi
                            .participants
                            .iter()
                            .take(6)
                            .map(|p| {
                                if self.is_own_jid(&p.jid) {
                                    "You".to_string()
                                } else {
                                    self.resolve_contact_label(&p.jid)
                                }
                            })
                            .collect();
                        let extra = gi.participants.len().saturating_sub(names.len());
                        if names.is_empty() {
                            format!("{} participants", gi.participants.len())
                        } else if extra > 0 {
                            format!("{}, +{extra} more", names.join(", "))
                        } else {
                            names.join(", ")
                        }
                    }
                } else {
                    "Click for group info".to_string()
                }
            } else {
                "Click for contact info".to_string()
            }
        };

        // Header
        let header = div()
            .flex_shrink_0()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .h(px(60.0))
            .px(px(16.0))
            .bg(pal.bg_chrome)
            .border_b_1()
            .border_color(pal.border_hairline)
            .child(
                div()
                    .id("conv_hdr_info")
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap(px(12.0))
                    .cursor_pointer()
                    .on_hover(cx.listener(move |this, &hovered, _, cx| {
                        let flag = if this.selected_jid.as_ref() == Some(&hover_jid) {
                            &mut this.hovered_header
                        } else if this.other.selected_jid.as_ref() == Some(&hover_jid) {
                            &mut this.other.hovered_header
                        } else {
                            return;
                        };
                        if *flag != hovered {
                            *flag = hovered;
                            if this.privacy_blur.enabled && this.privacy_blur.unblur_on_hover {
                                cx.notify();
                            }
                        }
                    }))
                    .on_click(chat_listener(cx, &active_jid, |this, _, _, cx| {
                        this.inspected_contact_jid = None;
                        this.right_drawer = if this.right_drawer == RightDrawerMode::ContactInfo {
                            RightDrawerMode::Closed
                        } else {
                            RightDrawerMode::ContactInfo
                        };
                        cx.notify();
                    }))
                    .child(if hdr_blur_av {
                        if let Some(bh) = blurred_avatar {
                            img(bh)
                                .w(px(40.0))
                                .h(px(40.0))
                                .flex_shrink_0()
                                .rounded_full()
                                .object_fit(ObjectFit::Cover)
                                .into_any_element()
                        } else {
                            canvas_fx::blurred_initial_avatar(
                                pal.bg_hover,
                                pal.text_secondary,
                                40.0,
                            )
                        }
                    } else if let Some(h) = avatar {
                        img(h)
                            .w(px(40.0))
                            .h(px(40.0))
                            .flex_shrink_0()
                            .rounded_full()
                            .object_fit(ObjectFit::Cover)
                            .into_any_element()
                    } else {
                        div()
                            .w(px(40.0))
                            .h(px(40.0))
                            .flex_shrink_0()
                            .rounded_full()
                            .bg(pal.bg_hover)
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(pal.text_secondary)
                            .child(
                                chat_title
                                    .chars()
                                    .next()
                                    .unwrap_or('#')
                                    .to_ascii_uppercase()
                                    .to_string(),
                            )
                            .into_any_element()
                    })
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .child(if hdr_blur_name {
                                canvas_fx::gaussian_blurred_line(
                                    &chat_title,
                                    pal.text_primary,
                                    15.0,
                                    hdr_sigma,
                                )
                            } else {
                                div()
                                    .text_size(px(15.5))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(pal.text_primary)
                                    .truncate()
                                    .child(chat_title)
                                    .into_any_element()
                            })
                            .child(if hdr_blur_name {
                                canvas_fx::gaussian_blurred_line(
                                    &hdr_subtitle_text,
                                    pal.text_muted,
                                    11.5,
                                    hdr_sigma,
                                )
                            } else {
                                div()
                                    .text_size(px(12.0))
                                    .truncate()
                                    .text_color(
                                        if peer_is_typing {
                                            pal.accent
                                        } else {
                                            pal.text_muted
                                        },
                                    )
                                    .child(hdr_subtitle_text)
                                    .into_any_element()
                            }),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        div()
                            .id("hdr_video_call")
                            .p(px(8.0))
                            .rounded_full()
                            .cursor_pointer()
                            .hover(|s| s.bg(pal.bg_hover))
                            .on_click(chat_listener(cx, &active_jid, move |this, _, _, cx| {
                                this.start_call(&jid_v, &t_v, true, is_group, cx);
                            }))
                            .child(
                                svg()
                                    .path("icons/video.svg")
                                    .size(px(19.0))
                                    .text_color(pal.text_secondary),
                            ),
                    )
                    .child(
                        div()
                            .id("hdr_voice_call")
                            .p(px(8.0))
                            .rounded_full()
                            .cursor_pointer()
                            .hover(|s| s.bg(pal.bg_hover))
                            .on_click(chat_listener(cx, &active_jid, move |this, _, _, cx| {
                                this.start_call(&jid_a, &t_a, false, is_group, cx);
                            }))
                            .child(
                                svg()
                                    .path("icons/calls.svg")
                                    .size(px(18.0))
                                    .text_color(pal.text_secondary),
                            ),
                    )
                    .child(
                        div()
                            .id("hdr_search")
                            .p(px(8.0))
                            .rounded_full()
                            .cursor_pointer()
                            .hover(|s| s.bg(pal.bg_hover))
                            .on_click(chat_listener(cx, &active_jid, |this, _, _, cx| {
                                this.right_drawer = RightDrawerMode::InChatSearch;
                                cx.notify();
                            }))
                            .child(
                                svg()
                                    .path("icons/search.svg")
                                    .size(px(18.0))
                                    .text_color(pal.text_secondary),
                            ),
                    )
                    .when(self.settings.split_pane_enabled, |d| {
                        let is_sp = self.other.selected_jid.is_some();
                        d.child(
                            div()
                                .id("hdr_split_pane")
                                .p(px(8.0))
                                .rounded_full()
                                .cursor_pointer()
                                .hover(|s| s.bg(pal.bg_hover))
                                .on_click(chat_listener(
                                    cx,
                                    &active_jid,
                                    move |this, _, window, cx| {
                                        if this.other.selected_jid.is_some() {
                                            this.close_split(cx);
                                            window.focus(
                                                &this.composer_input.read(cx).focus_handle(cx),
                                            );
                                        } else {
                                            this.picking_split = !this.picking_split;
                                            if this.picking_split {
                                                window.focus(
                                                    &this.search_input.read(cx).focus_handle(cx),
                                                );
                                            }
                                            cx.notify();
                                        }
                                    },
                                ))
                                .child(
                                    svg()
                                        .path(if is_sp {
                                            "icons/close.svg"
                                        } else {
                                            "icons/split_pane.svg"
                                        })
                                        .size(px(18.0))
                                        .text_color(if is_sp {
                                            pal.accent
                                        } else {
                                            pal.text_secondary
                                        }),
                                ),
                        )
                    })
                    .child(
                        div()
                            .id("hdr_more_menu")
                            .p(px(8.0))
                            .rounded_full()
                            .bg(
                                if side.is_focused(self.right_focused) && self.show_header_menu {
                                    pal.bg_hover
                                } else {
                                    pal.bg_chrome
                                },
                            )
                            .cursor_pointer()
                            .hover(|s| s.bg(pal.bg_hover))
                            .on_click(chat_listener(cx, &active_jid, |this, _, _, cx| {
                                this.show_header_menu = !this.show_header_menu;
                                this.show_chat_menu = false;
                                this.context_menu = None;
                                cx.notify();
                            }))
                            .child(svg().path("icons/more_vert.svg").size(px(18.0)).text_color(
                                if side.is_focused(self.right_focused) && self.show_header_menu {
                                    pal.accent
                                } else {
                                    pal.text_secondary
                                },
                            )),
                    ),
            );

        let entity = cx.entity();
        // GPUI may measure rows outside the viewport. Only prepainted rows are visible,
        // including on initial layout, window resize and programmatic scrolling.
        let painted = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let rows = painted.clone();
        let visible_rows = painted.clone();
        let check_reads = view.unread_divider_count > 0 && self.can_read(!side.is_focused(self.right_focused));
        let total = view.messages.len();
        let generation = view.read_generation;
        let session = self.session_epoch;
        let chat = active_jid.clone();
        let selection = super::message_view::SelectionGroup::default();
        let timeline = list(view.message_list_state.clone(), move |ix, window, cx| {
            entity.update(cx, |this, cx| {
                let pane = this.pane_view(side);
                if pane.selected_jid.as_ref() != Some(&chat) {
                    return div().into_any_element();
                }
                let Some(m) = pane.messages.get(ix) else {
                    return div().into_any_element();
                };
                let prev = ix.checked_sub(1).and_then(|p| pane.messages.get(p));
                let date = prev.is_none_or(|p| {
                    formatting::local_day_key(p.ts) != formatting::local_day_key(m.ts)
                });
                let first = date
                    || prev.is_none_or(|p| {
                        p.sender != m.sender
                            || p.direction != m.direction
                            || m.ts.abs_diff(p.ts) > 300
                    });
                let rows = rows.clone();
                let incoming = check_reads
                    && m.direction == MessageDirection::Incoming
                    && m.rich.setting_notice.is_none();
                let id = incoming.then(|| m.id.as_str().to_owned());
                render_message_row(
                    this,
                    &pane,
                    width,
                    m,
                    is_group,
                    first,
                    date,
                    false,
                    pal,
                    window,
                    cx,
                    selection.clone(),
                    move |readable, bottom| {
                        rows.borrow_mut().push((ix, if readable { id.clone() } else { None }, bottom));
                    },
                )
            })
        })
        .flex_1()
        .min_h_0()
        .w_full();

        let scroll_top = view.message_list_state.logical_scroll_top();
        let scrolled_up = view.above_bottom;
        let more_recent = view.more_recent;
        let previous_range = view.viewport.clone();
        let target = active_jid.clone();
        let weak = cx.weak_entity();
        let mut timeline_wrap = div()
            .on_children_prepainted(move |_, window, cx| {
                let items = std::mem::take(&mut *painted.borrow_mut());
                let Some((first, _, _)) = items.first() else { return };
                let Some((last, _, bottom)) = items.last() else { return };
                let range = *first..*last + 1;
                let above = more_recent || range.end < total || *bottom > 2.0;
                let extend = more_recent && range.end.saturating_add(5) >= total;
                // Use the rows actually painted, not the old range reported by
                // the native wheel handler. Drag, wheel and keyboard share it.
                let prepend = range.start <= 3
                    && previous_range.as_ref().is_none_or(|previous| previous.start > 3);
                let ids: Vec<_> = items.into_iter().filter_map(|(_, id, _)| id).collect();
                if !extend && previous_range.as_ref() == Some(&range) && above == scrolled_up && ids.is_empty() { return; }
                let target = target.clone();
                let weak = weak.clone();
                window.defer(cx, move |window, cx| {
                    let active = window.is_window_active();
                    let _ = weak.update(cx, |app, cx| {
                        let other = !side.is_focused(app.right_focused);
                        let pane = app.pane_view(side);
                        if app.session_epoch != session || pane.selected_jid.as_ref() != Some(&target)
                            || pane.read_generation != generation || pane.messages.len() != total { return; }
                        let changed = pane.viewport.as_ref() != Some(&range);
                        let moved = pane.above_bottom != above;
                        if other {
                            app.other.viewport = Some(range);
                            app.other.reads.above_bottom = above;
                        } else {
                            app.viewport = Some(range);
                            app.reads.above_bottom = above;
                        }
                        let read = active && app.mark_visible_read(other, &target, ids);
                        let prepended = prepend && app.prepend_older(other, &target);
                        let appended = extend && app.append_recent(other, &target);
                        if changed || prepended || appended {
                            app.hydrate_visible_chat_media_and_mentions(cx);
                        }
                        if moved || read || prepended || appended { cx.notify(); }
                    });
                });
            })
            .id(SharedString::from(format!("timeline-{active_jid}")))
            .relative()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_hidden()
            .on_mouse_down(
                gpui::MouseButton::Right,
                cx.listener(|this, ev: &gpui::MouseDownEvent, _, cx| {
                    if this.context_menu.is_none() {
                        this.context_menu = Some(ContextMenuState::ChatArea { pos: ev.position });
                        this.show_chat_menu = false;
                        this.show_header_menu = false;
                        cx.notify();
                    }
                }),
            );
        if self.settings.show_doodles {
            timeline_wrap = timeline_wrap.child(canvas_fx::doodle_wallpaper(pal));
        }
        if total == 0 {
            timeline_wrap = timeline_wrap.child(
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .px(px(14.))
                            .py(px(7.))
                            .rounded(px(10.))
                            .bg(pal.bg_chrome)
                            .text_size(px(13.))
                            .text_color(pal.text_secondary)
                            .child("No messages on this device yet."),
                    ),
            );
        } else {
            timeline_wrap = timeline_wrap.child(timeline).child(super::scrollbar::messages(
                view.message_list_state.clone(),
                move || visible_rows.borrow().len(),
                pal,
                self.settings.reduced_motion,
            ));
        }
        // Sticky floating Date Pill at top of viewport while scrolling
        if scrolled_up && let Some(top_msg) = view.messages.get(scroll_top.item_ix) {
            let sticky_label = formatting::format_date_divider(top_msg.ts);
            timeline_wrap = timeline_wrap.child(
                div()
                    .absolute()
                    .top(px(10.0))
                    .left_0()
                    .right_0()
                    .flex()
                    .justify_center()
                    .child(
                        div()
                            .px(px(12.0))
                            .py(px(4.0))
                            .rounded(px(8.0))
                            .bg(pal.bg_date_pill)
                            .border_1()
                            .border_color(pal.border_hairline)
                            .shadow_sm()
                            .text_size(px(11.5))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(pal.text_secondary)
                            .child(sticky_label),
                    ),
            );
        }
        if peer_is_typing && !scrolled_up {
            timeline_wrap = timeline_wrap.child(canvas_fx::typing_bubble_dots(
                pal,
                self.settings.reduced_motion || !self.window_active,
                cx,
            ));
        }
        if scrolled_up {
            let badge_n = view.unread_divider_count;
            let fab = div()
                .id("btn_scroll_to_bottom")
                .absolute()
                .right(px(18.0))
                .bottom(px(14.0))
                .flex()
                .items_center()
                .gap(px(4.0))
                .px(px(11.0))
                .py(px(8.0))
                .rounded_full()
                .bg(pal.bg_popover)
                .border_1()
                .border_color(pal.border_hairline)
                .shadow_md()
                .cursor_pointer()
                .hover(|s| s.bg(pal.bg_hover))
                .on_click(chat_listener(cx, &active_jid, |this, _, _, cx| {
                    this.scroll_to_bottom(cx);
                }))
                .when(badge_n > 0, |d| {
                    d.child(
                        div()
                            .px(px(6.0))
                            .py(px(1.0))
                            .rounded_full()
                            .bg(pal.accent)
                            .text_size(px(11.0))
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(pal.on_accent)
                            .child(badge_n.to_string()),
                    )
                })
                .child(svg().path("icons/chevron_down.svg").size(px(20.)).text_color(pal.text_secondary));
            timeline_wrap = timeline_wrap.child(fab);
        }

        // Smart Composer AI Suggestions bar (when fetched)
        let smart_bar: Option<AnyElement> = if !view.smart_replies.is_empty() {
            let mut srow = div()
                .flex()
                .flex_row()
                .flex_wrap()
                .gap(px(6.0))
                .px(px(16.0))
                .py(px(6.0))
                .bg(pal.bg_chrome);
            for (ix, s) in view.smart_replies.iter().enumerate() {
                let txt = s.text.clone();
                srow = srow.child(
                    div()
                        .id(SharedString::from(format!("smart_r_{ix}")))
                        .px(px(10.0))
                        .py(px(5.0))
                        .rounded(px(14.0))
                        .bg(pal.accent_dim)
                        .text_size(px(12.5))
                        .text_color(pal.accent)
                        .cursor_pointer()
                        .on_click(chat_listener(cx, &active_jid, move |this, _, _, cx| {
                            this.composer_input
                                .update(cx, |inp, cx| inp.set_value(txt.clone(), cx));
                            this.smart_replies.clear();
                            cx.notify();
                        }))
                        .child(s.text.clone()),
                );
            }
            Some(srow.into_any_element())
        } else {
            None
        };

        // Reply banner
        let reply_bar: Option<AnyElement> = view.reply_target.as_ref().map(|q| {
            let sender = self.resolve_contact_label(&q.sender);
            div()
                .flex()
                .items_center()
                .justify_between()
                .px(px(16.0))
                .py(px(8.0))
                .bg(pal.bg_chrome)
                .border_t_1()
                .border_color(pal.border_hairline)
                .child(
                    div()
                        .pl(px(10.0))
                        .border_l_4()
                        .border_color(pal.accent)
                        .child(
                            div()
                                .text_size(px(12.0))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(pal.accent)
                                .child(sender),
                        )
                        .child(
                            div()
                                .text_size(px(12.5))
                                .text_color(pal.text_muted)
                                .child(formatting::strip_mention_markers(&q.preview)),
                        ),
                )
                .child(
                    div()
                        .id("btn_cancel_reply")
                        .p(px(5.0))
                        .cursor_pointer()
                        .on_click(chat_listener(cx, &active_jid, |this, _, _, cx| {
                            this.reply_target = None;
                            cx.notify();
                        }))
                        .child(
                            svg()
                                .path("icons/close.svg")
                                .size(px(16.0))
                                .text_color(pal.text_muted),
                        ),
                )
                .into_any_element()
        });

        // Multi-file drag-and-drop staging carousel
        let staging_bar: Option<AnyElement> = if !view.staged_files.is_empty() {
            let mut cards = div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap(px(8.0))
                .px(px(16.0))
                .py(px(8.0))
                .bg(pal.bg_chrome)
                .border_t_1()
                .border_color(pal.border_hairline);
            for (idx, item) in view.staged_files.iter().enumerate() {
                let total = view.staged_files.len();
                cards = cards.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .px(px(10.0))
                        .py(px(5.0))
                        .rounded(px(10.0))
                        .bg(pal.bg_popover)
                        .border_1()
                        .border_color(pal.border_hairline)
                        .child(
                            div()
                                .text_size(px(12.0))
                                .text_color(pal.text_primary)
                                .child(format!(
                                    "{} {}",
                                    if item.as_document {
                                        "[Doc]"
                                    } else if item.hd_quality {
                                        "[HD]"
                                    } else {
                                        "[SD]"
                                    },
                                    item.file_name
                                )),
                        )
                        .when(idx > 0, |d| {
                            d.child(
                                div()
                                    .id(SharedString::from(format!("stg_l_{idx}")))
                                    .px(px(4.0))
                                    .cursor_pointer()
                                    .text_size(px(11.5))
                                    .text_color(pal.text_muted)
                                    .on_click(chat_listener(
                                        cx,
                                        &active_jid,
                                        move |this, _, _, cx| {
                                            if idx > 0 && idx < this.staged_files.len() {
                                                this.staged_files.swap(idx - 1, idx);
                                                cx.notify();
                                            }
                                        },
                                    ))
                                    .child("←"),
                            )
                        })
                        .when(idx + 1 < total, |d| {
                            d.child(
                                div()
                                    .id(SharedString::from(format!("stg_r_{idx}")))
                                    .px(px(4.0))
                                    .cursor_pointer()
                                    .text_size(px(11.5))
                                    .text_color(pal.text_muted)
                                    .on_click(chat_listener(
                                        cx,
                                        &active_jid,
                                        move |this, _, _, cx| {
                                            if idx + 1 < this.staged_files.len() {
                                                this.staged_files.swap(idx, idx + 1);
                                                cx.notify();
                                            }
                                        },
                                    ))
                                    .child("→"),
                            )
                        })
                        .child(
                            div()
                                .id(SharedString::from(format!("stg_rm_{idx}")))
                                .px(px(4.0))
                                .cursor_pointer()
                                .text_size(px(11.5))
                                .text_color(pal.danger)
                                .on_click(chat_listener(cx, &active_jid, move |this, _, _, cx| {
                                    if idx < this.staged_files.len() {
                                        this.staged_files.remove(idx);
                                        cx.notify();
                                    }
                                }))
                                .child("✕"),
                        ),
                );
            }
            cards = cards
                .child(
                    div()
                        .id("stg_open_composer")
                        .px(px(10.0))
                        .py(px(5.0))
                        .rounded(px(14.0))
                        .bg(pal.bg_hover)
                        .text_size(px(12.0))
                        .text_color(pal.text_primary)
                        .cursor_pointer()
                        .on_click(chat_listener(cx, &active_jid, |this, _, _, cx| {
                            this.show_media_composer = true;
                            this.select_attachment(this.media_composer_idx, cx);
                            cx.notify();
                        }))
                        .child("Edit in Composer"),
                )
                .child(
                    div()
                        .id("stg_hd_toggle")
                        .px(px(10.0))
                        .py(px(5.0))
                        .rounded(px(14.0))
                        .bg(if view.staged_hd_default {
                            pal.accent_dim
                        } else {
                            pal.bg_hover
                        })
                        .text_size(px(12.0))
                        .text_color(if view.staged_hd_default {
                            pal.accent
                        } else {
                            pal.text_secondary
                        })
                        .cursor_pointer()
                        .on_click(chat_listener(cx, &active_jid, |this, _, _, cx| {
                            this.staged_hd_default = !this.staged_hd_default;
                            for item in &mut this.staged_files {
                                item.hd_quality = this.staged_hd_default;
                            }
                            cx.notify();
                        }))
                        .child(if view.staged_hd_default { "HD" } else { "SD" }),
                )
                .child(
                    div()
                        .id("stg_send_all")
                        .px(px(12.0))
                        .py(px(5.0))
                        .rounded(px(14.0))
                        .bg(pal.accent)
                        .text_size(px(12.0))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(pal.on_accent)
                        .cursor_pointer()
                        .on_click(chat_listener(cx, &active_jid, |this, _, _, cx| {
                            this.send_staged_files(cx);
                        }))
                        .child(format!("Send All ({})", view.staged_files.len())),
                );
            Some(canvas_fx::pop_in_overlay(
                "staging_bar_anim",
                cards.into_any_element(),
                self.settings.reduced_motion,
            ))
        } else {
            None
        };

        // Rich text formatting toolbar (Bold / Italic / Strike / Code / Quote)
        let format_bar: Option<AnyElement> = if view.show_format_bar {
            let bar = div()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(6.0))
                .px(px(16.0))
                .py(px(6.0))
                .bg(pal.bg_chrome)
                .border_t_1()
                .border_color(pal.border_hairline)
                .child(
                    div()
                        .id("fmt_bold")
                        .px(px(10.0))
                        .py(px(4.0))
                        .rounded(px(8.0))
                        .bg(pal.bg_popover)
                        .text_size(px(12.5))
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(pal.text_primary)
                        .cursor_pointer()
                        .on_click(chat_listener(cx, &active_jid, |this, _, _, cx| {
                            this.apply_composer_format("*", "*", cx)
                        }))
                        .child("B"),
                )
                .child(
                    div()
                        .id("fmt_italic")
                        .px(px(10.0))
                        .py(px(4.0))
                        .rounded(px(8.0))
                        .bg(pal.bg_popover)
                        .text_size(px(12.5))
                        .text_color(pal.text_primary)
                        .cursor_pointer()
                        .on_click(chat_listener(cx, &active_jid, |this, _, _, cx| {
                            this.apply_composer_format("_", "_", cx)
                        }))
                        .child("I"),
                )
                .child(
                    div()
                        .id("fmt_strike")
                        .px(px(10.0))
                        .py(px(4.0))
                        .rounded(px(8.0))
                        .bg(pal.bg_popover)
                        .text_size(px(12.5))
                        .text_color(pal.text_primary)
                        .cursor_pointer()
                        .on_click(chat_listener(cx, &active_jid, |this, _, _, cx| {
                            this.apply_composer_format("~", "~", cx)
                        }))
                        .child("~S~"),
                )
                .child(
                    div()
                        .id("fmt_code")
                        .px(px(10.0))
                        .py(px(4.0))
                        .rounded(px(8.0))
                        .bg(pal.bg_popover)
                        .text_size(px(12.5))
                        .text_color(pal.text_primary)
                        .cursor_pointer()
                        .on_click(chat_listener(cx, &active_jid, |this, _, _, cx| {
                            this.apply_composer_format("`", "`", cx)
                        }))
                        .child("</>"),
                )
                .child(
                    div()
                        .id("fmt_quote")
                        .px(px(10.0))
                        .py(px(4.0))
                        .rounded(px(8.0))
                        .bg(pal.bg_popover)
                        .text_size(px(12.5))
                        .text_color(pal.text_primary)
                        .cursor_pointer()
                        .on_click(chat_listener(cx, &active_jid, |this, _, _, cx| {
                            this.apply_composer_format("> ", "", cx)
                        }))
                        .child("Quote"),
                );
            Some(bar.into_any_element())
        } else {
            None
        };

        // Group announcement-only guard ("Only admins can send messages")
        let is_announce_locked = is_group
            && (self
                .group_announcement_only
                .get(active_jid.as_str())
                .copied()
                .unwrap_or(false)
                || view
                    .active_group_info
                    .as_ref()
                    .is_some_and(|g| g.jid == active_jid.as_str() && g.is_announcement()))
            && !view
                .active_group_info
                .as_ref()
                .is_some_and(|g| g.jid == active_jid.as_str() && g.i_am_admin);

        // 2025/2026 WhatsApp Web unified pill composer bar — swaps to Bulk Action Bar (multi-select) or Voice Recording Controls!
        let composer_bar: AnyElement = if is_announce_locked {
            div()
                .flex()
                .items_center()
                .justify_center()
                .px(px(18.0))
                .py(px(14.0))
                .bg(pal.bg_chrome)
                .border_t_1()
                .border_color(pal.border_hairline)
                .text_size(px(13.0))
                .text_color(pal.text_muted)
                .child("Only admins can send messages to this group.")
                .into_any_element()
        } else if view.multi_select_mode {
            let sel_n = view.selected_message_ids.len();
            div()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .px(px(18.0))
                .py(px(12.0))
                .bg(pal.bg_chrome)
                .border_t_1()
                .border_color(pal.border_hairline)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(10.0))
                        .child(
                            div()
                                .id("ms_cancel")
                                .px(px(10.0))
                                .py(px(5.0))
                                .rounded(px(10.0))
                                .bg(pal.bg_popover)
                                .text_size(px(12.5))
                                .text_color(pal.text_secondary)
                                .cursor_pointer()
                                .on_click(chat_listener(cx, &active_jid, |this, _, _, cx| {
                                    this.multi_select_mode = false;
                                    this.selected_message_ids.clear();
                                    cx.notify();
                                }))
                                .child("Cancel"),
                        )
                        .child(
                            div()
                                .text_size(px(13.5))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(pal.text_primary)
                                .child(format!("{sel_n} selected")),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(
                            div()
                                .id("ms_star")
                                .px(px(12.0))
                                .py(px(6.0))
                                .rounded(px(14.0))
                                .bg(pal.bg_popover)
                                .text_size(px(12.5))
                                .text_color(pal.text_primary)
                                .cursor_pointer()
                                .on_click(chat_listener(cx, &active_jid, |this, _, _, cx| {
                                    this.bulk_star_selected(cx)
                                }))
                                .child("Star"),
                        )
                        .child(
                            div()
                                .id("ms_copy")
                                .px(px(12.0))
                                .py(px(6.0))
                                .rounded(px(14.0))
                                .bg(pal.bg_popover)
                                .text_size(px(12.5))
                                .text_color(pal.text_primary)
                                .cursor_pointer()
                                .on_click(chat_listener(cx, &active_jid, |this, _, _, cx| {
                                    this.bulk_copy_selected(cx)
                                }))
                                .child("Copy"),
                        )
                        .child(
                            div()
                                .id("ms_del_me")
                                .px(px(12.0))
                                .py(px(6.0))
                                .rounded(px(14.0))
                                .bg(pal.bg_popover)
                                .text_size(px(12.5))
                                .text_color(pal.danger)
                                .cursor_pointer()
                                .on_click(chat_listener(cx, &active_jid, |this, _, _, cx| {
                                    this.bulk_delete_selected(false, cx);
                                }))
                                .child("Delete for Me"),
                        )
                        .child(
                            div()
                                .id("ms_del_all")
                                .px(px(12.0))
                                .py(px(6.0))
                                .rounded(px(14.0))
                                .bg(pal.danger)
                                .text_size(px(12.5))
                                .text_color(gpui::rgb(0xFFFFFF))
                                .cursor_pointer()
                                .on_click(chat_listener(cx, &active_jid, |this, _, _, cx| {
                                    this.bulk_delete_selected(true, cx);
                                }))
                                .child("Delete for Everyone"),
                        ),
                )
                .into_any_element()
        } else if let Some(rec) = view.voice_recorder {
            let paused = rec.is_paused();
            let secs = rec.duration_secs() as u32;
            let live_level = rec.live_waveform_peaks().last().copied().unwrap_or(0.45);
            div()
                .px(px(16.0))
                .py(px(10.0))
                .bg(pal.bg_app)
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap(px(10.0))
                        .min_h(px(46.0))
                        .px(px(14.0))
                        .py(px(6.0))
                        .rounded(px(24.0))
                        .bg(pal.bg_chrome)
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(10.0))
                                .child(
                                    div()
                                        .id("rec_discard")
                                        .px(px(10.0))
                                        .py(px(5.0))
                                        .rounded(px(14.0))
                                        .bg(pal.bg_popover)
                                        .text_size(px(12.0))
                                        .text_color(pal.danger)
                                        .cursor_pointer()
                                        .on_click(chat_listener(
                                            cx,
                                            &active_jid,
                                            |this, _, _, cx| {
                                                this.discard_voice_recording(cx);
                                            },
                                        ))
                                        .child("Discard"),
                                )
                                .child(canvas_fx::pulsing_rec_dot(
                                    "voice_rec_dot",
                                    pal,
                                    self.settings.reduced_motion || paused,
                                ))
                                .child(
                                    div()
                                        .text_size(px(13.0))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(pal.text_primary)
                                        .child(format!("{:02}:{:02}", secs / 60, secs % 60)),
                                )
                                .child(canvas_fx::live_mic_bars(
                                    "rec_mic_bars",
                                    if paused { 0.15 } else { live_level },
                                    pal,
                                    self.settings.reduced_motion || paused,
                                )),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .id("rec_pause_resume")
                                        .px(px(11.0))
                                        .py(px(5.0))
                                        .rounded(px(14.0))
                                        .bg(pal.bg_popover)
                                        .text_size(px(12.0))
                                        .text_color(pal.text_primary)
                                        .cursor_pointer()
                                        .on_click(chat_listener(
                                            cx,
                                            &active_jid,
                                            |this, _, _, cx| {
                                                this.toggle_voice_pause(cx);
                                            },
                                        ))
                                        .child(if paused { "Resume" } else { "Pause" }),
                                )
                                .child(
                                    div()
                                        .id("rec_preview")
                                        .px(px(11.0))
                                        .py(px(5.0))
                                        .rounded(px(14.0))
                                        .bg(pal.bg_popover)
                                        .text_size(px(12.0))
                                        .text_color(pal.accent)
                                        .cursor_pointer()
                                        .on_click(chat_listener(
                                            cx,
                                            &active_jid,
                                            |this, _, _, cx| {
                                                this.preview_voice_recording(cx);
                                            },
                                        ))
                                        .child("Preview"),
                                )
                                .child(
                                    div()
                                        .id("rec_send")
                                        .px(px(14.0))
                                        .py(px(6.0))
                                        .rounded(px(16.0))
                                        .bg(pal.accent)
                                        .text_size(px(12.5))
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(pal.on_accent)
                                        .cursor_pointer()
                                        .on_click(chat_listener(
                                            cx,
                                            &active_jid,
                                            |this, _, _, cx| {
                                                this.toggle_voice_recording(cx);
                                            },
                                        ))
                                        .child("Send Voice"),
                                ),
                        ),
                )
                .into_any_element()
        } else {
            let is_readonly_announcement = is_group
                && view
                    .active_group_info
                    .as_ref()
                    .filter(|g| g.jid == active_jid.as_str())
                    .is_some_and(|g| g.is_announcement() && !g.i_am_admin);
            if is_readonly_announcement {
                div()
                    .px(px(16.0))
                    .py(px(14.0))
                    .bg(pal.bg_chrome)
                    .border_t_1()
                    .border_color(pal.border_hairline)
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(13.0))
                    .text_color(pal.text_muted)
                    .child("Only community admins can send messages")
                    .into_any_element()
            } else {
                let composer_has_text = !view.composer_input.read(cx).value().trim().is_empty();
                div()
                    .px(px(16.0))
                    .py(px(10.0))
                    .bg(pal.bg_app)
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap(px(8.0))
                            .min_h(px(46.0))
                            .px(px(12.0))
                            .py(px(6.0))
                            .rounded(px(24.0))
                            .bg(pal.bg_chrome)
                            .child(
                                div()
                                    .id("btn_attach")
                                    .p(px(6.0))
                                    .rounded_full()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(pal.bg_hover))
                                    .on_click(chat_listener(cx, &active_jid, |this, _, _, cx| {
                                        this.show_attach_menu = !this.show_attach_menu;
                                        cx.notify();
                                    }))
                                    .child(
                                        svg()
                                            .path("icons/plus.svg")
                                            .size(px(20.0))
                                            .text_color(pal.text_secondary),
                                    ),
                            )
                            .child(
                                div()
                                    .id("btn_emoji")
                                    .p(px(6.0))
                                    .rounded_full()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(pal.bg_hover))
                                    .on_click(chat_listener(cx, &active_jid, |this, _, _, cx| {
                                        this.show_picker = !this.show_picker;
                                        if !this.show_picker {
                                            crate::emoji_sprites::trim_to_core();
                                        }
                                        cx.notify();
                                    }))
                                    .child(
                                        svg().path("icons/emoji.svg").size(px(20.0)).text_color(
                                            if view.show_picker {
                                                pal.accent
                                            } else {
                                                pal.text_secondary
                                            },
                                        ),
                                    ),
                            )
                            .child(
                                div()
                                    .id("btn_format_toggle")
                                    .px(px(7.0))
                                    .py(px(4.0))
                                    .rounded(px(8.0))
                                    .cursor_pointer()
                                    .hover(|s| s.bg(pal.bg_hover))
                                    .text_size(px(12.5))
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(if view.show_format_bar {
                                        pal.accent
                                    } else {
                                        pal.text_muted
                                    })
                                    .on_click(chat_listener(cx, &active_jid, |this, _, _, cx| {
                                        this.show_format_bar = !this.show_format_bar;
                                        cx.notify();
                                    }))
                                    .child("Aa"),
                            )
                            .child(
                                div()
                                    .relative()
                                    .flex_1()
                                    .child(view.composer_input.clone())
                                    .when(
                                        self.privacy_blur.enabled
                                            && self.privacy_blur.blur_composer,
                                        |d| {
                                            d.child(canvas_fx::privacy_blur_veil_ex(
                                                self.privacy_blur.strength,
                                                pal,
                                                self.privacy_blur.unblur_on_hover,
                                            ))
                                        },
                                    ),
                            )
                            .child(
                                div()
                                    .id("btn_mic_record")
                                    .w(px(36.0))
                                    .h(px(36.0))
                                    .rounded_full()
                                    .bg(if view.voice_recorder.is_some() {
                                        pal.danger
                                    } else {
                                        pal.bg_chrome
                                    })
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .cursor_pointer()
                                    .hover(|s| s.bg(pal.bg_hover))
                                    .on_click(chat_listener(cx, &active_jid, |this, _, _, cx| {
                                        this.toggle_voice_recording(cx);
                                    }))
                                    .child(svg().path("icons/mic.svg").size(px(18.0)).text_color(
                                        if view.voice_recorder.is_some() {
                                            gpui::rgb(0xFFFFFF)
                                        } else {
                                            pal.text_secondary
                                        },
                                    )),
                            )
                            .when(composer_has_text, |d| {
                                d.child(
                                    div()
                                        .id("btn_send")
                                        .w(px(36.0))
                                        .h(px(36.0))
                                        .rounded_full()
                                        .bg(pal.accent)
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .cursor_pointer()
                                        .on_click(chat_listener(
                                            cx,
                                            &active_jid,
                                            |this, _, _, cx| {
                                                this.send_composer_text(cx);
                                            },
                                        ))
                                        .child(
                                            svg()
                                                .path("icons/send.svg")
                                                .size(px(16.0))
                                                .text_color(pal.on_accent),
                                        ),
                                )
                            }),
                    )
                    .into_any_element()
            }
        };

        let drop_jid = active_jid.clone();
        // A cached AnyView is laid out as a separate root, not a flex child.
        let mut pane = div()
            .id(if side == PaneId::Primary {
                "primary_drop"
            } else {
                "secondary_drop"
            })
            .min_w_0()
            .relative()
            .flex()
            .flex_col()
            .w(px(width))
            .h_full()
            .bg(pal.bg_app)
            .on_drop(cx.listener(move |this, paths: &ExternalPaths, _, cx| {
                if this.other.selected_jid.as_ref() == Some(&drop_jid) {
                    this.activate_other(cx);
                }
                if this.selected_jid.as_ref() != Some(&drop_jid) {
                    return;
                }
                this.stage_external_paths(paths.paths(), cx);
            }))
            .child(header)
            .child(timeline_wrap);

        if let Some(sb) = smart_bar {
            pane = pane.child(sb);
        }
        if let Some(rb) = reply_bar {
            pane = pane.child(rb);
        }
        if let Some(stb) = staging_bar {
            pane = pane.child(stb);
        }
        if let Some(fb) = format_bar {
            pane = pane.child(fb);
        }
        if view.show_picker {
            pane = pane.child(render_docked_picker(
                self,
                &active_jid,
                view.picker_mode,
                view.browser,
                width,
                pal,
                cx,
            ));
        }
        pane = pane.child(composer_bar);
        if view.show_attach_menu {
            pane = pane.child(render_attach_popover(self, pal, cx));
        }
        pane.into_any_element()
    }
}

impl Render for WaGpuiApp {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        for image in self.retired_preview_images.drain(..).chain(self.anim_cache.take_retired()) {
            let _ = _window.drop_image(image);
        }
        let _timer = crate::profile::Timer::new("root_render");
        if self.app_locked || self.active_tab != SidebarTab::Chats {
            self.stop_typing();
            self.pending_document = None;
        }
        if self.app_locked || !self.window_active {
            self.pause_visual_media();
            self.once_media = None;
        }
        if self.active_tab != SidebarTab::Chats { self.once_media = None; }
        if self.lightbox_path.is_none() { self.lightbox_video_player = None; }
        if (self.active_tab != SidebarTab::Status || self.app_locked)
            && (self.selected_status_id.is_some() || self.status_editing) {
            self.close_status(cx);
        }
        if self.privacy_blur.enabled && self.privacy_blur.blur_media {
            self.story_audio = None;
            self.story_audio_pending = None;
            self.story_video_player = None;
        }
        if self.status_ready() {
            self.ensure_motion_loop_if_needed(cx);
        }
        if self.app_locked || self.active_tab != SidebarTab::Chats {
            if self.right_drawer == RightDrawerMode::MediaGallery {
                self.right_drawer = RightDrawerMode::Closed;
            }
            self.sticker_preview = None;
        }
        if self.right_drawer != RightDrawerMode::MediaGallery && (self.gallery_busy || !self.gallery.is_empty()) {
            self.gallery_request = self.gallery_request.wrapping_add(1);
            self.gallery_busy = false;
            self.pending_document = None;
            self.gallery = Vec::new();
        }
        if self.right_drawer != RightDrawerMode::MessageInfo { self.message_receipts.clear(); }
        self.sync_picker_visibility(cx);
        let active_chat_theme = self
            .selected_jid
            .as_ref()
            .and_then(|j| self.chats.iter().find(|c| c.jid.as_str() == j.as_str()))
            .map(|c| ChatColorTheme::parse(&c.theme_id))
            .unwrap_or(ChatColorTheme::Default);

        let pal = Palette::for_theme(
            self.settings.theme,
            self.settings.palette_style,
            self.settings.wallpaper,
        )
        .with_custom_bg_hex(&self.settings.custom_bg_color)
        .with_chat_theme(active_chat_theme);

        let composing_media = self.show_media_composer && !self.staged_files.is_empty();
        let viewing_media = self.file_preview.is_some()
            || self.lightbox_path.is_some()
            || self.once_media.is_some()
            || composing_media;
        let fullscreen_story = self.story_fullscreen && self.current_status().is_some();
        if viewing_media
            && !self.app_locked
            && self.inline_modal == InlineModal::None
            && self.incoming_call.is_none()
            && self.active_call.is_none()
        {
            let focus = if self.file_preview.as_ref().is_some_and(|p| p.search_open) {
                self.file_preview_search_input.read(cx).focus_handle(cx)
            } else if composing_media && self.file_preview.is_none() && self.lightbox_path.is_none()
            {
                self.media_caption_input.read(cx).focus_handle(cx)
            } else {
                self.focus_handle.clone()
            };
            if !focus.is_focused(_window) {
                _window.focus(&focus);
            }
        }

        let mut root = div()
            .relative()
            .flex()
            .flex_row()
            .size_full()
            .font_family(system_font_family())
            .bg(pal.bg_app)
            .text_color(pal.text_primary)
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(|this, _: &TogglePrivacyBlurShortcut, _, cx| {
                this.toggle_privacy_blur(PrivacyBlurField::Master, cx);
            }))
            .on_action(cx.listener(move |this, _: &OpenInChatSearch, _, cx| {
                if let Some(file) = this.file_preview.as_mut() {
                    if file.can_search() {
                        file.search_open = true;
                    }
                } else if !viewing_media && !fullscreen_story {
                    this.right_drawer = RightDrawerMode::InChatSearch;
                }
                cx.notify();
            }));
        if !viewing_media && !fullscreen_story {
            root = root
                .on_action(cx.listener(|this, _: &OpenPowerSearchShortcut, _, cx| {
                    this.active_tab = SidebarTab::PowerFeatures;
                    this.revoked_archive = this.store.list_revoked_archive(100);
                    this.refresh_unified_inbox(cx);
                }))
                .on_action(cx.listener(|this, _: &NewChatShortcut, window, cx| {
                    this.open_directory(window, cx);
                }))
                .on_action(cx.listener(|this, _: &ArchiveActiveChatShortcut, _, cx| {
                    if let Some(jid) = this.selected_jid.clone()
                        && let Some(c) = this.chats.iter_mut().find(|c| c.jid == jid)
                    {
                        c.archived = !c.archived;
                        this.sidebar_rows = None;
                        let archived = c.archived;
                        let _ = this.store.set_chat_archived(&jid, archived);
                        this.send_cmd(WaCommand::ArchiveChat {
                            chat_jid: jid,
                            archived,
                        });
                        cx.notify();
                    }
                }))
                .on_action(cx.listener(|this, _: &PinActiveChatShortcut, _, cx| {
                    if let Some(jid) = this.selected_jid.clone()
                        && let Some(c) = this.chats.iter_mut().find(|c| c.jid == jid)
                    {
                        c.pinned = !c.pinned;
                        let pinned = c.pinned;
                        let _ = this.store.set_chat_pinned(&jid, pinned);
                        this.send_cmd(WaCommand::PinChat {
                            chat_jid: jid,
                            pinned,
                        });
                        cx.notify();
                    }
                }))
                .on_action(cx.listener(|this, _: &MarkActiveUnreadShortcut, _, cx| {
                    if let Some(jid) = this.selected_jid.clone() {
                        let _ = this.store.set_chat_unread(&jid, 1);
                        if let Some(c) = this.chats.iter_mut().find(|c| c.jid == jid) {
                            c.unread = c.unread.max(1);
                            this.sidebar_rows = None;
                        }
                        this.refresh_tray_unread();
                        this.send_cmd(WaCommand::MarkChatRead {
                            chat_jid: jid,
                            message_ids: Vec::new(),
                            read: false,
                        });
                        cx.notify();
                    }
                }))
                .on_action(cx.listener(|this, _: &EditLastSentShortcut, _, cx| {
                    if this.composer_input.read(cx).value().trim().is_empty()
                        && let Some(last) = this
                            .messages
                            .iter()
                            .rev()
                            .find(|m| {
                                m.direction == MessageDirection::Outgoing
                                    && !m.deleted
                                    && !m.body.is_empty()
                            })
                            .cloned()
                    {
                        this.modal_target_msg = Some((last.id.clone(), last.body.clone()));
                        this.modal_input_a
                            .update(cx, |inp, cx| inp.set_value(last.body, cx));
                        this.inline_modal = InlineModal::EditMessage;
                        cx.notify();
                    }
                }));
        }
        root = root
            .on_key_down(cx.listener(|app, event: &gpui::KeyDownEvent, window, cx| {
                if app.app_locked
                    || app.inline_modal != InlineModal::None
                    || app.active_call.is_some()
                    || app.incoming_call.is_some()
                {
                    return;
                }
                if let Some(fp) = app.file_preview.as_ref() {
                    if fp.search_open {
                        return;
                    }
                    let key = event.keystroke.key.as_str();
                    if matches!(fp.content, file_preview::FilePreviewContent::Pdf(_)) {
                        match key {
                            "left" | "pageup" => app.step_pdf_preview(-1, cx),
                            "right" | "pagedown" => app.step_pdf_preview(1, cx),
                            "-" => app.zoom_pdf_preview(-25, cx),
                            "+" | "=" => app.zoom_pdf_preview(25, cx),
                            _ => return,
                        }
                        cx.stop_propagation();
                    }
                    return;
                }
                if (app.lightbox_path.is_some() && app.lightbox_video_player.is_none())
                    || matches!(app.once_media, Some(OnceMedia::Photo(_)))
                {
                    let view = &mut app.lightbox_view;
                    match event.keystroke.key.as_str() {
                        "-" => view.zoom_to(view.zoom - 0.25, [0.; 2]),
                        "+" | "=" => view.zoom_to(view.zoom + 0.25, [0.; 2]),
                        "0" => *view = Default::default(),
                        _ => return,
                    }
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
                if app.show_media_composer {
                    let key = &event.keystroke;
                    let mods = key.modifiers;
                    if (mods.control || mods.platform) && !mods.alt
                        && let Some(item) = app.staged_files.get(app.media_composer_idx)
                        && !item.as_document && item.tool != EditTool::Crop && !item.drag.dragging
                    {
                        let edit = match key.key.as_str() {
                            "z" if !mods.shift => AttachmentEdit::Undo,
                            "z" | "y" => AttachmentEdit::Redo,
                            _ => return,
                        };
                        app.edit_attachment(app.media_composer_idx, edit, cx);
                        cx.stop_propagation();
                    }
                    return;
                }
                if app.active_tab != SidebarTab::Status
                    || app.selected_status_id.is_none()
                    || app
                        .status_reply_input
                        .read(cx)
                        .focus_handle(cx)
                        .is_focused(window)
                {
                    return;
                }
                match event.keystroke.key.as_str() {
                    "left" => app.step_status(-1, cx),
                    "right" => app.step_status(1, cx),
                    "space" => app.toggle_story_pause(cx),
                    _ => return,
                }
                cx.stop_propagation();
            }))
            .on_action(cx.listener(|this, _: &EscapeKey, window, cx| {
                if !this.app_locked && this.inline_modal == InlineModal::None {
                    if this.file_preview.is_some() {
                        this.close_file_preview();
                        cx.notify();
                        return;
                    }
                    if this.lightbox_path.is_some() {
                        this.lightbox_path = None;
                        this.lightbox_msg_id = None;
                        this.lightbox_video_player = None;
                        cx.notify();
                        return;
                    }
                }
                if this.directory.open
                    && this.active_tab == SidebarTab::Chats
                    && this.inline_modal == InlineModal::None
                    && this.file_preview.is_none()
                {
                    this.directory_back(true, window, cx);
                    return;
                }
                if this.picking_split || this.show_narrow_sidebar {
                    this.picking_split = false;
                    this.show_narrow_sidebar = false;
                    this.resume_visible_chats(cx);
                    cx.notify();
                    return;
                }
                if this.show_privacy_blur_popover
                    || this.show_account_switcher
                    || this.show_chat_menu
                    || this.show_header_menu
                    || this.message_actions_target.is_some()
                {
                    this.show_privacy_blur_popover = false;
                    this.show_account_switcher = false;
                    this.show_chat_menu = false;
                    this.show_header_menu = false;
                    this.message_actions_target = None;
                } else if this.sticker_preview.is_some() {
                    this.sticker_preview = None;
                } else if this.show_media_composer {
                    if this.staged_files.get(this.media_composer_idx)
                        .is_some_and(|item| item.tool != EditTool::None)
                    {
                        this.select_edit_tool(EditTool::None, cx);
                        return;
                    }
                    this.show_media_composer = false;
                    this.staged_files.clear();
                } else if this.context_menu.is_some() {
                    this.context_menu = None;
                } else if this.multi_select_mode {
                    this.multi_select_mode = false;
                    this.selected_message_ids.clear();
                } else if !this.staged_files.is_empty() {
                    this.staged_files.clear();
                } else if this.inline_modal != InlineModal::None {
                    this.close_modal(cx);
                    return;
                } else if this.once_media.take().is_some() {
                    cx.notify();
                } else if this.show_status_viewers {
                    this.show_status_viewers = false;
                } else if this.story_fullscreen {
                    this.story_fullscreen = false;
                } else if this.active_tab == SidebarTab::Status && this.status_picker_open {
                    this.cancel_audience();
                } else if this.active_tab == SidebarTab::Status {
                    this.close_status(cx);
                } else if this.pending_document.take().is_some() {
                    this.preview_generation = this.preview_generation.wrapping_add(1);
                } else if this.show_attach_menu || this.show_picker {
                    this.show_attach_menu = false;
                    this.show_picker = false;
                } else {
                    this.right_drawer = RightDrawerMode::Closed;
                    this.inspected_contact_jid = None;
                }
                cx.notify();
            }));

        if self.link_status != LinkStatus::Connected && self.chats.is_empty() {
            return root.child(render_auth_screen(self, pal, cx));
        }

        // Keep the ListState, but don't register any underlying GPUI list or wheel hitboxes.
        if !viewing_media && !fullscreen_story {
            root = root.child(self.render_left_rail(pal, cx));
            let main_area: AnyElement = match self.active_tab {
                SidebarTab::Chats => self.render_chats(pal, _window, cx),
                SidebarTab::Status => render_status_split_view(self, _window, pal, cx),
                SidebarTab::Calls => render_calls_view(self, pal, cx),
                SidebarTab::Channels => render_channels_view(self, pal, cx),
                SidebarTab::Communities => render_communities_view(self, pal, cx),
                SidebarTab::BusinessTools => render_business_suite_view(self, pal, cx),
                SidebarTab::Advertise => render_advertise_view(self, pal, cx),
                SidebarTab::Broadcast => render_broadcast_view(self, pal, cx),
                SidebarTab::MetaAi => render_meta_ai_and_events_view(self, pal, cx),
                SidebarTab::Starred => render_starred_view(self, pal, cx),
                SidebarTab::PowerFeatures => render_power_features_view(self, pal, cx),
                SidebarTab::Settings => render_settings_view(self, pal, cx),
                SidebarTab::Profile => self.render_profile_split_view(pal, cx),
            };
            root = root.child(main_area);
        }

        if composing_media {
            root = root.child(render_media_composer_overlay(self, _window, pal, cx));
        }
        // Toast Notice Banner
        if let Some((kind, detail)) = &self.account_alert {
            root = root.child(
                div()
                    .id("account_alert_banner")
                    .absolute()
                    .top(px(14.0))
                    .right(px(22.0))
                    .max_w(px(460.0))
                    .px(px(14.0))
                    .py(px(9.0))
                    .rounded(px(10.0))
                    .bg(pal.danger)
                    .shadow_lg()
                    .text_size(px(12.5))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(gpui::rgb(0xFFFFFF))
                    .cursor_pointer()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.account_alert = None;
                        cx.notify();
                    }))
                    .child(format!("{kind}: {detail} (click to dismiss)")),
            );
        }
        if let Some(msg) = &self.notice_banner {
            let toast = div()
                .id("notice_toast")
                .max_w(px(400.0))
                .px(px(14.0))
                .py(px(8.0))
                .rounded(px(10.0))
                .bg(pal.bg_popover)
                .border_1()
                .border_color(pal.accent)
                .shadow_lg()
                .text_size(px(12.5))
                .text_color(pal.text_primary)
                .cursor_pointer()
                .on_click(cx.listener(|this, _, _, cx| {
                    this.notice_banner = None;
                    cx.notify();
                }))
                .child(msg.clone());
            root = root.child(
                div()
                    .absolute()
                    .bottom(px(if composing_media { 168. } else { 18. }))
                    .left(px(76.0))
                    .max_w(gpui::relative(0.8))
                    .child(canvas_fx::pop_in_overlay(
                        "notice_toast_anim",
                        toast.into_any_element(),
                        self.settings.reduced_motion,
                    )),
            );
        }

        if !viewing_media && self.context_menu.is_some() {
            root = root.child(render_context_menu_overlay(self, pal, cx));
        }
        if !viewing_media && self.show_chat_menu {
            root = root.child(render_chat_list_menu_overlay(self, pal, cx));
        }
        if !viewing_media && self.show_header_menu {
            root = root.child(render_header_menu_overlay(self, pal, cx));
        }
        if !viewing_media && self.message_actions_target.is_some() {
            root = root.child(render_message_actions_overlay(self, pal, cx));
        }
        if self.is_dragging_files {
            root = root.child(render_file_dropzone_overlay(self, pal));
        }
        if self.video_pip_player.is_some() {
            root = root.child(render_video_pip_overlay(self, pal, cx));
        }
        if self.sticker_preview.is_some() {
            root = root.child(render_sticker_preview_overlay(self, pal, cx));
        }
        // Full-screen Story Viewer overlay
        if fullscreen_story
            && let Some(st) = self
                .selected_status_id
                .as_ref()
                .and_then(|id| self.status_updates.iter().find(|u| &u.id == id))
                .cloned()
        {
            root = root.child(
                div()
                    .absolute()
                    .inset_0()
                    .child(render_status_viewer_card(self, &st, _window, pal, true, cx)),
            );
        }

        if self.lightbox_path.is_some() {
            root = root.child(render_lightbox_overlay(self, _window, pal, cx));
        }
        if self.once_media.is_some() {
            root = root.child(self.once_overlay(cx));
        }
        if self.file_preview.is_some() {
            root = root.child(render_file_preview_overlay(self, _window, pal, cx));
        }
        if self.active_call.is_some() || self.incoming_call.is_some() {
            root = root.child(render_call_overlay(self, pal, cx));
        }
        if self.inline_modal != InlineModal::None {
            root = root.child(render_active_modal(self, pal, cx));
        }
        if self.show_privacy_blur_popover {
            root = root.child(render_privacy_blur_popover(self, pal, cx));
        }
        if self.show_account_switcher {
            root = root.child(render_account_switcher_overlay(self, pal, cx));
        }
        if self.app_locked {
            root = root.child(render_app_lock_overlay(self, pal, cx));
        }

        root
    }
}

pub fn now_secs() -> i64 {
    now_unix_secs()
}

pub fn now_ms() -> u128 {
    now_unix_secs_ms()
}

fn now_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn now_unix_secs_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
}
