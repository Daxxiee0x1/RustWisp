use crate::accounts::{AccountPaths, AccountRegistry};
use crate::anim_media::AnimatedMediaCache;
use crate::audio_engine::{self, ActiveAudioPlayer, NativeVoiceRecorder};
use crate::emoji_sprites;
use crate::formatting;
use crate::image_editor::{self, EditTool, ImageEditOp};
use crate::media_cache;
use crate::os_integration;
use crate::store::sqlite::{ChatRow, LocalStore, MessageRow, SearchMediaFilter};
use crate::tray::{SystemTrayHandle, TrayAction};
use crate::types::{
    format_file_size, hash_app_lock_passcode, verify_app_lock_passcode, AccountKind,
    ActiveCallState, AppLockTimeout, AppSettings, AppTheme, BlurStrength, BotDirectoryItem,
    BusinessLabel, CallBubbleData, CallLogEntry, CatalogCollection, CatalogProduct, ChannelItem,
    ChannelPost,
    ChatActivityKind, ChatColorTheme, CommunityItem, ContactCardData, ContactNote, ContactPresence,
    CommunitySubgroupItem, CustomChatList, DirectoryChannelItem, DisappearingTimer, EmojiCategory,
    EmojiSkinTone, EventData, GroupInfoData, GroupJoinRequest, IncomingCallOffer, Jid,
    LinkPlatformMode, LocationData, MediaAttachment, MediaKind, MessageDirection, MessageId,
    MessageReceiptEntry, MessageStatus, MuteDuration, OrderSummary, PaletteStyle,
    PinDurationChoice, PollData, PollOptionData, PrivacyAudience, PrivacyBlurConfig,
    PrivacyBlurField, QuickReply, ReplyQuote, ReportedGroupMessageItem, RichMessagePayload,
    ScheduledMessage, SettingsSection, StatusAudience, StatusFont, StatusUpdateItem,
    VoipVideoSourceMode, WallpaperPreset,
};
use crate::video_engine::InlineVideoPlayer;
use crate::ui::canvas_fx;
use crate::ui::ecosystem_views;
use crate::ui::icons;
use crate::ui::message_view;
use crate::ui::overlays;
use crate::ui::palette::{label_color, Palette};
use crate::ui::right_drawer;
use crate::ui::settings_view;
use crate::wa_bridge::{GifItem, PrivacySettingField, WaCommand, WaEvent, WaHandle};
use iced::keyboard::{self, key::Named, Key};
use iced::widget::{
    button, canvas, column, container, horizontal_space, image, mouse_area, qr_code, row,
    scrollable, stack, text, text_editor, text_input, vertical_space,
};
use iced::{
    clipboard, event, mouse, window, Alignment, Background, Border, Color, ContentFit, Element,
    Length, Shadow, Subscription, Task, Theme, Vector,
};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use tokio::sync::{mpsc, Mutex};

// Zero-CPU cursor & window bounds tracking updated directly inside event::listen_with (returns None).
static CURSOR_X_BITS: AtomicU32 = AtomicU32::new(0x4396_0000); // 300.0f32
static CURSOR_Y_BITS: AtomicU32 = AtomicU32::new(0x4348_0000); // 200.0f32
static WIN_W_BITS: AtomicU32 = AtomicU32::new(0x44A7_8000); // 1340.0f32
static WIN_H_BITS: AtomicU32 = AtomicU32::new(0x4452_0000); // 840.0f32

fn last_cursor_pos() -> (f32, f32) {
    (
        f32::from_bits(CURSOR_X_BITS.load(Ordering::Relaxed)),
        f32::from_bits(CURSOR_Y_BITS.load(Ordering::Relaxed)),
    )
}

fn last_window_size() -> (f32, f32) {
    (
        f32::from_bits(WIN_W_BITS.load(Ordering::Relaxed)).max(640.0),
        f32::from_bits(WIN_H_BITS.load(Ordering::Relaxed)).max(480.0),
    )
}

const MAX_CACHED_AVATARS: usize = 512;
const MAX_CACHED_MEDIA_THUMBS: usize = 16;
const MESSAGE_PAGE_SIZE: usize = 60;
const TYPING_EXPIRY_SECS: i64 = 7;

#[derive(Debug, Clone)]
pub struct LocalSticker {
    pub path: PathBuf,
    pub sha256: String,
    pub handle: image::Handle,
}

pub struct StickerPreview {
    pub path: PathBuf,
    pub sha256: String,
    pub handle: image::Handle,
}

pub struct CachedGif {
    pub mp4_url: String,
    pub preview_bytes: Vec<u8>,
    pub handle: image::Handle,
}

#[derive(Clone)]
pub struct PendingAttachment {
    pub src_path: PathBuf,
    pub attachment: MediaAttachment,
    pub wa_jpeg_thumb: Option<Vec<u8>>,
    pub preview_handle: Option<image::Handle>,
    pub caption: String,
    pub hd: bool,
    pub view_once: bool,
    pub ptv: bool,
    pub edit_ops: Vec<ImageEditOp>,
}

pub struct LightboxMedia {
    pub handle: image::Handle,
    pub file_name: String,
    pub meta_line: String,
    pub sender_name: String,
    pub sender_key: String,
    pub time_label: String,
    pub message_id: Option<MessageId>,
    pub starred: bool,
    pub zoom_pct: u16,
    pub img_w: u32,
    pub img_h: u32,
    pub open_path: Option<PathBuf>,
    pub source_path: PathBuf,
    pub is_view_once: bool,
    pub is_video: bool,
    pub video_path: Option<PathBuf>,
    pub video_error: Option<String>,
}

#[derive(Clone)]
struct LightboxGalleryItem {
    message_id: MessageId,
    source_path: PathBuf,
    thumb_path: Option<PathBuf>,
    file_name: String,
    meta: String,
    open_path: Option<PathBuf>,
    is_video: bool,
    vid_badge: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum LinkStatus {
    Connecting,
    WaitingForQr(u64),
    Connected,
    LoggedOut,
    Error(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SidebarTab {
    Chats,
    Calls,
    Status,
    Channels,
    Communities,
    BusinessTools,
    Advertise,
    Broadcast,
    Settings,
    Profile,
    Starred,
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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InlineModal {
    None,
    Poll,
    Event,
    Contact,
    Location,
    NewGroup,
    Forward,
    Schedule,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RightDrawerMode {
    Closed,
    ContactInfo,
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
pub enum SettingToggle {
    StartAtLogin,
    ReplaceTextWithEmoji,
    TenorGifs,
    SecurityNotifications,
    ReadReceipts,
    AppLock,
    ShowDoodles,
    EnterIsSend,
    AutoDownloadPhotos,
    AutoDownloadDocuments,
    AutoDownloadAudio,
    AutoDownloadVideos,
    NotifyMessages,
    NotifyGroups,
    NotifyCalls,
    NotifyPreviews,
    NotifyReactions,
    IncomingSounds,
    OutgoingSounds,
    DisableLinkPreviews,
    ReducedMotion,
    MinimizeToTray,
    ProtectIpInCalls,
    HideLockedChats,
    OnlineVisibilityEveryone,
    CallAddKnownOnly,
    MessagesContactsOnly,
    DefenseMode,
    TimeFormat24h,
    KeepChatsArchived,
}

pub struct WaDesktopApp {
    store: LocalStore,
    root_data_dir: PathBuf,
    account_registry: AccountRegistry,
    show_account_switcher: bool,
    new_account_draft: String,
    pending_new_account_return_to: Option<String>,
    wa_worker_gen: u64,
    tray: SystemTrayHandle,
    window_hidden: bool,
    data_dir: PathBuf,
    stickers_dir: PathBuf,
    media_dir: PathBuf,
    local_stickers: Vec<LocalSticker>,
    gif_results: Vec<CachedGif>,
    gifs_loading: bool,
    gif_error: Option<String>,
    gif_api_key_draft: String,
    emoji_category: EmojiCategory,
    emoji_skin_tone: EmojiSkinTone,
    reacting_to_msg: Option<MessageId>,
    hovered_msg: Option<MessageId>,
    chat_context_menu_jid: Option<(Jid, f32, f32)>,
    chat_area_context_pos: Option<(f32, f32)>,
    pending_receipts: HashMap<MessageId, MessageStatus>,
    cmd_tx: mpsc::Sender<WaCommand>,
    event_rx: Arc<Mutex<mpsc::Receiver<WaEvent>>>,
    status: LinkStatus,
    account_kind: AccountKind,
    own_jid: Option<String>,
    push_name: String,
    profile_name_draft: String,
    profile_about_draft: String,
    avatars: HashMap<String, image::Handle>,
    blurred_avatars: HashMap<String, image::Handle>,
    avatar_requested: HashSet<String>,
    media_handles: HashMap<PathBuf, image::Handle>,
    blurred_media: HashMap<PathBuf, image::Handle>,
    media_lru: VecDeque<PathBuf>,
    pending_attachments: Vec<PendingAttachment>,
    active_pending_idx: usize,
    lightbox: Option<LightboxMedia>,
    file_preview: Option<crate::file_preview::FilePreviewState>,
    pending_open_view_once: Option<MessageId>,
    sticker_preview: Option<StickerPreview>,
    settings: AppSettings,
    active_settings_section: SettingsSection,
    quick_replies: Vec<QuickReply>,
    qr_shortcut_draft: String,
    qr_message_draft: String,
    labels: Vec<BusinessLabel>,
    chat_labels: HashMap<String, Vec<String>>,
    label_name_draft: String,
    label_color_draft: i32,
    active_label_filter: Option<String>,
    catalog: Vec<CatalogProduct>,
    biz_desc_draft: String,
    biz_addr_draft: String,
    biz_email_draft: String,
    biz_web_draft: String,
    broadcast_targets: HashSet<String>,
    broadcast_draft: String,
    call_logs: Vec<CallLogEntry>,
    selected_call_id: Option<String>,
    calls_missed_only: bool,
    status_updates: Vec<StatusUpdateItem>,
    selected_status_id: Option<String>,
    status_draft: String,
    status_reply_draft: String,
    status_bg_argb: u32,
    pending_status_media: Option<(PathBuf, bool, Option<image::Handle>)>,
    channels: Vec<ChannelItem>,
    selected_channel_jid: Option<String>,
    channel_posts: HashMap<String, Vec<ChannelPost>>,
    channels_loading: bool,
    channels_error: Option<String>,
    channel_posts_loading: bool,
    channel_posts_error: Option<String>,
    last_channels_fetch: Option<Instant>,
    channel_invite_draft: String,
    show_channel_info: bool,
    expanded_channel_react_post: Option<u64>,
    scheduled_messages: Vec<ScheduledMessage>,
    schedule_mins_draft: String,
    communities: Vec<CommunityItem>,
    selected_community_jid: Option<String>,
    communities_loading: bool,
    communities_error: Option<String>,
    blocklist: Vec<String>,
    group_info_cache: HashMap<String, GroupInfoData>,
    presence_by_jid: HashMap<String, ContactPresence>,
    contact_directory: HashMap<String, (String, String)>,
    lid_requested: HashSet<String>,
    confirm_clear_all: bool,
    locked: bool,
    unlock_input: String,
    unlock_error: Option<String>,
    app_lock_draft: String,
    last_activity: Instant,
    starred_messages: Vec<MessageRow>,
    active_tab: SidebarTab,
    qr_data: Option<qr_code::Data>,
    pair_code: Option<(String, u64)>,
    show_phone_pairing: bool,
    pair_phone_input: String,
    chats: Vec<ChatRow>,
    show_archived_chats: bool,
    selected_jid: Option<Jid>,
    messages: Vec<MessageRow>,
    total_chat_messages: usize,
    gallery_messages: Vec<MessageRow>,
    chat_drafts: HashMap<String, String>,
    search_query: String,
    global_search_mode: bool,
    global_search_filter: SearchMediaFilter,
    global_search_results: Vec<MessageRow>,
    settings_search: String,
    picker_search: String,
    chat_search_query: String,
    participant_search: String,
    chat_filter: ChatFilter,
    pinned_by_chat: HashMap<String, (String, String)>,
    #[allow(dead_code)]
    notice_banner: Option<String>,
    inline_modal: InlineModal,
    forward_source_msg: Option<MessageId>,
    action_menu_msg: Option<(MessageId, f32, f32)>,
    replying_to: Option<ReplyQuote>,
    editing_msg: Option<MessageId>,
    inspected_msg_id: Option<MessageId>,
    highlighted_msg: Option<(MessageId, f32)>,
    right_drawer: RightDrawerMode,
    right_drawer_anim: f32,
    media_gallery_tab: MediaGalleryTab,
    doodle_cache: canvas::Cache,
    multi_select_mode: bool,
    selected_msg_ids: HashSet<MessageId>,
    audio_speed_x10: u8,
    poll_question: String,
    poll_options: Vec<String>,
    poll_multi: bool,
    event_title: String,
    event_desc: String,
    event_loc: String,
    event_time: String,
    contact_name_draft: String,
    contact_phone_draft: String,
    loc_name_draft: String,
    loc_addr_draft: String,
    loc_lat_draft: String,
    loc_lng_draft: String,
    new_group_subject: String,
    new_group_phones: String,
    new_chat_phone: String,
    new_chat_search: String,
    phone_check_status: Option<(String, bool, Option<String>)>,
    show_new_chat: bool,
    show_chat_menu: bool,
    show_header_menu: bool,
    show_attach_menu: bool,
    show_picker: bool,
    picker_mode: PickerMode,
    menu_anim: f32,
    header_menu_anim: f32,
    attach_anim: f32,
    picker_anim: f32,
    motion_phase: f32,
    last_frame: Option<Instant>,
    composer: text_editor::Content,
    last_typing_sent: Option<Instant>,
    voice_recorder: Option<(NativeVoiceRecorder, Instant)>,
    active_audio_player: Option<ActiveAudioPlayer>,
    anim_cache: AnimatedMediaCache,
    anim_epoch: Instant,
    selecting_msg: Option<(MessageId, text_editor::Content)>,
    active_edit_tool: EditTool,
    security_codes: HashMap<String, String>,
    member_label_draft: String,
    group_subject_draft: String,
    group_desc_draft: String,
    group_add_phone_draft: String,
    join_group_invite_draft: String,
    new_channel_name_draft: String,
    channel_post_draft: String,
    channel_edit_name_draft: String,
    channel_edit_desc_draft: String,
    channel_followers: HashMap<String, Vec<String>>,
    channel_admin_info: HashMap<String, String>,
    subgroup_name_draft: String,
    link_group_jid_draft: String,
    username_lookup_draft: String,
    synced_fav_stickers: HashSet<String>,
    input_devices: Vec<String>,
    output_devices: Vec<String>,
    chat_unread_divider: Option<usize>,
    story_viewer_idx: Option<usize>,
    story_progress: f32,
    story_paused: bool,
    resizing_sidebar: bool,
    timeline_scroll_id: scrollable::Id,
    composer_scroll_id: scrollable::Id,
    show_scroll_fab: bool,
    fab_anim: f32,
    contact_note_draft: String,
    commenting_on_msg: Option<(MessageId, String, bool, String)>,
    custom_lists: Vec<CustomChatList>,
    active_custom_list: Option<String>,
    show_new_custom_list: bool,
    new_custom_list_draft: String,
    calls_search: String,
    pending_mentions: Vec<(String, String)>,
    // VoIP, Group Admin, Status, Communities, Business Commerce & Username state
    incoming_call: Option<IncomingCallOffer>,
    active_call: Option<ActiveCallState>,
    created_call_link: Option<String>,
    call_link_input: String,
    group_invite_links: HashMap<String, String>,
    group_join_requests: HashMap<String, Vec<GroupJoinRequest>>,
    status_audience: StatusAudience,
    status_font: StatusFont,
    new_community_name: String,
    collections: Vec<CatalogCollection>,
    order_id_draft: String,
    order_token_draft: String,
    loaded_order: Option<OrderSummary>,
    own_username: Option<String>,
    bots: Vec<BotDirectoryItem>,
    // Standalone Privacy Blur (hover-to-reveal per block; separate from main Settings)
    privacy_blur: PrivacyBlurConfig,
    show_privacy_blur_menu: bool,
    hovered_chat_row: Option<Jid>,
    hovered_chat_header: bool,
    hovered_composer: bool,
    hovered_right_drawer: bool,
    hovered_pinned_banner: bool,
    // Responsive viewport & custom background state
    win_w: f32,
    win_h: f32,
    mobile_show_detail: bool,
    custom_wallpaper_handle: Option<image::Handle>,
    custom_bg_hex_draft: String,
    voice_view_once: bool,
    // Streaming H.264 inline video & real VoIP video call state (0 bytes when idle)
    active_video_player: Option<InlineVideoPlayer>,
    story_video_player: Option<InlineVideoPlayer>,
    remote_call_video: Option<image::Handle>,
    local_call_video: Option<image::Handle>,
    call_hud_minimized: bool,
    call_pip_pos: (f32, f32),
    dragging_call_pip: bool,
    video_pip_detached: bool,
    lightbox_anim: f32,
    // Message bubble entrance / reaction / tick / hover animations
    msg_entrance_anims: HashMap<MessageId, f32>,
    reaction_anims: HashMap<MessageId, (String, f32)>,
    tick_read_anims: HashMap<MessageId, f32>,
    hover_bar_anim: f32,
    // Tab & settings crossfade/slide transitions + composer mic-to-send morph + voice lock
    tab_transition_anim: f32,
    settings_section_anim: f32,
    composer_send_anim: f32,
    typing_bubble_anim: f32,
    voice_rec_locked: bool,
    dismissed_composer_preview_url: Option<String>,
    // Chat list & message list virtualization + sticky floating date pill
    timeline_scroll_rel_y: f32,
    timeline_viewport_h: f32,
    timeline_content_h: f32,
    sticky_date_label: Option<String>,
    sticky_date_anim: f32,
    sticky_date_hold: f32,
    chat_list_scroll_y: f32,
    chat_list_viewport_h: f32,
    // Channel discovery, insights, admin invites, sticker packs, group reports, username
    channel_directory_query: String,
    directory_channels: Vec<DirectoryChannelItem>,
    channel_insights: HashMap<String, String>,
    channel_admin_invite_draft: String,
    sticker_pack_draft: String,
    group_reported_messages: HashMap<String, Vec<ReportedGroupMessageItem>>,
    share_history_on_add: bool,
    own_username_draft: String,
    username_status: Option<String>,
    privacy_disallow_draft: String,
    biz_cover_id_draft: String,
    biz_cover_token_draft: String,
    biz_cart: Vec<crate::types::CartItem>,
    biz_categories: Vec<crate::types::BusinessCategoryItem>,
    biz_cat_query_draft: String,
    biz_short_links: Vec<(String, String)>,
    biz_ai_autoreply_enabled: bool,
    call_video_orientation: u8,
    community_subgroups: HashMap<String, Vec<CommunitySubgroupItem>>,
    file_drag_hovering: bool,
    removed_groups: HashSet<String>,
    was_minimized: bool,
    voice_transcripts: HashMap<String, String>,
    auto_replied_chats: HashSet<String>,
    biz_schedule_days: [bool; 7],
    biz_schedule_open_draft: String,
    biz_schedule_close_draft: String,
    biz_schedule_24h: bool,
    biz_schedule_note_draft: String,
    biz_prod_name_draft: String,
    biz_prod_price_draft: String,
    biz_prod_currency_draft: String,
    biz_prod_desc_draft: String,
    biz_prod_url_draft: String,
    whisper_cli_draft: String,
    saved_contacts: HashMap<String, String>,
    expanded_messages: HashSet<MessageId>,
    viewed_status_ids: HashSet<String>,
}

#[derive(Debug, Clone)]
pub enum UiMsg {
    WaEvent(WaEvent),
    Tick(Instant),
    MotionPulse,
    IdleCheck,
    FileDropped(PathBuf),
    FileHoverChanged(bool),
    LightboxWheelZoom(f32),
    ReorderPendingAttachment(i32),
    RefreshBusinessCart,
    FetchBusinessCompliance,
    FetchChannelPollVoters(String, u64),
    FetchChannelReactionSenders(String, u64),
    TimelineScrolled(scrollable::Viewport),
    ScrollToBottom,
    LoadOlderMessages,
    TogglePhonePairing,
    PairPhoneChanged(String),
    SubmitPhonePairing,
    SelectTab(SidebarTab),
    SelectSettingsSection(SettingsSection),
    ToggleSetting(SettingToggle, bool),
    SetTheme(AppTheme),
    SetPaletteStyle(PaletteStyle),
    SetWallpaper(WallpaperPreset),
    SetLastSeen(PrivacyAudience),
    SetProfilePhotoVisibility(PrivacyAudience),
    SetAboutVisibility(PrivacyAudience),
    SetDisappearingTimer(DisappearingTimer),
    SetAppLockTimeout(AppLockTimeout),
    AppLockPasscodeDraftChanged(String),
    SaveAppLockPasscode,
    GifApiKeyDraftChanged(String),
    SaveGifApiKey,
    SendTestNotification,
    ProfileNameChanged(String),
    ProfileAboutChanged(String),
    SaveOwnProfile,
    UploadOwnAvatar,
    QuickReplyShortcutChanged(String),
    QuickReplyMessageChanged(String),
    SaveQuickReply,
    DeleteQuickReply(String),
    InsertQuickReply(String),
    LabelNameChanged(String),
    LabelColorChanged(i32),
    CreateBusinessLabel,
    DeleteBusinessLabel(String),
    ToggleChatLabel(String, String, bool),
    FilterByLabel(Option<String>),
    RefreshCatalog,
    BizDescChanged(String),
    BizAddrChanged(String),
    BizEmailChanged(String),
    BizWebChanged(String),
    SaveBusinessProfile,
    ToggleBroadcastTarget(String),
    SelectBroadcastLabel(String),
    BroadcastDraftChanged(String),
    SendBroadcast,
    StatusDraftChanged(String),
    StatusReplyDraftChanged(String),
    SendStatusReply,
    StepStatus(i32),
    SelectStatusColor(u32),
    SelectStatusItem(Option<String>),
    PickStatusPhoto,
    PickStatusVideo,
    ClearStatusMedia,
    PublishStatus,
    SelectCall(String),
    ClearSelectedCall,
    CallsSearchChanged(String),
    SetCallsMissedFilter(bool),
    RefreshChannels,
    SelectChannel(String),
    ToggleChannelInfo,
    ToggleChannelPostReactBar(u64),
    ReactChannelPost(String, u64, String),
    ChannelInviteChanged(String),
    JoinChannel,
    ToggleMuteChannel(String, bool),
    LeaveChannel(String),
    RefreshCommunities,
    SelectCommunity(String),
    RefreshBlocklist,
    SetBlockedContact(String, bool),
    RequestClearAllChats,
    CancelClearAllChats,
    ConfirmClearAllChats,
    LockNow,
    UnlockInputChanged(String),
    AttemptUnlock,
    SelectChat(Jid),
    ToggleArchivedView,
    TogglePinChat(Jid),
    ToggleArchiveChat(Jid),
    SetChatMuteDuration(Jid, MuteDuration),
    ToggleChatUnread(Jid),
    ToggleFavoriteChat(Jid),
    SelectChatFilter(ChatFilter),
    SearchChanged(String),
    ToggleGlobalSearch,
    SelectGlobalSearchFilter(SearchMediaFilter),
    SettingsSearchChanged(String),
    PickerSearchChanged(String),
    ChatSearchChanged(String),
    ParticipantSearchChanged(String),
    SetRightDrawer(RightDrawerMode),
    SelectMediaGalleryTab(MediaGalleryTab),
    ToggleChatMenu,
    ToggleHeaderMenu,
    DismissOverlays,
    CloseChat,
    ClearCurrentChat,
    DeleteCurrentChat,
    #[allow(dead_code)]
    DismissNotice,
    OpenInlineModal(InlineModal),
    PollQuestionChanged(String),
    PollOptionChanged(usize, String),
    AddPollOption,
    TogglePollMulti,
    SubmitPoll,
    EventTitleChanged(String),
    EventDescChanged(String),
    EventLocChanged(String),
    EventTimeChanged(String),
    SubmitEvent,
    PickContactQuick(String, String),
    ContactNameChanged(String),
    ContactPhoneChanged(String),
    SubmitContactCard,
    LocNameChanged(String),
    LocAddrChanged(String),
    LocLatChanged(String),
    LocLngChanged(String),
    SubmitLocation,
    NewGroupSubjectChanged(String),
    NewGroupPhonesChanged(String),
    SubmitNewGroup,
    OpenMessageActions(MessageId),
    HoverMessage(Option<MessageId>),
    OpenChatContextMenu(Jid),
    OpenChatAreaContextMenu,
    OpenReactionEmojiPicker(MessageId),
    SelectEmojiCategory(EmojiCategory),
    SelectEmojiSkinTone(EmojiSkinTone),
    ReactToMessage(MessageId, String),
    BeginReply(MessageId),
    CancelReplyOrEdit,
    BeginEditMessage(MessageId),
    OpenForwardModal(MessageId),
    ConfirmForwardToChat(Jid),
    CopyMessageText(String),
    DeleteMessageForMe(MessageId),
    RevokeMessageForEveryone(MessageId),
    PinSpecificMessageWithDuration(MessageId, PinDurationChoice),
    InspectMessage(MessageId),
    JumpToMessage(MessageId),
    MarkAllRead,
    UnpinCurrentChat,
    ToggleNewChat,
    NewChatSearchChanged(String),
    CheckNewChatPhone,
    StartNewChat,
    ToggleAttachMenu,
    TogglePicker,
    SelectPickerMode(PickerMode),
    AttachPhoto,
    AttachDocument,
    AttachAudio,
    StartVoiceRecording,
    StopAndSendVoiceRecording,
    DiscardVoiceRecording,
    CreateSticker,
    SendSavedSticker(usize),
    RemoveSavedSticker(usize),
    SearchGifs,
    SendGifItem(usize),
    PickLocalGif,
    SaveMediaAs(PathBuf, String),
    RequestDownloadMedia(MessageId),
    PendingCaptionChanged(String),
    SelectPendingAttachment(usize),
    RemovePendingAttachment(usize),
    AddMorePendingMedia,
    RotatePendingImage,
    TogglePendingHd,
    TogglePendingPhotoOrDoc,
    SendPendingAttachment,
    CancelPendingAttachment,
    OpenLightbox(PathBuf, String, String, Option<PathBuf>),
    OpenVideoLightbox(MessageId, PathBuf, String, String),
    StepLightbox(i32),
    JumpLightboxIndex(usize),
    ZoomLightbox(i16),
    LightboxReply(MessageId),
    LightboxForward(MessageId),
    CloseLightbox,
    OpenFilePreview(PathBuf, String),
    CloseFilePreview,
    StepPdfPage(i32),
    ZoomPdfPreview(i16),
    SelectPreviewSheet(usize),
    StepPreviewSlide(i32),
    CopyFilePreviewText,
    ToggleFilePreviewEditMenu,
    ToggleFilePreviewSearch,
    FilePreviewSearchChanged(String),
    FilePreviewReply(MessageId),
    FilePreviewForward(MessageId),
    PdfPageRendered {
        path: PathBuf,
        page_index: usize,
        zoom_pct: u16,
        result: Result<(Vec<u8>, u32, u32), String>,
    },
    OpenStickerPreview(PathBuf),
    CloseStickerPreview,
    ToggleFavoriteSticker,
    ToggleFavoriteStickerByPath(PathBuf),
    OpenMediaFile(PathBuf),
    OpenMediaFileWith(PathBuf),
    OpenExternalUrl(String),
    ToggleStarMessage(MessageId),
    VotePollOption(MessageId, usize),
    RsvpEvent(MessageId, String),
    OpenViewOnce(MessageId),
    CycleAudioSpeed,
    ToggleMultiSelectMode,
    BeginSelectWith(MessageId),
    ToggleSelectMessage(MessageId),
    BulkStarSelected,
    BulkDeleteSelected,
    ScheduleMinsChanged(String),
    SubmitScheduledMessage,
    CancelScheduledMessage(String),
    EscapePressed,
    InsertEmoji(String),
    InsertMention(String, String),
    ComposerAction(text_editor::Action),
    SendMessage,
    Logout,
    StartVoiceCall(String, String, bool),
    AcceptIncomingCall(String),
    RejectIncomingCall(String),
    ToggleCallMute,
    HangupCall,
    CreateCallLink(bool),
    CallLinkInputChanged(String),
    JoinCallLink(bool),
    CopyText(String),
    SetChatDisappearingTimer(Jid, u32),
    SetChatColorTheme(Jid, ChatColorTheme),
    ToggleChatLock(Jid),
    PinMessageWithDuration(MessageId, PinDurationChoice),
    KeepMessageToggle(MessageId, bool),
    ReportMessageSpam(MessageId),
    FetchGroupInviteLink(String, bool),
    ToggleGroupLocked(String, bool),
    ToggleGroupAnnounce(String, bool),
    ToggleGroupApproval(String, bool),
    FetchGroupJoinRequests(String),
    HandleGroupJoinRequest(String, String, bool),
    SetGroupMemberAdmin(String, String, bool),
    RemoveGroupMember(String, String),
    LeaveGroup(String),
    SetStatusAudience(StatusAudience),
    SetStatusFont(StatusFont),
    NewCommunityNameChanged(String),
    CreateCommunity,
    FetchCollections,
    OrderIdDraftChanged(String),
    OrderTokenDraftChanged(String),
    LookupOrder,
    TogglePrivacyBlurMenu,
    TogglePrivacyBlurField(PrivacyBlurField),
    SetPrivacyBlurStrength(BlurStrength),
    SetPrivacyBlurAll(bool),
    LeaveMessage(MessageId),
    HoverChatRow(Jid),
    LeaveChatRow(Jid),
    HoverChatHeader(bool),
    HoverComposer(bool),
    HoverRightDrawer(bool),
    HoverPinnedBanner(bool),
    WindowResized(f32, f32),
    MobileBackToList,
    PickCustomWallpaper,
    ClearCustomWallpaper,
    SetCustomBgDim(u8),
    CustomBgHexChanged(String),
    ApplyCustomBgHex,
    SetCustomBgHexPreset(String),
    ClearCustomBgHex,
    TogglePendingViewOnce,
    ToggleVoiceViewOnce,
    // System Tray & Window Lifecycle
    TrayEvent(TrayAction),
    WindowCloseRequested(window::Id),
    // Native In-App Voice Note Player & Native cpal Mic Recorder
    TogglePlayVoiceNote(MessageId, PathBuf),
    SeekVoiceNote(MessageId, PathBuf, f32),
    TogglePauseVoiceRecording,
    PreviewVoiceRecording,
    // Clipboard Image Paste & Partial Text Selection
    PasteClipboardOrImage,
    PasteClipboardImageOnly,
    BeginBubbleTextSelect(MessageId, String),
    BubbleSelectAction(text_editor::Action),
    CloseBubbleTextSelect,
    // Multi-Account Switcher
    ToggleAccountSwitcher,
    NewAccountDraftChanged(String),
    AddAccount,
    SwitchAccount(String),
    RemoveAccount(String),
    CancelAddAccount,
    // Pre-Send Screenshot Redaction & Crop
    SelectImageEditTool(EditTool),
    ApplyPendingImageEdit(ImageEditOp),
    UndoPendingImageEdit,
    ResetPendingImageEdits,
    // Power-User Keyboard Matrix
    EditLastSentMessage,
    CycleChat(i32),
    ComposerFormat(char),
    QuickMuteActiveChat,
    QuickArchiveActiveChat,
    QuickPinActiveChat,
    // Story Viewer
    OpenStoryViewer,
    CloseStoryViewer,
    StepStory(i32),
    ToggleStoryPause,
    QuickReactStatus(String, String, String),
    // Sidebar Resize
    StartSidebarResize,
    StopSidebarResize,
    // Newly wired whatsapp-rust features (VoIP, Group Admin, Security, Contact, Audio Devices)
    ToggleCallHandRaised,
    ToggleCallScreenShare,
    SendCallReaction(String),
    AdmitCallWaitingUser(String),
    DenyCallWaitingUser(String),
    SetGroupHistory(String, bool),
    SetGroupLimitSharing(String, bool),
    PickGroupPicture(String),
    MemberLabelDraftChanged(String),
    SaveGroupMemberLabel(String),
    ReportMessageToGroupAdmins(String, String),
    FetchSecurityCode(String),
    SaveContactToWa(String, String),
    ClearCurrentChatKeepStarred,
    ResyncAppState,
    SelectAudioInput(String),
    SelectAudioOutput(String),
    RefreshAudioDevices,
    TestAudioChime,
    // Full remaining whatsapp-rust Group / Channel / Community / Status / Bot / Business UI actions
    GroupSubjectDraftChanged(String),
    SubmitGroupSubject(String),
    GroupDescDraftChanged(String),
    SubmitGroupDesc(String),
    GroupAddPhoneDraftChanged(String),
    SubmitAddGroupMember(String),
    JoinGroupInviteDraftChanged(String),
    SubmitJoinGroupInvite,
    RemoveGroupPicture(String),
    SetGroupMemberAddMode(String, bool),
    SetGroupNoFrequentlyForwarded(String, bool),
    NewChannelNameChanged(String),
    CreateChannel,
    ChannelPostDraftChanged(String),
    PublishChannelText(String),
    PublishChannelPoll(String),
    DeleteChannelPost(String, String),
    DeleteChannel(String),
    ChannelEditNameChanged(String),
    ChannelEditDescChanged(String),
    UpdateChannelInfo(String),
    VoteChannelPoll(String, u64, Vec<String>),
    FetchChannelFollowers(String),
    FetchChannelAdminInfo(String),
    SubgroupNameDraftChanged(String),
    CreateCommunitySubgroup(String),
    LinkGroupJidDraftChanged(String),
    LinkCommunitySubgroup(String),
    UnlinkCommunitySubgroup(String, String),
    DeactivateCommunity(String),
    RevokeStatusItem(String),
    MuteUserStatus(String, bool),
    RemoveContactFromWa(String),
    UsernameLookupDraftChanged(String),
    SubmitUsernameLookup,
    LoadBotsDirectory,
    ToggleMessageLabel(String, String, String, bool),
    ToggleCallApprovalRequired,
    InviteActiveChatToCall,
    // Full whatsapp-rust & UI/UX upgrades
    InspectOrderFromCard {
        seller_jid: String,
        order_id: String,
        token: String,
    },
    JoinGroupInviteV4 {
        group_jid: String,
        code: String,
        expiration: i64,
        admin_jid: String,
    },
    RetryUndecryptableMessage(MessageId),
    BeginComment(MessageId),
    CancelComment,
    SendPendingAsSticker,
    RingActiveChatInCall,
    PickCustomChatWallpaper(String),
    ToggleFavoriteActiveChat,
    FetchOlderHistoryFromPhone,
    ContactNoteDraftChanged(String),
    SaveContactNote(String),
    DeleteContactNote(String, String),
    PreviewCallLink(bool),
    SendCatalogProductToActiveChat(CatalogProduct),
    SaveBusinessHours(bool),
    SaveBroadcastList,
    RequestFullHistorySync,
    InsertEmojiShortcode(String),
    SelectCustomList(Option<String>),
    ToggleNewCustomListInput,
    NewCustomListDraftChanged(String),
    CreateCustomList,
    OpenMetaAiQuick,
    // Inline streaming video, real VoIP video calls, PTV, Privacy, Channels, Stickers, Groups, Username
    TogglePlayVideo(MessageId, PathBuf),
    StartVideoCall(String, String, bool),
    UpgradeCallToVideo,
    AcceptCallVideoUpgrade,
    StopCallVideo,
    TogglePendingPtv,
    SetGroupAddVisibility(PrivacyAudience),
    ChannelDirectoryQueryChanged(String),
    BrowseChannelsDirectory,
    FollowDirectoryChannel(String),
    PinChannelPost(String, u64, bool),
    FetchChannelInsights(String),
    ChannelAdminInviteDraftChanged(String),
    InviteChannelAdmin(String),
    AcceptChannelAdminInvite(String),
    StickerPackDraftChanged(String),
    FetchStickerPack,
    ToggleShareHistoryOnAdd,
    FetchGroupReportedMessages(String),
    OwnUsernameDraftChanged(String),
    CheckOwnUsernameAvailability,
    SetOwnUsername,
    // Remaining wired UI controls (zero dead backend commands)
    ToggleVideoMute,
    RequestMediaReupload(MessageId),
    SetLinkPlatformMode(LinkPlatformMode),
    PrivacyDisallowDraftChanged(String),
    UpdatePrivacyDisallowed(bool),
    RemoveOwnProfilePicture,
    SetTimedAbout(Option<u64>),
    PreviewGroupInvite,
    FetchCommunitySubgroups(String),
    JoinCommunitySubgroup(String, String),
    PickChannelPicture(String),
    RemoveChannelPicture(String),
    PickChannelImage(String),
    EditChannelPost(String, String),
    ChangeChannelOwner(String),
    DemoteChannelAdmin(String),
    BizCoverIdDraftChanged(String),
    RemoveBusinessCoverPhoto,
    DeleteCustomList(String),
    ReorderCustomLists,
    DownloadChannelMedia(String, u64, MediaKind),
    CompleteDeferredBoot,
    BackgroundBootLoaded {
        stickers: Vec<LocalSticker>,
        input_devs: Vec<String>,
        output_devs: Vec<String>,
        wp_bytes: Option<Vec<u8>>,
    },
    // VoIP floating PiP, video audio/PiP, virtualization, composer & lightbox upgrades
    SwitchCallVideoSource(VoipVideoSourceMode),
    ToggleCallMinimized,
    StartDragCallPip,
    SeekVideo(f32),
    SetVideoVolume(u8),
    ToggleVideoPip,
    CloseVideoPip,
    ChatListScrolled(scrollable::Viewport),
    ToggleVoiceRecLock,
    DismissComposerLinkPreview(String),
    ExportActiveChat,
    AddProductToCart(CatalogProduct),
    RemoveProductFromCart(String),
    ClearBusinessCart,
    SubmitBusinessOrder,
    ReportCatalogProduct(String),
    BizCoverTokenDraftChanged(String),
    SetBusinessCoverPhoto,
    BizCategoryQueryChanged(String),
    FetchBusinessCategories,
    FetchBusinessShortLinks,
    ToggleBusinessAiAutoReply,
    LabelChannelPostAi(String, u64),
    LabelChannelPostPaidPartnership(String, u64),
    ReRequestCallVideoUpgrade,
    RotateCallVideoOrientation,
    #[cfg(feature = "passkey")]
    ConfirmPasskey,
    ExportCurrentChat,
    BatchReuploadChatMedia,
    FetchContactUserInfo(String),
    PickStatusAudio,
    LikeStatus(String, String),
    FetchChannelMyAddOns(String),
    ToggleChannelAdminMute(String, bool),
    FetchCommunityLinkedStats(String),
    RemoveCommunityMember(String),
    TranscribeVoiceNote(MessageId, PathBuf),
    ToggleAwayMessage,
    AwayMessageTextChanged(String),
    ToggleGreetingMessage,
    GreetingMessageTextChanged(String),
    SaveBusinessAutomation,
    ToggleBizScheduleDay(usize),
    BizScheduleOpenChanged(String),
    BizScheduleCloseChanged(String),
    ToggleBizSchedule24h,
    BizScheduleNoteChanged(String),
    SubmitBusinessSchedule,
    BizProdNameChanged(String),
    BizProdPriceChanged(String),
    BizProdCurrencyChanged(String),
    BizProdDescChanged(String),
    BizProdUrlChanged(String),
    SubmitCatalogProduct,
    DeleteCatalogProduct(String),
    WhisperCliDraftChanged(String),
    SaveWhisperCliPath,
    ToggleExpandMessage(MessageId),
    OpenSenderContactInfo(String),
    ToggleActiveVideoPlay,
}

impl WaDesktopApp {
    pub fn new(
        store: LocalStore,
        handle: WaHandle,
        root_data_dir: PathBuf,
        account_registry: AccountRegistry,
        paths: AccountPaths,
    ) -> (Self, Task<UiMsg>) {
        let data_dir = paths.data_dir;
        let stickers_dir = paths.stickers_dir;
        let media_dir = paths.media_dir;
        // Keep WaDesktopApp::new strictly sub-20ms so the native window paints in <1 second:
        // defer WASAPI audio device enumeration, sticker disk reads, wallpaper I/O, and secondary
        // SQLite tabs until right after frame 1.
        let chats = store.list_chats().unwrap_or_default();
        let local_stickers = Vec::new();
        let settings = store.load_settings();
        let voice_transcripts = store.list_all_transcripts();
        let saved_contacts = store.load_saved_contacts();
        let whisper_cli_draft = settings.whisper_cli_path.clone();
        formatting::set_time_format_24h(settings.time_format_24h);
        let _ = handle.cmd_tx.try_send(WaCommand::UpdateAudioDevices {
            input: settings.audio_input_device.clone(),
            output: settings.audio_output_device.clone(),
        });
        let input_devices = Vec::new();
        let output_devices = Vec::new();
        let mut tray = SystemTrayHandle::new();
        let initial_unread: i64 = chats.iter().filter(|c| !c.archived).map(|c| c.unread).sum();
        tray.update_unread(initial_unread);
        let privacy_blur = store.load_privacy_blur();
        let custom_bg_path_bg = settings.custom_bg_path.clone();
        let stickers_dir_bg = stickers_dir.clone();
        let custom_wallpaper_handle = None;
        let custom_bg_hex_draft = settings.custom_bg_color.clone();
        let quick_replies = Vec::new();
        let labels = store.list_labels();
        let chat_labels = store.list_chat_labels();
        let call_logs = Vec::new();
        let status_updates = Vec::new();
        let channels = Vec::new();
        let scheduled_messages = Vec::new();
        let starred_messages = Vec::new();
        let pinned_by_chat = HashMap::new();
        let chat_drafts = store.load_drafts();
        let contact_directory = store.load_contact_directory();
        let locked = settings.app_lock_enabled && !settings.app_lock_hash.is_empty();
        let gif_api_key_draft = settings.gif_api_key.clone();

        let custom_lists = store.list_custom_lists();
        let app = Self {
            store,
            root_data_dir,
            account_registry,
            show_account_switcher: false,
            new_account_draft: String::new(),
            pending_new_account_return_to: None,
            wa_worker_gen: 1,
            tray,
            window_hidden: false,
            data_dir,
            stickers_dir,
            media_dir,
            local_stickers,
            gif_results: Vec::new(),
            gifs_loading: false,
            gif_error: None,
            gif_api_key_draft,
            emoji_category: EmojiCategory::Smileys,
            emoji_skin_tone: EmojiSkinTone::Default,
            reacting_to_msg: None,
            hovered_msg: None,
            chat_context_menu_jid: None,
            chat_area_context_pos: None,
            pending_receipts: HashMap::new(),
            cmd_tx: handle.cmd_tx,
            event_rx: handle.event_rx,
            status: LinkStatus::Connecting,
            account_kind: AccountKind::Unknown,
            own_jid: None,
            push_name: String::new(),
            profile_name_draft: String::new(),
            profile_about_draft: String::new(),
            avatars: HashMap::new(),
            blurred_avatars: HashMap::new(),
            avatar_requested: HashSet::new(),
            media_handles: HashMap::new(),
            blurred_media: HashMap::new(),
            media_lru: VecDeque::new(),
            pending_attachments: Vec::new(),
            active_pending_idx: 0,
            lightbox: None,
            file_preview: None,
            pending_open_view_once: None,
            sticker_preview: None,
            settings,
            active_settings_section: SettingsSection::General,
            quick_replies,
            qr_shortcut_draft: String::new(),
            qr_message_draft: String::new(),
            labels,
            chat_labels,
            label_name_draft: String::new(),
            label_color_draft: 0,
            active_label_filter: None,
            catalog: Vec::new(),
            biz_desc_draft: String::new(),
            biz_addr_draft: String::new(),
            biz_email_draft: String::new(),
            biz_web_draft: String::new(),
            broadcast_targets: HashSet::new(),
            broadcast_draft: String::new(),
            call_logs,
            selected_call_id: None,
            calls_missed_only: false,
            status_updates,
            selected_status_id: None,
            status_draft: String::new(),
            status_reply_draft: String::new(),
            status_bg_argb: 0xFF075E54,
            pending_status_media: None,
            channels,
            selected_channel_jid: None,
            channel_posts: HashMap::new(),
            channels_loading: false,
            channels_error: None,
            channel_posts_loading: false,
            channel_posts_error: None,
            last_channels_fetch: None,
            channel_invite_draft: String::new(),
            show_channel_info: false,
            expanded_channel_react_post: None,
            scheduled_messages,
            schedule_mins_draft: "15".to_string(),
            communities: Vec::new(),
            selected_community_jid: None,
            communities_loading: false,
            communities_error: None,
            blocklist: Vec::new(),
            group_info_cache: HashMap::new(),
            presence_by_jid: HashMap::new(),
            contact_directory,
            lid_requested: HashSet::new(),
            confirm_clear_all: false,
            locked,
            unlock_input: String::new(),
            unlock_error: None,
            app_lock_draft: String::new(),
            last_activity: Instant::now(),
            starred_messages,
            active_tab: SidebarTab::Chats,
            qr_data: None,
            pair_code: None,
            show_phone_pairing: false,
            pair_phone_input: String::new(),
            chats,
            show_archived_chats: false,
            selected_jid: None,
            messages: Vec::new(),
            total_chat_messages: 0,
            gallery_messages: Vec::new(),
            chat_drafts,
            search_query: String::new(),
            global_search_mode: false,
            global_search_filter: SearchMediaFilter::All,
            global_search_results: Vec::new(),
            settings_search: String::new(),
            picker_search: String::new(),
            chat_search_query: String::new(),
            participant_search: String::new(),
            chat_filter: ChatFilter::All,
            pinned_by_chat,
            notice_banner: None,
            inline_modal: InlineModal::None,
            forward_source_msg: None,
            action_menu_msg: None,
            replying_to: None,
            editing_msg: None,
            inspected_msg_id: None,
            highlighted_msg: None,
            right_drawer: RightDrawerMode::Closed,
            right_drawer_anim: 0.0,
            media_gallery_tab: MediaGalleryTab::Media,
            doodle_cache: canvas::Cache::new(),
            multi_select_mode: false,
            selected_msg_ids: HashSet::new(),
            audio_speed_x10: 10,
            poll_question: String::new(),
            poll_options: vec![String::new(), String::new()],
            poll_multi: false,
            event_title: String::new(),
            event_desc: String::new(),
            event_loc: String::new(),
            event_time: "2".to_string(),
            contact_name_draft: String::new(),
            contact_phone_draft: String::new(),
            loc_name_draft: String::new(),
            loc_addr_draft: String::new(),
            loc_lat_draft: String::new(),
            loc_lng_draft: String::new(),
            new_group_subject: String::new(),
            new_group_phones: String::new(),
            new_chat_phone: String::new(),
            new_chat_search: String::new(),
            phone_check_status: None,
            show_new_chat: false,
            show_chat_menu: false,
            show_header_menu: false,
            show_attach_menu: false,
            show_picker: false,
            picker_mode: PickerMode::Emoji,
            menu_anim: 0.0,
            header_menu_anim: 0.0,
            attach_anim: 0.0,
            picker_anim: 0.0,
            motion_phase: 0.0,
            last_frame: None,
            composer: text_editor::Content::new(),
            last_typing_sent: None,
            voice_recorder: None,
            active_audio_player: None,
            anim_cache: AnimatedMediaCache::default(),
            anim_epoch: Instant::now(),
            selecting_msg: None,
            active_edit_tool: EditTool::None,
            security_codes: HashMap::new(),
            member_label_draft: String::new(),
            group_subject_draft: String::new(),
            group_desc_draft: String::new(),
            group_add_phone_draft: String::new(),
            join_group_invite_draft: String::new(),
            new_channel_name_draft: String::new(),
            channel_post_draft: String::new(),
            channel_edit_name_draft: String::new(),
            channel_edit_desc_draft: String::new(),
            channel_followers: HashMap::new(),
            channel_admin_info: HashMap::new(),
            subgroup_name_draft: String::new(),
            link_group_jid_draft: String::new(),
            username_lookup_draft: String::new(),
            synced_fav_stickers: HashSet::new(),
            input_devices,
            output_devices,
            chat_unread_divider: None,
            story_viewer_idx: None,
            story_progress: 0.0,
            story_paused: false,
            resizing_sidebar: false,
            timeline_scroll_id: scrollable::Id::unique(),
            composer_scroll_id: scrollable::Id::unique(),
            show_scroll_fab: false,
            fab_anim: 0.0,
            contact_note_draft: String::new(),
            commenting_on_msg: None,
            custom_lists,
            active_custom_list: None,
            show_new_custom_list: false,
            new_custom_list_draft: String::new(),
            calls_search: String::new(),
            pending_mentions: Vec::new(),
            incoming_call: None,
            active_call: None,
            created_call_link: None,
            call_link_input: String::new(),
            group_invite_links: HashMap::new(),
            group_join_requests: HashMap::new(),
            status_audience: StatusAudience::Contacts,
            status_font: StatusFont::System,
            new_community_name: String::new(),
            collections: Vec::new(),
            order_id_draft: String::new(),
            order_token_draft: String::new(),
            loaded_order: None,
            own_username: None,
            bots: Vec::new(),
            privacy_blur,
            show_privacy_blur_menu: false,
            hovered_chat_row: None,
            hovered_chat_header: false,
            hovered_composer: false,
            hovered_right_drawer: false,
            hovered_pinned_banner: false,
            win_w: 1340.0,
            win_h: 840.0,
            mobile_show_detail: false,
            custom_wallpaper_handle,
            custom_bg_hex_draft,
            voice_view_once: false,
            active_video_player: None,
            story_video_player: None,
            remote_call_video: None,
            local_call_video: None,
            call_hud_minimized: false,
            call_pip_pos: (24.0, 24.0),
            dragging_call_pip: false,
            video_pip_detached: false,
            lightbox_anim: 0.0,
            msg_entrance_anims: HashMap::new(),
            reaction_anims: HashMap::new(),
            tick_read_anims: HashMap::new(),
            hover_bar_anim: 1.0,
            tab_transition_anim: 1.0,
            settings_section_anim: 1.0,
            composer_send_anim: 0.0,
            typing_bubble_anim: 0.0,
            voice_rec_locked: false,
            dismissed_composer_preview_url: None,
            timeline_scroll_rel_y: 1.0,
            timeline_viewport_h: 640.0,
            timeline_content_h: 640.0,
            sticky_date_label: None,
            sticky_date_anim: 0.0,
            sticky_date_hold: 0.0,
            chat_list_scroll_y: 0.0,
            chat_list_viewport_h: 680.0,
            channel_directory_query: String::new(),
            directory_channels: Vec::new(),
            channel_insights: HashMap::new(),
            channel_admin_invite_draft: String::new(),
            sticker_pack_draft: String::new(),
            group_reported_messages: HashMap::new(),
            share_history_on_add: false,
            own_username_draft: String::new(),
            username_status: None,
            privacy_disallow_draft: String::new(),
            biz_cover_id_draft: String::new(),
            biz_cover_token_draft: String::new(),
            biz_cart: Vec::new(),
            biz_categories: Vec::new(),
            biz_cat_query_draft: String::new(),
            biz_short_links: Vec::new(),
            biz_ai_autoreply_enabled: false,
            call_video_orientation: 0,
            community_subgroups: HashMap::new(),
            file_drag_hovering: false,
            removed_groups: HashSet::new(),
            was_minimized: false,
            voice_transcripts,
            auto_replied_chats: HashSet::new(),
            biz_schedule_days: [true, true, true, true, true, false, false],
            biz_schedule_open_draft: "09:00".to_string(),
            biz_schedule_close_draft: "18:00".to_string(),
            biz_schedule_24h: false,
            biz_schedule_note_draft: String::new(),
            biz_prod_name_draft: String::new(),
            biz_prod_price_draft: String::new(),
            biz_prod_currency_draft: "USD".to_string(),
            biz_prod_desc_draft: String::new(),
            biz_prod_url_draft: String::new(),
            whisper_cli_draft,
            saved_contacts,
            expanded_messages: HashSet::new(),
            viewed_status_ids: HashSet::new(),
        };
        let boot_task = Task::batch([
            Task::done(UiMsg::CompleteDeferredBoot),
            Task::perform(
                async move {
                    tokio::task::spawn_blocking(move || {
                        let stickers = load_saved_stickers(&stickers_dir_bg);
                        let input_devs = audio_engine::list_input_devices();
                        let output_devs = audio_engine::list_output_devices();
                        let wp_bytes = (!custom_bg_path_bg.trim().is_empty())
                            .then(|| std::fs::read(&custom_bg_path_bg).ok())
                            .flatten();
                        (stickers, input_devs, output_devs, wp_bytes)
                    })
                    .await
                    .unwrap_or_else(|_| (Vec::new(), Vec::new(), Vec::new(), None))
                },
                |(stickers, input_devs, output_devs, wp_bytes)| UiMsg::BackgroundBootLoaded {
                    stickers,
                    input_devs,
                    output_devs,
                    wp_bytes,
                },
            ),
        ]);
        (app, boot_task)
    }

    pub fn theme(&self) -> Theme {
        match self.settings.theme {
            AppTheme::Dark => Theme::Dark,
            AppTheme::Light => Theme::Light,
        }
    }

    fn palette(&self) -> Palette {
        Palette::for_theme(
            self.settings.theme,
            self.settings.palette_style,
            self.settings.wallpaper,
        )
        .with_custom_bg_hex(&self.settings.custom_bg_color)
    }

    /// True when the window is narrow or rotated into portrait orientation.
    fn is_compact_viewport(&self) -> bool {
        self.win_w < 780.0 || (self.win_h > self.win_w && self.win_w < 900.0)
    }

    fn sidebar_width_px(&self) -> f32 {
        let pref = f32::from(self.settings.sidebar_width.clamp(280, 520));
        if self.win_w >= 1140.0 {
            pref
        } else {
            pref.min(300.0)
        }
    }

    /// Builds the chat/welcome background stack: optional custom wallpaper (`ContentFit::Cover`),
    /// optional contrast dimming scrim, and optional cached 16-motif GPU doodle layer.
    fn push_background_layers<'a>(
        &'a self,
        pal: Palette,
        layers: &mut Vec<Element<'a, UiMsg>>,
    ) {
        if let Some(handle) = &self.custom_wallpaper_handle {
            layers.push(
                image(handle.clone())
                    .content_fit(ContentFit::Cover)
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .into(),
            );
            if self.settings.custom_bg_dim > 0 {
                let alpha = (f32::from(self.settings.custom_bg_dim) / 100.0).clamp(0.0, 0.85);
                let scrim_rgb = if self.settings.theme == AppTheme::Dark {
                    Color::from_rgba(0.0, 0.0, 0.0, alpha)
                } else {
                    Color::from_rgba(1.0, 1.0, 1.0, alpha * 0.82)
                };
                layers.push(
                    container(text(""))
                        .width(Length::Fill)
                        .height(Length::Fill)
                        .style(move |_| container::Style {
                            background: Some(Background::Color(scrim_rgb)),
                            ..Default::default()
                        })
                        .into(),
                );
            }
        }
        if self.settings.show_doodles {
            layers.push(canvas_fx::doodle_wallpaper(pal.doodle_ink, &self.doodle_cache));
        }
    }

    fn cache_media_handle(&mut self, path: PathBuf, handle: image::Handle) {
        if self.media_handles.contains_key(&path) {
            self.media_handles.insert(path, handle);
            return;
        }
        while self.media_lru.len() >= MAX_CACHED_MEDIA_THUMBS {
            if let Some(evicted) = self.media_lru.pop_front() {
                self.media_handles.remove(&evicted);
                self.blurred_media.remove(&evicted);
            }
        }
        self.media_lru.push_back(path.clone());
        self.media_handles.insert(path, handle);
    }

    /// Returns WhatsApp Web's bottom restriction banner text when the user cannot send
    /// messages in the given chat (removed/left group or admin-only announcement group).
    fn group_compose_restriction(&self, chat_jid: &Jid) -> Option<&'static str> {
        let jid_s = chat_jid.as_str();
        if !jid_s.ends_with("@g.us") {
            return None;
        }
        if self.removed_groups.contains(jid_s) {
            return Some("You can't send messages to this group because you're no longer a participant.");
        }
        if let Some(info) = self.group_info_cache.get(jid_s) {
            if !info.i_am_participant {
                return Some("You can't send messages to this group because you're no longer a participant.");
            }
            if info.is_announcement && !info.i_am_admin {
                return Some("Only admins can send messages");
            }
        }
        None
    }

    /// Resolves a media path even if the app data directory was migrated from `wa-native-rust`
    /// to `RustWisp` (or moved across profiles) by falling back to `self.media_dir/<file_name>`.
    fn resolve_media_path(&self, path: &Path) -> PathBuf {
        if path.exists() {
            return path.to_path_buf();
        }
        if let Some(fname) = path.file_name() {
            let candidate = self.media_dir.join(fname);
            if candidate.exists() {
                return candidate;
            }
        }
        path.to_path_buf()
    }

    fn ensure_media_loaded(&mut self, path: &Path) {
        let is_mp4 = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|s| s.eq_ignore_ascii_case("mp4"));
        if is_mp4 {
            return;
        }
        let resolved = self.resolve_media_path(path);
        self.anim_cache.ensure_loaded_with_key(path, &resolved);
        let need_sharp = !self.media_handles.contains_key(path);
        let need_blur = self.privacy_blur.enabled && !self.blurred_media.contains_key(path);
        if !need_sharp && !need_blur {
            return;
        }
        if let Ok(bytes) = std::fs::read(&resolved) {
            if !bytes.is_empty() {
                if need_blur {
                    let sigma = self.privacy_blur.strength.image_sigma();
                    if let Some((w, h, rgba)) = media_cache::gaussian_blur_media_bytes(&bytes, sigma) {
                        self.blurred_media
                            .insert(path.to_path_buf(), image::Handle::from_rgba(w, h, rgba));
                    }
                }
                if need_sharp {
                    // Downscale chat bubble previews to <= 480px so 4K photos don't consume 48 MB GPU RAM each.
                    let handle = if let Some((w, h, rgba)) =
                        media_cache::downscaled_preview_rgba(&bytes, 480)
                    {
                        image::Handle::from_rgba(w, h, rgba)
                    } else {
                        image::Handle::from_bytes(bytes)
                    };
                    self.cache_media_handle(path.to_path_buf(), handle);
                }
            }
        }
    }

    fn warm_media_handles_for_messages(&mut self) {
        // Warm only the most recent 16 messages (never the full gallery) to keep GPU texture memory minimal.
        let skip = self.messages.len().saturating_sub(16);
        let paths: Vec<PathBuf> = self
            .messages
            .iter()
            .skip(skip)
            .filter_map(|m| m.media.as_ref())
            .filter(|att| {
                matches!(
                    att.kind,
                    MediaKind::Image | MediaKind::Sticker | MediaKind::Gif | MediaKind::Video
                ) || att.thumb_path.is_some()
            })
            .filter_map(|att| att.preview_path().map(Path::to_path_buf))
            .collect();
        for path in paths {
            self.ensure_media_loaded(&path);
        }
        // Stream-animate downloaded MP4 GIFs inline (strictly capped at 3 lightweight slots).
        let gif_mp4s: Vec<PathBuf> = self
            .messages
            .iter()
            .rev()
            .take(24)
            .filter_map(|m| m.media.as_ref())
            .filter(|att| att.kind == MediaKind::Gif)
            .filter_map(|att| att.local_path.clone())
            .collect();
        for gp in gif_mp4s {
            self.anim_cache.ensure_loaded(&gp);
        }
        // Auto-download missing stickers in the visible chat so they render as previews instead of placeholders.
        if self.status == LinkStatus::Connected {
            let missing_stickers: Vec<(Jid, MessageId, Option<String>, Option<String>, String, bool)> = self
                .messages
                .iter()
                .rev()
                .take(30)
                .filter_map(|m| {
                    let att = m.media.as_ref()?;
                    if att.kind == MediaKind::Sticker && att.local_path.is_none() {
                        Some((
                            m.chat_jid.clone(),
                            m.id.clone(),
                            att.mime_type.clone(),
                            att.file_name.clone(),
                            m.sender.clone(),
                            matches!(m.direction, MessageDirection::Outgoing),
                        ))
                    } else {
                        None
                    }
                })
                .take(12)
                .collect();
            for (cj, mid, mime_type, file_name, sender, from_me) in missing_stickers {
                let _ = self.cmd_tx.try_send(WaCommand::DownloadMedia {
                    chat_jid: cj,
                    message_id: mid,
                    kind: MediaKind::Sticker,
                    mime_type,
                    file_name,
                    sender_jid: Some(sender),
                    from_me,
                    view_once_meta: None,
                });
            }
        }
    }

    fn has_any_live_motion(&self) -> bool {
        if self.window_hidden || self.settings.reduced_motion {
            return false;
        }
        if self.voice_recorder.is_some() {
            return true;
        }
        if self.active_audio_player.as_ref().is_some_and(|p| p.is_playing()) {
            return true;
        }
        if self.active_video_player.as_ref().is_some_and(|v| v.playing) {
            return true;
        }
        if self.story_video_player.as_ref().is_some_and(|v| v.playing) {
            return true;
        }
        if self.story_viewer_idx.is_some() && !self.story_paused {
            return true;
        }
        if self.file_preview.as_ref().is_some_and(|fp| {
            matches!(fp.content, crate::file_preview::FilePreviewContent::Pdf { loading: true, .. })
        }) {
            return true;
        }
        if self.active_tab == SidebarTab::Chats && self.anim_cache.has_any_animated() {
            return true;
        }
        // Only animate typing dots when the CURRENTLY VISIBLE chat has an active peer typing.
        let Some(active_jid) = self.selected_jid.as_ref() else {
            return false;
        };
        if self.active_tab != SidebarTab::Chats {
            return false;
        }
        let now = now_unix_secs();
        self.presence_by_jid.get(active_jid.as_str()).is_some_and(|p| {
            p.activity != ChatActivityKind::Idle
                && p.activity_updated_at
                    .is_some_and(|ts| now.saturating_sub(ts) < TYPING_EXPIRY_SECS)
        })
    }

    fn is_animating(&self) -> bool {
        if self.window_hidden {
            return false;
        }
        if self.settings.reduced_motion {
            return self.highlighted_msg.is_some();
        }
        let menu_target = if self.show_chat_menu { 1.0 } else { 0.0 };
        let header_target = if self.show_header_menu { 1.0 } else { 0.0 };
        let attach_target = if self.show_attach_menu { 1.0 } else { 0.0 };
        let picker_target = if self.show_picker { 1.0 } else { 0.0 };
        let drawer_target = if self.right_drawer != RightDrawerMode::Closed { 1.0 } else { 0.0 };
        let fab_target = if self.show_scroll_fab { 1.0 } else { 0.0 };
        let send_target = if self.composer.text().trim().is_empty() { 0.0 } else { 1.0 };
        let typing_target = if self.active_chat_has_typing() { 1.0_f32 } else { 0.0_f32 };
        let sticky_target = if self.sticky_date_hold > 0.0 { 1.0 } else { 0.0 };
        let lb_target = if self.lightbox.is_some() { 1.0 } else { 0.0 };
        (self.menu_anim - menu_target).abs() > 0.01_f32
            || (self.header_menu_anim - header_target).abs() > 0.01_f32
            || (self.attach_anim - attach_target).abs() > 0.01_f32
            || (self.picker_anim - picker_target).abs() > 0.01_f32
            || (self.right_drawer_anim - drawer_target).abs() > 0.01_f32
            || (self.fab_anim - fab_target).abs() > 0.01_f32
            || (self.composer_send_anim - send_target).abs() > 0.01_f32
            || (self.typing_bubble_anim - typing_target).abs() > 0.01_f32
            || (self.tab_transition_anim - 1.0_f32).abs() > 0.01_f32
            || (self.settings_section_anim - 1.0_f32).abs() > 0.01_f32
            || (self.hover_bar_anim - 1.0_f32).abs() > 0.01_f32
            || (self.sticky_date_anim - sticky_target).abs() > 0.01_f32
            || self.sticky_date_hold > 0.0_f32
            || (self.lightbox_anim - lb_target).abs() > 0.01_f32
            || !self.msg_entrance_anims.is_empty()
            || !self.reaction_anims.is_empty()
            || !self.tick_read_anims.is_empty()
            || self.dragging_call_pip
            || self.highlighted_msg.is_some()
            || self.story_viewer_idx.is_some() && !self.story_paused
            || self.active_audio_player.as_ref().is_some_and(|p| p.is_playing())
            || self.voice_recorder.is_some()
    }

    pub fn subscription(&self) -> Subscription<UiMsg> {
        let rx = Arc::clone(&self.event_rx);
        let worker_gen = self.wa_worker_gen;
        let wa_sub = Subscription::run_with_id(
            ("whatsapp-events", worker_gen),
            iced::futures::stream::unfold(rx, |rx| async move {
                let ev = {
                    let mut guard = rx.lock().await;
                    guard.recv().await
                };
                ev.map(|ev| (UiMsg::WaEvent(ev), rx))
            }),
        );

        let tray_rx = Arc::clone(&self.tray.rx);
        let tray_sub = Subscription::run_with_id(
            "system-tray-events",
            iced::futures::stream::unfold(tray_rx, |rx| async move {
                let act = {
                    let mut guard = rx.lock().await;
                    guard.recv().await
                };
                act.map(|a| (UiMsg::TrayEvent(a), rx))
            }),
        );

        let close_sub = window::close_requests().map(UiMsg::WindowCloseRequested);

        let key_sub = keyboard::on_key_press(|key, modifiers| match key {
            Key::Named(Named::Escape) => Some(UiMsg::EscapePressed),
            Key::Named(Named::ArrowLeft) if !modifiers.command() && !modifiers.alt() => {
                Some(UiMsg::StepLightbox(-1))
            }
            Key::Named(Named::ArrowRight) if !modifiers.command() && !modifiers.alt() => {
                Some(UiMsg::StepLightbox(1))
            }
            Key::Character(ref ch) if modifiers.command() && (ch.as_str() == "+" || ch.as_str() == "=") => {
                Some(UiMsg::ZoomLightbox(25))
            }
            Key::Character(ref ch) if modifiers.command() && ch.as_str() == "-" => {
                Some(UiMsg::ZoomLightbox(-25))
            }
            Key::Character(ref ch) if modifiers.command() && ch.as_str() == "0" => {
                Some(UiMsg::ZoomLightbox(0))
            }
            Key::Named(Named::Tab) if modifiers.command() && modifiers.shift() => {
                Some(UiMsg::CycleChat(-1))
            }
            Key::Named(Named::Tab) if modifiers.command() => Some(UiMsg::CycleChat(1)),
            Key::Character(ref ch) if modifiers.command() && ch.as_str() == "," => {
                Some(UiMsg::SelectTab(SidebarTab::Settings))
            }
            Key::Character(ref ch) if modifiers.command() && ch.eq_ignore_ascii_case("f") => {
                Some(UiMsg::SetRightDrawer(RightDrawerMode::InChatSearch))
            }
            Key::Character(ref ch) if modifiers.command() && ch.eq_ignore_ascii_case("k") => {
                Some(UiMsg::ToggleGlobalSearch)
            }
            Key::Character(ref ch) if modifiers.command() && ch.eq_ignore_ascii_case("n") => {
                Some(UiMsg::ToggleNewChat)
            }
            Key::Character(ref ch) if modifiers.command() && ch.eq_ignore_ascii_case("l") => {
                Some(UiMsg::LockNow)
            }
            Key::Character(ref ch)
                if modifiers.command() && modifiers.shift() && ch.eq_ignore_ascii_case("m") =>
            {
                Some(UiMsg::QuickMuteActiveChat)
            }
            Key::Character(ref ch)
                if modifiers.command() && modifiers.shift() && ch.eq_ignore_ascii_case("e") =>
            {
                Some(UiMsg::QuickArchiveActiveChat)
            }
            Key::Character(ref ch)
                if modifiers.command() && modifiers.shift() && ch.eq_ignore_ascii_case("p") =>
            {
                Some(UiMsg::QuickPinActiveChat)
            }
            Key::Character(ref ch)
                if modifiers.command() && modifiers.shift() && ch.eq_ignore_ascii_case("u") =>
            {
                Some(UiMsg::MarkAllRead)
            }
            Key::Character(ref ch)
                if modifiers.command() && modifiers.shift() && ch.eq_ignore_ascii_case("b") =>
            {
                Some(UiMsg::TogglePrivacyBlurField(PrivacyBlurField::Master))
            }
            Key::Character(ref ch)
                if modifiers.command() && !modifiers.shift() && ch.eq_ignore_ascii_case("v") =>
            {
                Some(UiMsg::PasteClipboardImageOnly)
            }
            _ => None,
        });

        let drop_sub = event::listen_with(|ev, _status, _id| match ev {
            iced::Event::Window(window::Event::FileHovered(_)) => {
                Some(UiMsg::FileHoverChanged(true))
            }
            iced::Event::Window(window::Event::FilesHoveredLeft) => {
                Some(UiMsg::FileHoverChanged(false))
            }
            iced::Event::Window(window::Event::FileDropped(path)) => {
                Some(UiMsg::FileDropped(path))
            }
            iced::Event::Mouse(mouse::Event::WheelScrolled { delta }) => {
                let dy = match delta {
                    mouse::ScrollDelta::Lines { y, .. } => y,
                    mouse::ScrollDelta::Pixels { y, .. } => y / 28.0,
                };
                if dy.abs() > 0.01 {
                    Some(UiMsg::LightboxWheelZoom(dy))
                } else {
                    None
                }
            }
            iced::Event::Mouse(mouse::Event::CursorMoved { position }) => {
                CURSOR_X_BITS.store(position.x.to_bits(), Ordering::Relaxed);
                CURSOR_Y_BITS.store(position.y.to_bits(), Ordering::Relaxed);
                None
            }
            iced::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left)) => {
                Some(UiMsg::StopSidebarResize)
            }
            iced::Event::Window(window::Event::Resized(size)) => {
                if size.width >= 100.0 && size.height >= 100.0 {
                    WIN_W_BITS.store(size.width.to_bits(), Ordering::Relaxed);
                    WIN_H_BITS.store(size.height.to_bits(), Ordering::Relaxed);
                }
                Some(UiMsg::WindowResized(size.width, size.height))
            }
            _ => None,
        });

        let mut subs = vec![wa_sub, tray_sub, close_sub, key_sub, drop_sub];
        if self.settings.app_lock_enabled && self.settings.app_lock_timeout.as_secs().is_some() && !self.locked {
            subs.push(
                iced::time::every(std::time::Duration::from_secs(60)).map(|_| UiMsg::IdleCheck),
            );
        }
        if self.is_animating() {
            subs.push(window::frames().map(UiMsg::Tick));
        }
        if self.has_any_live_motion() {
            subs.push(
                iced::time::every(std::time::Duration::from_millis(60))
                    .map(|_| UiMsg::MotionPulse),
            );
        }
        // Refresh live active-call duration clock at 1 Hz only while a VoIP call is in progress.
        if self.active_call.is_some() || self.incoming_call.is_some() {
            subs.push(
                iced::time::every(std::time::Duration::from_secs(1)).map(|_| UiMsg::MotionPulse),
            );
        }
        Subscription::batch(subs)
    }

    fn request_missing_avatars(&mut self) {
        if self.status != LinkStatus::Connected {
            return;
        }
        let mut batch = Vec::new();
        for c in self.chats.iter().take(40) {
            let key = c.jid.as_str().to_string();
            if !self.avatar_requested.contains(&key) && self.avatars.len() < MAX_CACHED_AVATARS {
                self.avatar_requested.insert(key.clone());
                batch.push(key);
                if batch.len() >= 20 {
                    break;
                }
            }
        }
        if !batch.is_empty() {
            let _ = self.cmd_tx.try_send(WaCommand::FetchAvatarsBatch { jids: batch });
        }
        self.request_missing_lids();
    }

    fn request_missing_sender_avatars(&mut self) {
        if self.status != LinkStatus::Connected {
            return;
        }
        let mut batch = Vec::new();
        for m in self.messages.iter().rev().take(40) {
            if matches!(m.direction, MessageDirection::Outgoing) {
                continue;
            }
            let user = formatting::strip_jid_user(&m.sender).to_string();
            if user.is_empty() || user == "You" {
                continue;
            }
            let target_jid = if let Some((pn, _)) = self.contact_directory.get(&user) {
                if !pn.is_empty() {
                    format!("{pn}@s.whatsapp.net")
                } else if m.sender.contains('@') {
                    m.sender.clone()
                } else {
                    continue;
                }
            } else if m.sender.contains('@') {
                m.sender.clone()
            } else if user.chars().all(|c| c.is_ascii_digit()) && (8..=15).contains(&user.len()) {
                format!("{user}@s.whatsapp.net")
            } else {
                continue;
            };
            if !self.avatar_requested.contains(&target_jid)
                && !self.avatars.contains_key(&target_jid)
                && !self.avatars.contains_key(&user)
                && self.avatars.len() < MAX_CACHED_AVATARS
            {
                self.avatar_requested.insert(target_jid.clone());
                batch.push(target_jid);
                if batch.len() >= 16 {
                    break;
                }
            }
        }
        if !batch.is_empty() {
            let _ = self.cmd_tx.try_send(WaCommand::FetchAvatarsBatch { jids: batch });
        }
    }

    fn lookup_avatar(&self, key: &str) -> Option<&image::Handle> {
        if let Some(h) = self.avatars.get(key) {
            return Some(h);
        }
        let user = formatting::strip_jid_user(key);
        if let Some(h) = self.avatars.get(user) {
            return Some(h);
        }
        if let Some((pn, _)) = self.contact_directory.get(user) {
            if !pn.is_empty() {
                if let Some(h) = self.avatars.get(pn.as_str()) {
                    return Some(h);
                }
                let pn_jid = format!("{pn}@s.whatsapp.net");
                if let Some(h) = self.avatars.get(&pn_jid) {
                    return Some(h);
                }
            }
        }
        // Reverse PN -> LID avatar lookup (covers avatars cached under LID when sender uses PN or vice versa).
        for (lid_k, (mapped_pn, _)) in &self.contact_directory {
            if mapped_pn == user {
                if let Some(h) = self.avatars.get(lid_k.as_str()) {
                    return Some(h);
                }
            }
        }
        None
    }

    fn request_missing_lids(&mut self) {
        if self.status != LinkStatus::Connected {
            return;
        }
        // Resolve any @lid chats whose phone number is still missing.
        for c in &self.chats {
            if c.jid.as_str().ends_with("@lid") {
                let user = c.jid.as_str().split('@').next().unwrap_or("").to_string();
                let has_phone = self
                    .contact_directory
                    .get(&user)
                    .is_some_and(|(pn, _)| !pn.is_empty());
                if !has_phone && self.lid_requested.insert(user.clone()) {
                    let _ = self.cmd_tx.try_send(WaCommand::ResolveLid {
                        jid: c.jid.as_str().to_string(),
                    });
                }
            }
        }
        // Resolve any @lid call log entries so Calls tab never displays raw LID integers.
        let mut call_avatar_batch = Vec::new();
        for st in self.status_updates.iter().take(40) {
            let user = formatting::strip_jid_user(&st.sender_jid).to_string();
            if user.is_empty() {
                continue;
            }
            if st.sender_jid.ends_with("@lid") {
                let has_phone = self
                    .contact_directory
                    .get(&user)
                    .is_some_and(|(pn, _)| !pn.is_empty());
                if !has_phone && self.lid_requested.insert(user.clone()) {
                    let _ = self.cmd_tx.try_send(WaCommand::ResolveLid {
                        jid: st.sender_jid.clone(),
                    });
                }
            }
            if !self.avatar_requested.contains(&st.sender_jid)
                && self.lookup_avatar(&st.sender_jid).is_none()
                && self.avatars.len() < MAX_CACHED_AVATARS
            {
                self.avatar_requested.insert(st.sender_jid.clone());
                call_avatar_batch.push(st.sender_jid.clone());
            }
        }
        for call in self.call_logs.iter().take(40) {
            let user = formatting::strip_jid_user(&call.peer_jid).to_string();
            if call.peer_jid.ends_with("@lid")
                || (user.len() >= 14 && user.chars().all(|ch| ch.is_ascii_digit()))
            {
                let has_phone = self
                    .contact_directory
                    .get(&user)
                    .is_some_and(|(pn, _)| !pn.is_empty());
                if !has_phone && !user.is_empty() && self.lid_requested.insert(user.clone()) {
                    let _ = self.cmd_tx.try_send(WaCommand::ResolveLid { jid: user });
                }
            }
            if !self.avatar_requested.contains(&call.peer_jid)
                && !self.avatars.contains_key(&call.peer_jid)
                && self.avatars.len() < MAX_CACHED_AVATARS
            {
                self.avatar_requested.insert(call.peer_jid.clone());
                call_avatar_batch.push(call.peer_jid.clone());
            }
        }
        if !call_avatar_batch.is_empty() {
            let _ = self.cmd_tx.try_send(WaCommand::FetchAvatarsBatch { jids: call_avatar_batch });
        }
        // Resolve any numeric @<lid> mentions inside currently loaded messages.
        for m in &self.messages {
            // Also resolve @lid message senders (e.g. historical group messages stored with raw LIDs).
            if !matches!(m.direction, MessageDirection::Outgoing) {
                let s_user = formatting::strip_jid_user(&m.sender).to_string();
                if (m.sender.ends_with("@lid") || (s_user.len() >= 14 && s_user.chars().all(|c| c.is_ascii_digit())))
                    && !s_user.is_empty()
                {
                    let has_alias = self
                        .contact_directory
                        .get(&s_user)
                        .is_some_and(|(pn, name)| !pn.is_empty() || !name.is_empty());
                    if !has_alias && self.lid_requested.insert(s_user.clone()) {
                        let _ = self.cmd_tx.try_send(WaCommand::ResolveLid { jid: s_user });
                    }
                }
            }
            for mention_id in formatting::extract_numeric_mentions(&m.body) {
                let has_alias = self
                    .contact_directory
                    .get(&mention_id)
                    .is_some_and(|(pn, name)| !pn.is_empty() || !name.is_empty());
                if !has_alias && self.lid_requested.insert(mention_id.clone()) {
                    let _ = self.cmd_tx.try_send(WaCommand::ResolveLid { jid: mention_id });
                }
            }
        }
    }

    /// Resolves a contact/chat display name using saved names, push names, LID->PN directory, and E.164 formatting.
    fn resolve_display_name(&self, raw_name: &str, jid: &str) -> String {
        let user = jid
            .split('@')
            .next()
            .unwrap_or(jid)
            .split(':')
            .next()
            .unwrap_or(jid);
        // Priority 1: Address-book saved contact name (always beats push name and redacted phone masks).
        if let Some(saved) = self.lookup_saved_contact_name(user) {
            return saved;
        }
        // If we already have a real non-numeric name (not just the raw JID/LID digits), prefer it.
        let cleaned_raw = raw_name
            .split('@')
            .next()
            .unwrap_or(raw_name)
            .split(':')
            .next()
            .unwrap_or(raw_name)
            .trim();
        let raw_is_masked_or_phone = cleaned_raw.contains('·')
            || cleaned_raw.contains('•')
            || cleaned_raw.starts_with('+')
            || cleaned_raw
                .chars()
                .all(|c| c.is_ascii_digit() || c == ' ' || c == '-' || c == '+' || c == '(' || c == ')');
        let raw_is_just_id = cleaned_raw.is_empty()
            || cleaned_raw == user
            || raw_is_masked_or_phone;
        if !raw_is_just_id {
            return cleaned_raw.to_string();
        }
        if let Some((pn, dir_name)) = self.contact_directory.get(user) {
            if !dir_name.is_empty()
                && !dir_name.contains('·')
                && !dir_name.contains('•')
                && !dir_name.chars().all(|c| c.is_ascii_digit())
            {
                return dir_name.clone();
            }
            if !pn.is_empty() {
                if let Some(saved) = self.saved_contacts.get(pn.as_str()) {
                    return saved.clone();
                }
                if let Some((_, pn_name)) = self.contact_directory.get(pn) {
                    if !pn_name.is_empty()
                        && !pn_name.contains('·')
                        && !pn_name.contains('•')
                        && !pn_name.chars().all(|c| c.is_ascii_digit())
                    {
                        return pn_name.clone();
                    }
                }
                for c in &self.chats {
                    let cu = formatting::strip_jid_user(c.jid.as_str());
                    if cu == pn.as_str()
                        && !c.name.is_empty()
                        && !c.name.contains('@')
                        && !c.name.contains('·')
                        && !c.name.contains('•')
                        && !c.name.starts_with('+')
                        && !c.name.chars().all(|ch| ch.is_ascii_digit())
                    {
                        return c.name.clone();
                    }
                }
                return format_e164_digits(pn);
            }
        }
        // Reverse PN -> LID pushname lookup when pushname arrived on LID but message sender is PN.
        for (_, (mapped_pn, lid_name)) in &self.contact_directory {
            if mapped_pn == user
                && !lid_name.is_empty()
                && !lid_name.contains('·')
                && !lid_name.contains('•')
                && !lid_name.chars().all(|c| c.is_ascii_digit())
            {
                return lid_name.clone();
            }
        }
        clean_display_name(raw_name, jid)
    }

    fn lookup_saved_contact_name(&self, user: &str) -> Option<String> {
        if user.is_empty() {
            return None;
        }
        if let Some(saved) = self.saved_contacts.get(user) {
            if !saved.trim().is_empty() {
                return Some(saved.clone());
            }
        }
        if let Some((pn, _)) = self.contact_directory.get(user) {
            if !pn.is_empty() {
                if let Some(saved) = self.saved_contacts.get(pn.as_str()) {
                    if !saved.trim().is_empty() {
                        return Some(saved.clone());
                    }
                }
            }
        }
        for (lid_k, (mapped_pn, _)) in &self.contact_directory {
            if mapped_pn == user {
                if let Some(saved) = self.saved_contacts.get(lid_k.as_str()) {
                    if !saved.trim().is_empty() {
                        return Some(saved.clone());
                    }
                }
            }
        }
        None
    }

    fn is_own_jid(&self, raw: &str) -> bool {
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
            if let Some((pn, _)) = self.contact_directory.get(u) {
                if !pn.is_empty() && pn == own_u {
                    return true;
                }
            }
        }
        false
    }

    fn open_video_for_selected_status(&mut self) {
        let target = self.selected_status_id.as_deref().and_then(|id| {
            let st = self.status_updates.iter().find(|s| s.id == id)?;
            let att = st.media.as_ref()?;
            if att.kind == MediaKind::Video {
                att.local_path
                    .as_ref()
                    .map(|p| (format!("status_{id}"), self.resolve_media_path(p)))
            } else {
                None
            }
        });
        if let Some((vid_id, path)) = target {
            let already = self
                .active_video_player
                .as_ref()
                .is_some_and(|vp| vp.id == vid_id);
            if !already {
                self.active_video_player = None;
                if let Ok(vp) = InlineVideoPlayer::open_with_audio(
                    vid_id,
                    path,
                    false,
                    1280,
                    &self.settings.audio_output_device,
                    false,
                ) {
                    self.active_video_player = Some(vp);
                }
            }
        } else if self
            .active_video_player
            .as_ref()
            .is_some_and(|vp| vp.id.starts_with("status_"))
        {
            self.active_video_player = None;
        }
    }

    /// Resolves a JID (including `@lid`) to a formatted phone number when known.
    fn resolve_phone_subtitle(&self, jid: &str) -> String {
        let user = jid
            .split('@')
            .next()
            .unwrap_or(jid)
            .split(':')
            .next()
            .unwrap_or(jid);
        if let Some((pn, _)) = self.contact_directory.get(user) {
            if !pn.is_empty() {
                return format_e164_digits(pn);
            }
        }
        format_phone_jid(jid)
    }

    /// Formats a WhatsApp Web-style group sender header: `("~ PushName", Some("+62 ..."))` when
    /// both username/push name and phone number are known (matching `~ Name +62 882-7451-1187`).
    fn resolve_group_sender_header(&self, sender_jid: &str) -> (String, Option<String>) {
        if sender_jid == "You" {
            return ("You".to_string(), None);
        }
        let user = formatting::strip_jid_user(sender_jid);
        if let Some(ref own) = self.own_jid {
            if !own.is_empty() && user == formatting::strip_jid_user(own) {
                return ("You".to_string(), None);
            }
        }
        // Saved address-book contacts show ONLY their saved name (no `~` and no phone number).
        if let Some(saved) = self.lookup_saved_contact_name(user) {
            return (saved, None);
        }
        let display = self.resolve_display_name(sender_jid, sender_jid);
        let phone = self.resolve_phone_subtitle(sender_jid);
        let display_is_phone_like = display.starts_with('+')
            || display
                .chars()
                .all(|c| c.is_ascii_digit() || c == ' ' || c == '-' || c == '+');
        let phone_valid = phone.starts_with('+') && phone != display;
        if !display_is_phone_like && !display.trim().is_empty() {
            let tilde_name = if display.starts_with('~') {
                display
            } else {
                format!("~ {display}")
            };
            (tilde_name, phone_valid.then_some(phone))
        } else if phone_valid {
            (phone, None)
        } else {
            (display, None)
        }
    }

    fn active_chat_has_typing(&self) -> bool {
        let Some(active_jid) = self.selected_jid.as_ref() else {
            return false;
        };
        let now_ts = now_unix_secs();
        self.presence_by_jid.get(active_jid.as_str()).is_some_and(|p| {
            p.activity != ChatActivityKind::Idle
                && p.activity_updated_at
                    .is_some_and(|ts| now_ts.saturating_sub(ts) < TYPING_EXPIRY_SECS)
        })
    }

    /// Resolves `@<lid>` / `@<pn>` numeric tags inside message bodies to `@Name` or `@+Phone`.
    fn resolve_message_body(&self, body: &str) -> String {
        formatting::resolve_mentions_in_text(body, |id_str| {
            if let Some((pn, name)) = self.contact_directory.get(id_str) {
                if !name.is_empty() && !name.chars().all(|c| c.is_ascii_digit()) {
                    return Some(name.clone());
                }
                if !pn.is_empty() {
                    if let Some((_, pn_name)) = self.contact_directory.get(pn) {
                        if !pn_name.is_empty() && !pn_name.chars().all(|c| c.is_ascii_digit()) {
                            return Some(pn_name.clone());
                        }
                    }
                    return Some(format_e164_digits(pn));
                }
            }
            // Also check chat list names by matching phone/LID user prefix.
            for c in &self.chats {
                let cu = c.jid.as_str().split('@').next().unwrap_or("");
                if cu == id_str && !c.name.is_empty() && !c.name.chars().all(|ch| ch.is_ascii_digit()) {
                    return Some(c.name.clone());
                }
            }
            // Also check cached group participants (maps participant LID -> phone number/display).
            for g in self.group_info_cache.values() {
                for p in &g.participants {
                    if p.lid_user == id_str || formatting::strip_jid_user(&p.jid) == id_str {
                        if !p.phone_digits.is_empty() {
                            if let Some((_, pn_name)) = self.contact_directory.get(&p.phone_digits) {
                                if !pn_name.is_empty() && !pn_name.chars().all(|c| c.is_ascii_digit()) {
                                    return Some(pn_name.clone());
                                }
                            }
                            return Some(format_e164_digits(&p.phone_digits));
                        }
                    }
                }
            }
            // If it looks like a real international phone number (not a 14+ digit LID), format it.
            if (8..=13).contains(&id_str.len()) && id_str.chars().all(|c| c.is_ascii_digit()) {
                return Some(format_e164_digits(id_str));
            }
            None
        })
    }

    fn snap_timeline_bottom(&self) -> Task<UiMsg> {
        scrollable::snap_to(
            self.timeline_scroll_id.clone(),
            scrollable::RelativeOffset::END,
        )
    }

    /// Auto-scrolls the composer viewport to follow the active typing cursor while still allowing
    /// free manual mouse-wheel / scrollbar navigation across long drafts.
    fn auto_scroll_composer(&self) -> Task<UiMsg> {
        let (line, _col) = self.composer.cursor_position();
        let total = self.composer.line_count().max(1);
        let y = if total <= 1 || line + 1 >= total {
            1.0
        } else {
            (line as f32 / (total.saturating_sub(1).max(1)) as f32).clamp(0.0, 1.0)
        };
        scrollable::snap_to(
            self.composer_scroll_id.clone(),
            scrollable::RelativeOffset { x: 0.0, y },
        )
    }

    fn active_chat_ephemeral_secs(&self, chat_jid: &Jid) -> u32 {
        self.chats
            .iter()
            .find(|c| &c.jid == chat_jid)
            .map(|c| c.disappearing_secs)
            .unwrap_or(0)
    }

    /// Transforms human-typed `@DisplayName` mentions into WhatsApp wire protocol format:
    /// WhatsApp clients ONLY render blue clickable mentions & trigger mention notifications when
    /// the wire text literally contains `@<jid_user>` matching each entry in `ContextInfo.mentioned_jid`.
    fn prepare_outgoing_mentions(&self, chat_jid: &Jid, raw_body: &str) -> (String, Vec<String>) {
        if !raw_body.contains('@') {
            return (raw_body.to_string(), Vec::new());
        }
        let mut candidates: Vec<(String, String)> = self.pending_mentions.clone();
        if let Some(ginfo) = self.group_info_cache.get(chat_jid.as_str()) {
            for p in &ginfo.participants {
                let disp = self.resolve_display_name("", &p.jid);
                if !disp.is_empty() {
                    candidates.push((disp, p.jid.clone()));
                }
                let user = formatting::strip_jid_user(&p.jid).to_string();
                if !user.is_empty() {
                    candidates.push((user, p.jid.clone()));
                }
                if !p.phone_digits.is_empty() {
                    candidates.push((p.phone_digits.clone(), p.jid.clone()));
                    let formatted = formatting::format_e164_digits(&p.phone_digits);
                    if !formatted.is_empty() {
                        candidates.push((formatted, p.jid.clone()));
                    }
                }
            }
        }
        // Longest display name first so `@Dax Pro` is matched before `@Dax`.
        candidates.sort_by(|a, b| b.0.len().cmp(&a.0.len()));

        let mut wire_body = raw_body.to_string();
        let mut mentioned_jids: Vec<String> = Vec::new();

        for (display, jid) in candidates {
            if display.trim().is_empty() {
                continue;
            }
            let needle = format!("@{display}");
            let needle_lower = needle.to_lowercase();
            let user_part = formatting::strip_jid_user(&jid);
            if user_part.is_empty() {
                continue;
            }
            let replacement = format!("@{user_part}");
            let mut matched_here = false;
            // Case-insensitive replacement preserving surrounding text
            let mut search_from = 0usize;
            while search_from < wire_body.len() {
                let lower_slice = wire_body[search_from..].to_lowercase();
                let Some(rel_idx) = lower_slice.find(&needle_lower) else {
                    break;
                };
                let abs_start = search_from + rel_idx;
                let abs_end = abs_start + needle.len();
                if abs_end > wire_body.len()
                    || !wire_body.is_char_boundary(abs_start)
                    || !wire_body.is_char_boundary(abs_end)
                {
                    break;
                }
                // Ensure we are not matching in the middle of a longer identifier
                let after_ok = wire_body[abs_end..]
                    .chars()
                    .next()
                    .is_none_or(|c| !c.is_alphanumeric() && c != '_');
                if after_ok {
                    wire_body.replace_range(abs_start..abs_end, &replacement);
                    matched_here = true;
                    search_from = abs_start + replacement.len();
                } else {
                    search_from = abs_start + 1;
                }
            }
            if matched_here && !mentioned_jids.iter().any(|j| j == &jid) {
                mentioned_jids.push(jid);
            }
        }

        for digits in formatting::extract_numeric_mentions(&wire_body) {
            if !mentioned_jids.iter().any(|j| formatting::strip_jid_user(j) == digits) {
                let resolved_jid = if digits.len() >= 14 {
                    format!("{digits}@lid")
                } else {
                    format!("{digits}@s.whatsapp.net")
                };
                mentioned_jids.push(resolved_jid);
            }
        }
        (wire_body, mentioned_jids)
    }

    fn save_current_draft(&mut self) {
        if let Some(jid) = &self.selected_jid {
            let txt = self.composer.text();
            let trimmed = txt.trim_end_matches('\n').to_string();
            if trimmed.is_empty() {
                self.chat_drafts.remove(jid.as_str());
            } else {
                self.chat_drafts.insert(jid.as_str().to_string(), trimmed.clone());
            }
            let _ = self.store.save_draft(jid, &trimmed);
        }
    }

    pub fn update(&mut self, msg: UiMsg) -> Task<UiMsg> {
        if !matches!(
            msg,
            UiMsg::Tick(_)
                | UiMsg::MotionPulse
                | UiMsg::IdleCheck
                | UiMsg::WaEvent(_)
        ) {
            self.last_activity = Instant::now();
        }

        match msg {
            UiMsg::IdleCheck => {
                if self.settings.app_lock_enabled && !self.locked {
                    if let Some(limit) = self.settings.app_lock_timeout.as_secs() {
                        if self.last_activity.elapsed().as_secs() >= limit {
                            self.locked = true;
                            self.unlock_input.clear();
                            self.unlock_error = None;
                        }
                    }
                }
            }
            UiMsg::Tick(now) => {
                let dt = self
                    .last_frame
                    .map(|prev| now.saturating_duration_since(prev).as_secs_f32())
                    .unwrap_or(0.016)
                    .min(0.05);
                self.last_frame = Some(now);
                let speed = 6.2;
                self.motion_phase = (self.motion_phase + dt) % 60.0;

                self.menu_anim = step_toward(
                    self.menu_anim,
                    if self.show_chat_menu { 1.0 } else { 0.0 },
                    dt * speed,
                );
                self.header_menu_anim = step_toward(
                    self.header_menu_anim,
                    if self.show_header_menu { 1.0 } else { 0.0 },
                    dt * speed,
                );
                self.attach_anim = step_toward(
                    self.attach_anim,
                    if self.show_attach_menu { 1.0 } else { 0.0 },
                    dt * speed,
                );
                self.picker_anim = step_toward(
                    self.picker_anim,
                    if self.show_picker { 1.0 } else { 0.0 },
                    dt * speed,
                );
                self.right_drawer_anim = step_toward(
                    self.right_drawer_anim,
                    if self.right_drawer != RightDrawerMode::Closed { 1.0 } else { 0.0 },
                    dt * 5.2,
                );
                self.fab_anim = step_toward(
                    self.fab_anim,
                    if self.show_scroll_fab { 1.0 } else { 0.0 },
                    dt * 7.5,
                );
                let send_target = if self.composer.text().trim().is_empty() { 0.0 } else { 1.0 };
                self.composer_send_anim = step_toward(self.composer_send_anim, send_target, dt * 10.0);
                let typing_target = if self.active_chat_has_typing() { 1.0_f32 } else { 0.0_f32 };
                self.typing_bubble_anim = step_toward(self.typing_bubble_anim, typing_target, dt * 7.5);
                self.tab_transition_anim = step_toward(self.tab_transition_anim, 1.0, dt * 7.2);
                self.settings_section_anim = step_toward(self.settings_section_anim, 1.0, dt * 7.2);
                self.hover_bar_anim = step_toward(self.hover_bar_anim, 1.0, dt * 9.0);
                self.lightbox_anim = step_toward(
                    self.lightbox_anim,
                    if self.lightbox.is_some() { 1.0 } else { 0.0 },
                    dt * 8.5,
                );
                if self.sticky_date_hold > 0.0 {
                    self.sticky_date_hold = (self.sticky_date_hold - dt).max(0.0);
                }
                self.sticky_date_anim = step_toward(
                    self.sticky_date_anim,
                    if self.sticky_date_hold > 0.0 { 1.0 } else { 0.0 },
                    dt * 6.5,
                );
                if self.sticky_date_anim <= 0.01_f32 && self.sticky_date_hold <= 0.0_f32 {
                    self.sticky_date_label = None;
                }
                self.msg_entrance_anims.retain(|_, v| {
                    *v = (*v + dt * 5.2).min(1.0);
                    *v < 1.0
                });
                self.reaction_anims.retain(|_, (_, v)| {
                    *v = (*v + dt * 2.4).min(1.0);
                    *v < 1.0
                });
                self.tick_read_anims.retain(|_, v| {
                    *v = (*v + dt * 3.8).min(1.0);
                    *v < 1.0
                });
                if self.dragging_call_pip {
                    let (cx, cy) = last_cursor_pos();
                    let max_x = (self.win_w - 312.0).max(16.0);
                    let max_y = (self.win_h - 140.0).max(16.0);
                    self.call_pip_pos = (
                        (cx - 148.0).clamp(12.0, max_x),
                        (cy - 20.0).clamp(12.0, max_y),
                    );
                }
                if let Some((mid, rem)) = self.highlighted_msg.take() {
                    let next = rem - dt;
                    if next > 0.0 {
                        self.highlighted_msg = Some((mid, next));
                    }
                }
                if self.resizing_sidebar {
                    let (cx, _) = last_cursor_pos();
                    let next_w = ((cx - 62.0).round() as u16).clamp(280, 520);
                    self.settings.sidebar_width = next_w;
                }
                if let Some(idx) = self.story_viewer_idx {
                    if !self.story_paused {
                        self.story_progress += dt / 5.0;
                        if self.story_progress >= 1.0 {
                            if idx + 1 < self.status_updates.len() {
                                self.story_viewer_idx = Some(idx + 1);
                                self.story_progress = 0.0;
                            } else {
                                self.story_viewer_idx = None;
                                self.story_progress = 0.0;
                            }
                        }
                    }
                }
                // Auto-play next consecutive voice note when current voice note finishes
                if let Some(finished_id) = self
                    .active_audio_player
                    .as_ref()
                    .filter(|p| p.is_finished())
                    .map(|p| p.msg_id.clone())
                {
                    self.active_audio_player = None;
                    if let Some(pos) = self.messages.iter().position(|m| m.id.as_str() == finished_id) {
                        if let Some(next_m) = self.messages.get(pos + 1) {
                            if let Some(att) = &next_m.media {
                                if att.kind == MediaKind::Audio {
                                    if let Some(p) = &att.local_path {
                                        let next_id = next_m.id.clone();
                                        let next_path = p.clone();
                                        self.start_voice_note_playback(next_id, next_path);
                                    }
                                }
                            }
                        }
                    }
                }
                if !self.is_animating() {
                    self.last_frame = None;
                }
            }
            UiMsg::MotionPulse => {
                self.motion_phase = (self.motion_phase + 0.12) % 60.0;
                if !self.window_hidden {
                    if self.active_tab == SidebarTab::Chats {
                        self.anim_cache.tick_mp4_gifs(60);
                    }
                    if let Some(vp) = self.active_video_player.as_mut() {
                        if vp.playing {
                            let _ = vp.advance(60);
                        }
                    }
                    if let Some(svp) = self.story_video_player.as_mut() {
                        if svp.playing && !self.story_paused {
                            let _ = svp.advance(60);
                        }
                    }
                }
                let now = now_unix_secs();
                if let Some(ref offer) = self.incoming_call {
                    if offer.received_at > 0 && now.saturating_sub(offer.received_at) >= 65 {
                        self.incoming_call = None;
                    }
                }
                for p in self.presence_by_jid.values_mut() {
                    p.typing_senders
                        .retain(|(_, _, ts)| now.saturating_sub(*ts) < TYPING_EXPIRY_SECS);
                    if let Some(ts) = p.activity_updated_at {
                        if now.saturating_sub(ts) >= TYPING_EXPIRY_SECS {
                            p.activity = ChatActivityKind::Idle;
                            p.activity_sender = None;
                            p.activity_updated_at = None;
                        }
                    }
                }
            }
            UiMsg::FileDropped(path) => {
                self.file_drag_hovering = false;
                let blocked = self
                    .selected_jid
                    .as_ref()
                    .and_then(|j| self.group_compose_restriction(j))
                    .is_some();
                if !blocked && self.selected_jid.is_some() && path.is_file() {
                    let kind = if crate::types::is_image_extension(&path) {
                        MediaKind::Image
                    } else if crate::types::is_video_extension(&path) {
                        MediaKind::Video
                    } else {
                        MediaKind::Document
                    };
                    self.stage_outgoing_attachment(&path, kind);
                }
            }
            UiMsg::FileHoverChanged(hovering) => {
                self.file_drag_hovering = hovering && self.selected_jid.is_some();
            }
            UiMsg::LightboxWheelZoom(dy) => {
                // Zoom photos with mouse wheel in Image Lightbox only; never hijack vertical
                // document scrolling when reading PDFs or Word documents in File Preview.
                if let Some(lb) = &self.lightbox {
                    if !lb.is_video {
                        let step: i16 = if dy > 0.0 { 15 } else { -15 };
                        return self.update(UiMsg::ZoomLightbox(step));
                    }
                }
            }
            UiMsg::ReorderPendingAttachment(delta) => {
                let len = self.pending_attachments.len();
                if len > 1 && self.active_pending_idx < len {
                    let target = (self.active_pending_idx as isize + delta as isize)
                        .clamp(0, (len - 1) as isize) as usize;
                    if target != self.active_pending_idx {
                        self.pending_attachments.swap(self.active_pending_idx, target);
                        self.active_pending_idx = target;
                    }
                }
            }
            UiMsg::RefreshBusinessCart => {
                if let Some(biz_jid) = self
                    .selected_jid
                    .as_ref()
                    .map(|j| j.as_str().to_string())
                    .or_else(|| self.own_jid.clone())
                {
                    let product_ids: Vec<String> = self
                        .biz_cart
                        .iter()
                        .map(|c| c.product.id.clone())
                        .collect();
                    let _ = self.cmd_tx.try_send(WaCommand::RefreshBusinessCart {
                        business_jid: biz_jid,
                        product_ids,
                    });
                }
            }
            UiMsg::FetchBusinessCompliance => {
                if let Some(biz_jid) = self
                    .selected_jid
                    .as_ref()
                    .map(|j| j.as_str().to_string())
                    .or_else(|| self.own_jid.clone())
                {
                    let _ = self
                        .cmd_tx
                        .try_send(WaCommand::FetchBusinessCompliance { business_jid: biz_jid });
                }
            }
            UiMsg::FetchChannelPollVoters(jid, server_id) => {
                let _ = self
                    .cmd_tx
                    .try_send(WaCommand::FetchChannelPollVoters { jid, server_id });
            }
            UiMsg::FetchChannelReactionSenders(jid, server_id) => {
                let _ = self
                    .cmd_tx
                    .try_send(WaCommand::FetchChannelReactionSenders { jid, server_id });
            }
            UiMsg::TimelineScrolled(vp) => {
                let rel_y = vp.relative_offset().y.clamp(0.0, 1.0);
                let dist_bottom = (1.0 - rel_y).max(0.0);
                self.timeline_scroll_rel_y = rel_y;
                self.timeline_viewport_h = vp.bounds().height.max(200.0);
                self.timeline_content_h = vp.content_bounds().height.max(self.timeline_viewport_h);
                self.show_scroll_fab = dist_bottom > 0.08 && self.messages.len() > 8;
                // Update WhatsApp Web sticky floating date pill for the topmost visible message
                if self.messages.len() > 4 {
                    let approx_idx =
                        ((rel_y * (self.messages.len().saturating_sub(1)) as f32).round() as usize)
                            .min(self.messages.len().saturating_sub(1));
                    let lbl = formatting::format_date_divider(self.messages[approx_idx].ts);
                    if !lbl.is_empty() {
                        self.sticky_date_label = Some(lbl);
                        self.sticky_date_hold = 1.4;
                    }
                }
            }
            UiMsg::ChatListScrolled(vp) => {
                self.chat_list_scroll_y = vp.absolute_offset().y.max(0.0);
                self.chat_list_viewport_h = vp.bounds().height.max(240.0);
            }
            UiMsg::ScrollToBottom => {
                self.show_scroll_fab = false;
                return self.snap_timeline_bottom();
            }
            UiMsg::LoadOlderMessages => {
                if let (Some(jid), Some(first)) = (&self.selected_jid, self.messages.first()) {
                    if let Ok(mut older) =
                        self.store.load_messages_before(jid, first.ts, MESSAGE_PAGE_SIZE)
                    {
                        if !older.is_empty() {
                            older.append(&mut self.messages);
                            self.messages = older;
                            self.warm_media_handles_for_messages();
                        }
                    }
                }
            }
            UiMsg::TogglePhonePairing => {
                self.show_phone_pairing = !self.show_phone_pairing;
            }
            UiMsg::PairPhoneChanged(v) => self.pair_phone_input = v,
            UiMsg::SubmitPhonePairing => {
                let digits: String = self
                    .pair_phone_input
                    .chars()
                    .filter(|c| c.is_ascii_digit())
                    .collect();
                if digits.len() >= 8 {
                    self.notice_banner = Some("Requesting 8-character pair code...".to_string());
                    let _ = self.cmd_tx.try_send(WaCommand::StartPhonePairing {
                        phone_number: digits,
                    });
                }
            }
            UiMsg::WaEvent(ev) => return self.handle_wa_event(ev),
            UiMsg::SelectTab(tab) => {
                if self.active_tab != tab {
                    self.tab_transition_anim = if self.settings.reduced_motion { 1.0 } else { 0.0 };
                }
                self.active_tab = tab;
                self.mobile_show_detail = false;
                if tab != SidebarTab::Chats && !self.video_pip_detached {
                    self.active_video_player = None;
                    self.anim_cache.clear();
                    os_integration::trim_working_set();
                }
                match tab {
                    SidebarTab::Chats => {
                        if self.selected_jid.is_some() {
                            self.warm_media_handles_for_messages();
                            self.close_popovers();
                            let target = if self.timeline_scroll_rel_y >= 0.92 {
                                scrollable::RelativeOffset::END
                            } else {
                                scrollable::RelativeOffset {
                                    x: 0.0,
                                    y: self.timeline_scroll_rel_y.clamp(0.0, 1.0),
                                }
                            };
                            return scrollable::snap_to(self.timeline_scroll_id.clone(), target);
                        }
                    }
                    SidebarTab::Status => {
                        self.request_missing_lids();
                        self.open_video_for_selected_status();
                    }
                    SidebarTab::Starred => {
                        self.starred_messages =
                            self.store.list_starred_messages().unwrap_or_default();
                    }
                    SidebarTab::Channels => {
                        let stale = self
                            .last_channels_fetch
                            .map(|t| t.elapsed().as_secs() >= 30)
                            .unwrap_or(true);
                        if self.status == LinkStatus::Connected && (self.channels.is_empty() || stale) && !self.channels_loading {
                            self.channels_loading = true;
                            self.channels_error = None;
                            self.last_channels_fetch = Some(Instant::now());
                            let _ = self.cmd_tx.try_send(WaCommand::FetchChannels);
                        } else if self.status != LinkStatus::Connected && self.channels.is_empty() {
                            self.channels_error = Some("Waiting for WhatsApp connection before loading Channels.".to_string());
                        }
                    }
                    SidebarTab::Communities => {
                        if self.status == LinkStatus::Connected && !self.communities_loading {
                            self.communities_loading = true;
                            self.communities_error = None;
                            let _ = self.cmd_tx.try_send(WaCommand::FetchCommunities);
                        } else if self.status != LinkStatus::Connected && self.communities.is_empty() {
                            self.communities_error = Some("Waiting for WhatsApp connection before loading Communities.".to_string());
                        }
                    }
                    SidebarTab::BusinessTools => {
                        let _ = self.cmd_tx.try_send(WaCommand::FetchLabels);
                        if let Some(jid) = &self.own_jid {
                            let _ = self.cmd_tx.try_send(WaCommand::FetchCatalog {
                                business_jid: jid.clone(),
                            });
                        }
                    }
                    SidebarTab::Settings => {
                        if !self.account_kind.is_business()
                            && matches!(
                                self.active_settings_section,
                                SettingsSection::MetaOne | SettingsSection::BusinessTools
                            )
                        {
                            self.active_settings_section = SettingsSection::General;
                        }
                        let _ = self.cmd_tx.try_send(WaCommand::FetchBlocklist);
                        let _ = self.cmd_tx.try_send(WaCommand::FetchPrivacy);
                    }
                    _ => {}
                }
                self.close_popovers();
            }
            UiMsg::SelectSettingsSection(section) => {
                if self.active_settings_section != section {
                    self.settings_section_anim = if self.settings.reduced_motion { 1.0 } else { 0.0 };
                }
                self.active_settings_section = section;
                self.mobile_show_detail = true;
                self.confirm_clear_all = false;
                if section == SettingsSection::Account {
                    let _ = self.cmd_tx.try_send(WaCommand::FetchBlocklist);
                }
            }
            UiMsg::ToggleSetting(kind, val) => {
                let v = if val { "1" } else { "0" };
                match kind {
                    SettingToggle::StartAtLogin => {
                        self.settings.start_at_login = val;
                        let _ = self.store.save_setting("start_at_login", v);
                        if let Err(e) = os_integration::set_start_at_login(val) {
                            self.notice_banner = Some(format!("Autostart update failed: {e}"));
                        }
                    }
                    SettingToggle::ReplaceTextWithEmoji => {
                        self.settings.replace_text_with_emoji = val;
                        let _ = self.store.save_setting("replace_text_with_emoji", v);
                    }
                    SettingToggle::TenorGifs => {
                        self.settings.tenor_gifs_enabled = val;
                        let _ = self.store.save_setting("tenor_gifs_enabled", v);
                        if !val {
                            self.gif_results.clear();
                        }
                    }
                    SettingToggle::SecurityNotifications => {
                        self.settings.security_notifications = val;
                        let _ = self.store.save_setting("security_notifications", v);
                    }
                    SettingToggle::ReadReceipts => {
                        self.settings.read_receipts = val;
                        let _ = self.store.save_setting("read_receipts", v);
                        let _ = self.cmd_tx.try_send(WaCommand::UpdatePrivacy {
                            field: PrivacySettingField::ReadReceipts,
                            audience: PrivacyAudience::Everyone,
                            enabled: val,
                        });
                    }
                    SettingToggle::AppLock => {
                        self.settings.app_lock_enabled = val;
                        let _ = self.store.save_setting("app_lock_enabled", v);
                    }
                    SettingToggle::ShowDoodles => {
                        self.settings.show_doodles = val;
                        let _ = self.store.save_setting("show_doodles", v);
                    }
                    SettingToggle::EnterIsSend => {
                        self.settings.enter_is_send = val;
                        let _ = self.store.save_setting("enter_is_send", v);
                    }
                    SettingToggle::AutoDownloadPhotos => {
                        self.settings.auto_download_photos = val;
                        let _ = self.store.save_setting("auto_download_photos", v);
                        let _ = self.cmd_tx.try_send(WaCommand::UpdateAutoDownload(
                            self.settings.auto_download_config(),
                        ));
                    }
                    SettingToggle::AutoDownloadDocuments => {
                        self.settings.auto_download_documents = val;
                        let _ = self.store.save_setting("auto_download_documents", v);
                        let _ = self.cmd_tx.try_send(WaCommand::UpdateAutoDownload(
                            self.settings.auto_download_config(),
                        ));
                    }
                    SettingToggle::AutoDownloadAudio => {
                        self.settings.auto_download_audio = val;
                        let _ = self.store.save_setting("auto_download_audio", v);
                        let _ = self.cmd_tx.try_send(WaCommand::UpdateAutoDownload(
                            self.settings.auto_download_config(),
                        ));
                    }
                    SettingToggle::AutoDownloadVideos => {
                        self.settings.auto_download_videos = val;
                        let _ = self.store.save_setting("auto_download_videos", v);
                        let _ = self.cmd_tx.try_send(WaCommand::UpdateAutoDownload(
                            self.settings.auto_download_config(),
                        ));
                    }
                    SettingToggle::NotifyMessages => {
                        self.settings.notify_messages = val;
                        let _ = self.store.save_setting("notify_messages", v);
                    }
                    SettingToggle::NotifyGroups => {
                        self.settings.notify_groups = val;
                        let _ = self.store.save_setting("notify_groups", v);
                    }
                    SettingToggle::NotifyCalls => {
                        self.settings.notify_calls = val;
                        let _ = self.store.save_setting("notify_calls", v);
                    }
                    SettingToggle::NotifyPreviews => {
                        self.settings.notify_previews = val;
                        let _ = self.store.save_setting("notify_previews", v);
                    }
                    SettingToggle::NotifyReactions => {
                        self.settings.notify_reactions = val;
                        let _ = self.store.save_setting("notify_reactions", v);
                    }
                    SettingToggle::IncomingSounds => {
                        self.settings.incoming_sounds = val;
                        let _ = self.store.save_setting("incoming_sounds", v);
                    }
                    SettingToggle::OutgoingSounds => {
                        self.settings.outgoing_sounds = val;
                        let _ = self.store.save_setting("outgoing_sounds", v);
                    }
                    SettingToggle::DisableLinkPreviews => {
                        self.settings.disable_link_previews = val;
                        let _ = self.store.save_setting("disable_link_previews", v);
                        let _ = self.cmd_tx.try_send(WaCommand::SetLinkPreviewsDisabled { disabled: val });
                    }
                    SettingToggle::ReducedMotion => {
                        self.settings.reduced_motion = val;
                        let _ = self.store.save_setting("reduced_motion", v);
                        if val {
                            self.menu_anim = if self.show_chat_menu { 1.0 } else { 0.0 };
                            self.header_menu_anim = if self.show_header_menu { 1.0 } else { 0.0 };
                            self.attach_anim = if self.show_attach_menu { 1.0 } else { 0.0 };
                            self.picker_anim = if self.show_picker { 1.0 } else { 0.0 };
                            self.right_drawer_anim = if self.right_drawer != RightDrawerMode::Closed { 1.0 } else { 0.0 };
                        }
                    }
                    SettingToggle::MinimizeToTray => {
                        self.settings.minimize_to_tray = val;
                        let _ = self.store.save_setting("minimize_to_tray", v);
                    }
                    SettingToggle::ProtectIpInCalls => {
                        self.settings.protect_ip_in_calls = val;
                        let _ = self.store.save_setting("protect_ip_in_calls", v);
                        let _ = self.cmd_tx.try_send(WaCommand::SetProtectIpInCalls { enabled: val });
                    }
                    SettingToggle::HideLockedChats => {
                        self.settings.chat_lock_hide_chats = val;
                        let _ = self.store.save_setting("chat_lock_hide_chats", v);
                        let _ = self.cmd_tx.try_send(WaCommand::SetChatLockHideChats { hide: val });
                    }
                    SettingToggle::OnlineVisibilityEveryone => {
                        self.settings.online_visibility_everyone = val;
                        let _ = self.store.save_setting("online_visibility_everyone", v);
                        let _ = self.cmd_tx.try_send(WaCommand::UpdatePrivacy {
                            field: PrivacySettingField::Online,
                            audience: PrivacyAudience::Everyone,
                            enabled: val,
                        });
                    }
                    SettingToggle::CallAddKnownOnly => {
                        self.settings.call_add_known_only = val;
                        let _ = self.store.save_setting("call_add_known_only", v);
                        let _ = self.cmd_tx.try_send(WaCommand::UpdatePrivacy {
                            field: PrivacySettingField::CallAdd,
                            audience: PrivacyAudience::MyContacts,
                            enabled: val,
                        });
                    }
                    SettingToggle::MessagesContactsOnly => {
                        self.settings.messages_contacts_only = val;
                        let _ = self.store.save_setting("messages_contacts_only", v);
                        let _ = self.cmd_tx.try_send(WaCommand::UpdatePrivacy {
                            field: PrivacySettingField::Messages,
                            audience: PrivacyAudience::MyContacts,
                            enabled: val,
                        });
                    }
                    SettingToggle::DefenseMode => {
                        self.settings.defense_mode_enabled = val;
                        let _ = self.store.save_setting("defense_mode_enabled", v);
                        let _ = self.cmd_tx.try_send(WaCommand::UpdatePrivacy {
                            field: PrivacySettingField::DefenseMode,
                            audience: PrivacyAudience::Everyone,
                            enabled: val,
                        });
                    }
                    SettingToggle::TimeFormat24h => {
                        self.settings.time_format_24h = val;
                        formatting::set_time_format_24h(val);
                        let _ = self.store.save_setting("time_format_24h", v);
                        let _ = self.cmd_tx.try_send(WaCommand::SetTimeFormat24h(val));
                    }
                    SettingToggle::KeepChatsArchived => {
                        self.settings.keep_chats_archived = val;
                        let _ = self.store.save_setting("keep_chats_archived", v);
                        let _ = self.cmd_tx.try_send(WaCommand::SetKeepChatsArchived(val));
                    }
                }
            }
            UiMsg::SetTheme(theme) => {
                self.settings.theme = theme;
                self.doodle_cache.clear();
                let _ = self.store.save_setting("theme", theme.as_str());
            }
            UiMsg::SetPaletteStyle(style) => {
                self.settings.palette_style = style;
                self.doodle_cache.clear();
                let _ = self.store.save_setting("palette_style", style.as_str());
            }
            UiMsg::SetWallpaper(preset) => {
                self.settings.wallpaper = preset;
                self.doodle_cache.clear();
                let _ = self.store.save_setting("wallpaper", preset.as_str());
            }
            UiMsg::SetLastSeen(aud) => {
                self.settings.last_seen = aud;
                let _ = self.store.save_setting("last_seen", aud.as_str());
                let _ = self.cmd_tx.try_send(WaCommand::UpdatePrivacy {
                    field: PrivacySettingField::LastSeen,
                    audience: aud,
                    enabled: true,
                });
            }
            UiMsg::SetProfilePhotoVisibility(aud) => {
                self.settings.profile_photo_visibility = aud;
                let _ = self.store.save_setting("profile_photo_visibility", aud.as_str());
                let _ = self.cmd_tx.try_send(WaCommand::UpdatePrivacy {
                    field: PrivacySettingField::ProfilePhoto,
                    audience: aud,
                    enabled: true,
                });
            }
            UiMsg::SetAboutVisibility(aud) => {
                self.settings.about_visibility = aud;
                let _ = self.store.save_setting("about_visibility", aud.as_str());
                let _ = self.cmd_tx.try_send(WaCommand::UpdatePrivacy {
                    field: PrivacySettingField::About,
                    audience: aud,
                    enabled: true,
                });
            }
            UiMsg::SetDisappearingTimer(timer) => {
                self.settings.disappearing_timer = timer;
                let _ = self.store.save_setting("disappearing_timer", timer.as_str());
                let _ = self.cmd_tx.try_send(WaCommand::UpdateDefaultDisappearing {
                    duration_secs: timer.as_seconds(),
                });
            }
            UiMsg::SetAppLockTimeout(t) => {
                self.settings.app_lock_timeout = t;
                let _ = self.store.save_setting("app_lock_timeout", t.as_str());
            }
            UiMsg::AppLockPasscodeDraftChanged(v) => self.app_lock_draft = v,
            UiMsg::SaveAppLockPasscode => {
                if self.app_lock_draft.trim().len() < 4 {
                    self.notice_banner = Some("Passcode must be at least 4 characters.".to_string());
                } else {
                    let hashed = hash_app_lock_passcode(self.app_lock_draft.trim());
                    self.settings.app_lock_hash = hashed.clone();
                    self.settings.app_lock_enabled = true;
                    let _ = self.store.save_setting("app_lock_hash", &hashed);
                    let _ = self.store.save_setting("app_lock_enabled", "1");
                    self.app_lock_draft.clear();
                    self.notice_banner = Some("App lock passcode saved (salted SHA-256).".to_string());
                }
            }
            UiMsg::GifApiKeyDraftChanged(v) => self.gif_api_key_draft = v,
            UiMsg::SaveGifApiKey => {
                self.settings.gif_api_key = self.gif_api_key_draft.trim().to_string();
                let _ = self
                    .store
                    .save_setting("gif_api_key", &self.settings.gif_api_key);
                self.gif_error = None;
                self.notice_banner = Some(if self.settings.gif_api_key.is_empty() {
                    "Cleared GIF API key.".to_string()
                } else {
                    "Saved GIF API key for remote GIF search.".to_string()
                });
            }
            UiMsg::SendTestNotification => {
                os_integration::send_desktop_notification(
                    "RustWisp".to_string(),
                    "Native desktop notifications are working.".to_string(),
                );
                if self.settings.incoming_sounds {
                    os_integration::play_sound_cue(true, &self.settings.audio_output_device);
                }
            }
            UiMsg::ProfileNameChanged(v) => self.profile_name_draft = v,
            UiMsg::ProfileAboutChanged(v) => self.profile_about_draft = v,
            UiMsg::SaveOwnProfile => {
                let name = (!self.profile_name_draft.trim().is_empty())
                    .then(|| self.profile_name_draft.trim().to_string());
                let about = (!self.profile_about_draft.trim().is_empty())
                    .then(|| self.profile_about_draft.trim().to_string());
                let _ = self.cmd_tx.try_send(WaCommand::UpdateOwnProfile {
                    push_name: name,
                    about,
                    avatar_jpeg: None,
                });
            }
            UiMsg::UploadOwnAvatar => {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("Images", &["png", "jpg", "jpeg", "webp"])
                    .pick_file()
                {
                    if let Ok(img) = ::image::open(&path) {
                        if let Ok(jpeg) = media_cache::encode_jpeg_thumbnail(&img, 640) {
                            let _ = self.cmd_tx.try_send(WaCommand::UpdateOwnProfile {
                                push_name: None,
                                about: None,
                                avatar_jpeg: Some(jpeg),
                            });
                        }
                    }
                }
            }
            UiMsg::QuickReplyShortcutChanged(v) => self.qr_shortcut_draft = v,
            UiMsg::QuickReplyMessageChanged(v) => self.qr_message_draft = v,
            UiMsg::SaveQuickReply => {
                let sc = self.qr_shortcut_draft.trim().trim_start_matches('/').to_string();
                let msg = self.qr_message_draft.trim().to_string();
                if !sc.is_empty() && !msg.is_empty() {
                    let id = format!("qr_{sc}");
                    let _ = self.store.upsert_quick_reply(&id, &sc, &msg);
                    self.quick_replies = self.store.list_quick_replies();
                    let _ = self.cmd_tx.try_send(WaCommand::UpsertQuickReply {
                        id,
                        shortcut: sc,
                        message: msg,
                        keywords: Vec::new(),
                    });
                    self.qr_shortcut_draft.clear();
                    self.qr_message_draft.clear();
                }
            }
            UiMsg::DeleteQuickReply(sc) => {
                let id = self
                    .quick_replies
                    .iter()
                    .find(|q| q.shortcut == sc)
                    .map(|q| q.id.clone())
                    .unwrap_or_else(|| sc.clone());
                let _ = self.store.delete_quick_reply(&sc);
                self.quick_replies = self.store.list_quick_replies();
                let _ = self.cmd_tx.try_send(WaCommand::DeleteQuickReply { id });
            }
            UiMsg::InsertQuickReply(text_val) => {
                self.composer = text_editor::Content::with_text(&text_val);
                self.active_tab = SidebarTab::Chats;
                self.close_popovers();
                return self.auto_scroll_composer();
            }
            UiMsg::LabelNameChanged(v) => self.label_name_draft = v,
            UiMsg::LabelColorChanged(c) => self.label_color_draft = c,
            UiMsg::CreateBusinessLabel => {
                let name = self.label_name_draft.trim().to_string();
                if !name.is_empty() {
                    let id = format!("{}", now_unix_secs() % 100_000);
                    let lbl = BusinessLabel {
                        id: id.clone(),
                        name: name.clone(),
                        color: self.label_color_draft,
                    };
                    let _ = self.store.upsert_label(&lbl);
                    self.labels = self.store.list_labels();
                    let _ = self.cmd_tx.try_send(WaCommand::CreateLabel {
                        id,
                        name,
                        color: self.label_color_draft,
                    });
                    self.label_name_draft.clear();
                }
            }
            UiMsg::DeleteBusinessLabel(id) => {
                let _ = self.store.delete_label(&id);
                self.labels = self.store.list_labels();
                self.chat_labels = self.store.list_chat_labels();
                if self.active_label_filter.as_deref() == Some(id.as_str()) {
                    self.active_label_filter = None;
                }
                let _ = self.cmd_tx.try_send(WaCommand::DeleteLabel { id });
            }
            UiMsg::ToggleChatLabel(chat_jid, label_id, attached) => {
                let _ = self.store.set_chat_label(&chat_jid, &label_id, attached);
                self.chat_labels = self.store.list_chat_labels();
                let _ = self.cmd_tx.try_send(WaCommand::SetChatLabel {
                    chat_jid,
                    label_id,
                    attached,
                });
            }
            UiMsg::FilterByLabel(lid) => {
                self.active_label_filter = lid;
                self.active_tab = SidebarTab::Chats;
            }
            UiMsg::RefreshCatalog => {
                if let Some(jid) = &self.own_jid {
                    let _ = self.cmd_tx.try_send(WaCommand::FetchCatalog {
                        business_jid: jid.clone(),
                    });
                }
            }
            UiMsg::BizDescChanged(v) => self.biz_desc_draft = v,
            UiMsg::BizAddrChanged(v) => self.biz_addr_draft = v,
            UiMsg::BizEmailChanged(v) => self.biz_email_draft = v,
            UiMsg::BizWebChanged(v) => self.biz_web_draft = v,
            UiMsg::SaveBusinessProfile => {
                let websites: Vec<String> = self
                    .biz_web_draft
                    .split(',')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect();
                let _ = self.cmd_tx.try_send(WaCommand::UpdateBusinessProfile {
                    description: Some(self.biz_desc_draft.clone()),
                    address: Some(self.biz_addr_draft.clone()),
                    email: Some(self.biz_email_draft.clone()),
                    websites,
                    categories: None,
                    hours_note: None,
                    hours_open_mins: None,
                    hours_close_mins: None,
                    hours_24h: false,
                    latitude: None,
                    longitude: None,
                });
            }
            UiMsg::ToggleBroadcastTarget(jid) => {
                if !self.broadcast_targets.remove(&jid) {
                    self.broadcast_targets.insert(jid);
                }
            }
            UiMsg::SelectBroadcastLabel(lid) => {
                for (cjid, lids) in &self.chat_labels {
                    if lids.iter().any(|id| id == &lid) {
                        self.broadcast_targets.insert(cjid.clone());
                    }
                }
            }
            UiMsg::BroadcastDraftChanged(v) => self.broadcast_draft = v,
            UiMsg::SendBroadcast => {
                let text = self.broadcast_draft.trim().to_string();
                if !text.is_empty() && !self.broadcast_targets.is_empty() {
                    let recipients: Vec<Jid> = self
                        .broadcast_targets
                        .iter()
                        .map(|s| Jid::new(s.clone()))
                        .collect();
                    let _ = self.cmd_tx.try_send(WaCommand::SendBroadcast { recipients, text });
                    self.broadcast_draft.clear();
                }
            }
            UiMsg::StatusDraftChanged(v) => self.status_draft = v,
            UiMsg::StatusReplyDraftChanged(v) => self.status_reply_draft = v,
            UiMsg::StepStatus(delta) => {
                if !self.status_updates.is_empty() {
                    let cur_idx = self
                        .selected_status_id
                        .as_deref()
                        .and_then(|id| self.status_updates.iter().position(|s| s.id == id))
                        .unwrap_or(0);
                    let next = (cur_idx as i32 + delta)
                        .clamp(0, (self.status_updates.len() - 1) as i32)
                        as usize;
                    let next_id = self.status_updates[next].id.clone();
                    self.viewed_status_ids.insert(next_id.clone());
                    self.selected_status_id = Some(next_id);
                    self.open_video_for_selected_status();
                }
            }
            UiMsg::SendStatusReply => {
                let reply_text = self.status_reply_draft.trim().to_string();
                if !reply_text.is_empty() {
                    if let Some(st) = self
                        .story_viewer_idx
                        .and_then(|i| self.status_updates.get(i))
                        .or_else(|| {
                            self.selected_status_id
                                .as_deref()
                                .and_then(|id| self.status_updates.iter().find(|s| s.id == id))
                        })
                        .cloned()
                    {
                        let target = Jid::new(st.sender_jid.clone());
                        let quote = ReplyQuote {
                            message_id: st.id.clone(),
                            sender: self.resolve_display_name(&st.sender_name, &st.sender_jid),
                            preview: if st.body.is_empty() {
                                "Status update".to_string()
                            } else {
                                st.body.clone()
                            },
                        };
                        let local_id = self.record_local_outgoing(
                            &target,
                            reply_text.clone(),
                            None,
                            Some(quote.clone()),
                            false,
                            RichMessagePayload::default(),
                        );
                        let _ = self.cmd_tx.try_send(WaCommand::SendText {
                            local_id,
                            chat_jid: target,
                            text: reply_text,
                            reply_to: Some(quote),
                            forwarded: false,
                            mentioned_jids: Vec::new(),
                            ephemeral_secs: 0,
                            disable_link_preview: self.settings.disable_link_previews,
                        });
                        self.status_reply_draft.clear();
                        self.notice_banner = Some("Sent reply to status poster.".to_string());
                    }
                }
            }
            UiMsg::SelectStatusColor(c) => self.status_bg_argb = c,
            UiMsg::SelectStatusItem(id) => {
                if let Some(ref sid) = id {
                    self.viewed_status_ids.insert(sid.clone());
                }
                self.selected_status_id = id;
                self.mobile_show_detail = true;
                self.open_video_for_selected_status();
            }
            UiMsg::PickStatusPhoto => {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("Photos", &["png", "jpg", "jpeg", "webp"])
                    .pick_file()
                {
                    let handle = std::fs::read(&path).ok().map(image::Handle::from_bytes);
                    self.pending_status_media = Some((path, false, handle));
                    self.selected_status_id = None;
                }
            }
            UiMsg::PickStatusVideo => {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("Videos", &["mp4", "mov", "m4v", "webm"])
                    .pick_file()
                {
                    self.pending_status_media = Some((path, true, None));
                    self.selected_status_id = None;
                }
            }
            UiMsg::ClearStatusMedia => {
                self.pending_status_media = None;
            }
            UiMsg::PublishStatus => {
                let mut recipients: Vec<String> = self
                    .chats
                    .iter()
                    .filter(|c| !c.jid.as_str().ends_with("@g.us"))
                    .take(80)
                    .map(|c| c.jid.as_str().to_string())
                    .collect();
                if let Some(own) = &self.own_jid {
                    if !recipients.contains(own) {
                        recipients.push(own.clone());
                    }
                }
                let caption = (!self.status_draft.trim().is_empty())
                    .then(|| self.status_draft.trim().to_string());
                if let Some((path, is_video, _)) = self.pending_status_media.take() {
                    if is_video {
                        let _ = self.cmd_tx.try_send(WaCommand::PostVideoStatus {
                            path,
                            caption,
                            recipients,
                            audience: self.status_audience,
                        });
                    } else {
                        let _ = self.cmd_tx.try_send(WaCommand::PostImageStatus {
                            path,
                            caption,
                            recipients,
                            audience: self.status_audience,
                        });
                    }
                    self.status_draft.clear();
                    self.notice_banner = Some("Uploading status media to WhatsApp...".to_string());
                } else if let Some(text) = caption {
                    let _ = self.cmd_tx.try_send(WaCommand::PostTextStatus {
                        text,
                        background_argb: self.status_bg_argb,
                        recipients,
                        audience: self.status_audience,
                        font: self.status_font,
                    });
                    self.status_draft.clear();
                }
            }
            UiMsg::SelectCall(cid) => {
                self.selected_call_id = Some(cid);
                self.mobile_show_detail = true;
            }
            UiMsg::ClearSelectedCall => {
                self.selected_call_id = None;
                self.mobile_show_detail = false;
            }
            UiMsg::CallsSearchChanged(v) => {
                self.calls_search = v;
            }
            UiMsg::SetCallsMissedFilter(v) => {
                self.calls_missed_only = v;
            }
            UiMsg::RefreshChannels => {
                if self.status != LinkStatus::Connected {
                    self.channels_error = Some("Not connected to WhatsApp yet.".to_string());
                } else {
                    self.channels_loading = true;
                    self.channels_error = None;
                    self.last_channels_fetch = Some(Instant::now());
                    let _ = self.cmd_tx.try_send(WaCommand::FetchChannels);
                }
            }
            UiMsg::SelectChannel(jid) => {
                self.selected_channel_jid = Some(jid.clone());
                self.mobile_show_detail = true;
                self.expanded_channel_react_post = None;
                self.channel_posts_loading = true;
                self.channel_posts_error = None;
                let _ = self.cmd_tx.try_send(WaCommand::SubscribeChannelLive { jid: jid.clone() });
                let _ = self.cmd_tx.try_send(WaCommand::FetchChannelPosts { jid });
            }
            UiMsg::ToggleChannelInfo => {
                self.show_channel_info = !self.show_channel_info;
            }
            UiMsg::ToggleChannelPostReactBar(server_id) => {
                if self.expanded_channel_react_post == Some(server_id) {
                    self.expanded_channel_react_post = None;
                } else {
                    self.expanded_channel_react_post = Some(server_id);
                }
            }
            UiMsg::ReactChannelPost(jid, server_id, emoji) => {
                self.expanded_channel_react_post = None;
                let _ = self.cmd_tx.try_send(WaCommand::ReactToChannelPost {
                    jid,
                    server_id,
                    emoji,
                });
                self.notice_banner = Some("Sent reaction to channel post.".to_string());
            }
            UiMsg::ChannelInviteChanged(v) => self.channel_invite_draft = v,
            UiMsg::JoinChannel => {
                let code = self.channel_invite_draft.trim().to_string();
                if !code.is_empty() {
                    let _ = self.cmd_tx.try_send(WaCommand::JoinChannelByInvite { invite_code: code });
                    self.channel_invite_draft.clear();
                }
            }
            UiMsg::ToggleMuteChannel(jid, muted) => {
                if let Some(c) = self.channels.iter_mut().find(|c| c.jid == jid) {
                    c.muted = muted;
                }
                let _ = self.cmd_tx.try_send(WaCommand::ToggleMuteChannel { jid, muted });
            }
            UiMsg::LeaveChannel(jid) => {
                self.channels.retain(|c| c.jid != jid);
                let _ = self.store.delete_channel(&jid);
                if self.selected_channel_jid.as_deref() == Some(jid.as_str()) {
                    self.selected_channel_jid = None;
                }
                let _ = self.cmd_tx.try_send(WaCommand::LeaveChannel { jid });
            }
            UiMsg::RefreshCommunities => {
                if self.status != LinkStatus::Connected {
                    self.communities_error = Some("Not connected to WhatsApp yet.".to_string());
                } else {
                    self.communities_loading = true;
                    self.communities_error = None;
                    let _ = self.cmd_tx.try_send(WaCommand::FetchCommunities);
                }
            }
            UiMsg::SelectCommunity(jid) => {
                self.selected_community_jid = Some(jid);
                self.mobile_show_detail = true;
            }
            UiMsg::RefreshBlocklist => {
                let _ = self.cmd_tx.try_send(WaCommand::FetchBlocklist);
            }
            UiMsg::SetBlockedContact(jid, blocked) => {
                let _ = self.cmd_tx.try_send(WaCommand::SetBlocked { jid, blocked });
            }
            UiMsg::RequestClearAllChats => self.confirm_clear_all = true,
            UiMsg::CancelClearAllChats => self.confirm_clear_all = false,
            UiMsg::ConfirmClearAllChats => {
                let _ = self.store.clear_all();
                self.chats.clear();
                self.messages.clear();
                self.starred_messages.clear();
                self.media_handles.clear();
                self.media_lru.clear();
                self.selected_jid = None;
                self.confirm_clear_all = false;
                self.notice_banner = Some("Cleared local chat cache.".to_string());
            }
            UiMsg::LockNow => {
                self.locked = true;
                self.unlock_input.clear();
                self.unlock_error = None;
                self.close_popovers();
            }
            UiMsg::UnlockInputChanged(v) => {
                self.unlock_input = v;
                self.unlock_error = None;
            }
            UiMsg::AttemptUnlock => {
                if verify_app_lock_passcode(&self.unlock_input, &self.settings.app_lock_hash) {
                    self.locked = false;
                    self.unlock_input.clear();
                    self.unlock_error = None;
                    self.last_activity = Instant::now();
                } else {
                    self.unlock_error = Some("Incorrect passcode.".to_string());
                }
            }
            UiMsg::SelectChat(jid) => {
                self.save_current_draft();
                self.mobile_show_detail = true;
                self.anim_cache.clear();
                if !self.video_pip_detached {
                    self.active_video_player = None;
                }
                self.timeline_scroll_rel_y = 1.0;
                self.sticky_date_label = None;
                self.sticky_date_hold = 0.0;
                self.sticky_date_anim = 0.0;
                self.dismissed_composer_preview_url = None;
                let prev_unread = self
                    .chats
                    .iter()
                    .find(|c| c.jid == jid)
                    .map(|c| c.unread)
                    .unwrap_or(0);
                self.chat_unread_divider = (prev_unread > 0).then_some(prev_unread as usize);
                self.selecting_msg = None;
                let _ = self.store.mark_chat_read(&jid);
                self.chats = self.store.list_chats().unwrap_or_default();
                self.sync_tray_badge();
                self.messages = self.store.load_messages(&jid, MESSAGE_PAGE_SIZE).unwrap_or_default();
                self.total_chat_messages = self.store.count_chat_messages(&jid);
                self.gallery_messages = self.store.list_chat_media(&jid, 80).unwrap_or_default();
                let unread_incoming_ids: Vec<String> = self
                    .messages
                    .iter()
                    .rev()
                    .filter(|m| matches!(m.direction, MessageDirection::Incoming))
                    .take(15)
                    .map(|m| m.id.as_str().to_string())
                    .collect();
                if self.settings.read_receipts {
                    let _ = self.cmd_tx.try_send(WaCommand::MarkChatRead {
                        chat_jid: jid.clone(),
                        message_ids: unread_incoming_ids,
                        read: true,
                    });
                }
                let is_group_chat = jid.as_str().ends_with("@g.us");
                if !is_group_chat {
                    let _ = self.cmd_tx.try_send(WaCommand::SubscribePresence {
                        jid: jid.as_str().to_string(),
                    });
                } else if self.status == LinkStatus::Connected {
                    let _ = self.cmd_tx.try_send(WaCommand::FetchGroupInfo {
                        jid: jid.as_str().to_string(),
                    });
                }
                if self.status == LinkStatus::Connected && self.lookup_avatar(jid.as_str()).is_none() {
                    let _ = self.cmd_tx.try_send(WaCommand::FetchAvatar {
                        jid: jid.as_str().to_string(),
                    });
                }
                let draft = self
                    .chat_drafts
                    .get(jid.as_str())
                    .cloned()
                    .unwrap_or_default();
                self.composer = text_editor::Content::with_text(&draft);
                self.selected_jid = Some(jid);
                self.active_tab = SidebarTab::Chats;
                self.show_new_chat = false;
                self.chat_context_menu_jid = None;
                self.chat_area_context_pos = None;
                self.replying_to = None;
                self.editing_msg = None;
                self.multi_select_mode = false;
                self.selected_msg_ids.clear();
                self.participant_search.clear();
                self.show_scroll_fab = false;
                self.close_popovers();
                self.warm_media_handles_for_messages();
                self.request_missing_lids();
                if is_group_chat {
                    self.request_missing_sender_avatars();
                }
                return self.snap_timeline_bottom();
            }
            UiMsg::ToggleArchivedView => {
                self.show_archived_chats = !self.show_archived_chats;
            }
            UiMsg::TogglePinChat(jid) => {
                let next = !self.chats.iter().any(|c| c.jid == jid && c.pinned);
                let _ = self.store.set_chat_pinned(&jid, next);
                self.chats = self.store.list_chats().unwrap_or_default();
                let _ = self.cmd_tx.try_send(WaCommand::PinChat { chat_jid: jid, pinned: next });
                self.close_popovers();
            }
            UiMsg::ToggleArchiveChat(jid) => {
                let next = !self.chats.iter().any(|c| c.jid == jid && c.archived);
                let _ = self.store.set_chat_archived(&jid, next);
                self.chats = self.store.list_chats().unwrap_or_default();
                let _ = self.cmd_tx.try_send(WaCommand::ArchiveChat { chat_jid: jid, archived: next });
                self.close_popovers();
            }
            UiMsg::SetChatMuteDuration(jid, dur) => {
                let (stored_until, cmd_ms) = match dur {
                    MuteDuration::Unmute => (0, None),
                    MuteDuration::Hours8 => {
                        let ms = (now_unix_secs() + 8 * 3600) * 1000;
                        (ms, Some(ms))
                    }
                    MuteDuration::Week1 => {
                        let ms = (now_unix_secs() + 7 * 86_400) * 1000;
                        (ms, Some(ms))
                    }
                    MuteDuration::Always => (i64::MAX, Some(-1)),
                };
                let _ = self.store.set_chat_muted_until(&jid, stored_until);
                self.chats = self.store.list_chats().unwrap_or_default();
                let _ = self.cmd_tx.try_send(WaCommand::MuteChat {
                    chat_jid: jid,
                    muted_until_ms: cmd_ms,
                });
                self.chat_context_menu_jid = None;
                self.close_popovers();
            }
            UiMsg::ToggleChatUnread(jid) => {
                let currently_unread = self.chats.iter().any(|c| c.jid == jid && c.unread > 0);
                let next_read = currently_unread;
                let _ = self.store.set_chat_unread(&jid, if next_read { 0 } else { 1 });
                self.chats = self.store.list_chats().unwrap_or_default();
                let _ = self.cmd_tx.try_send(WaCommand::MarkChatRead {
                    chat_jid: jid,
                    message_ids: Vec::new(),
                    read: next_read,
                });
                self.chat_context_menu_jid = None;
                self.close_popovers();
            }
            UiMsg::ToggleFavoriteChat(jid) => {
                let next = !self.chats.iter().any(|c| c.jid == jid && c.favorite);
                let _ = self.store.set_chat_favorite(&jid, next);
                self.chats = self.store.list_chats().unwrap_or_default();
            }
            UiMsg::SelectChatFilter(f) => {
                self.chat_filter = f;
                self.active_label_filter = None;
            }
            UiMsg::SearchChanged(q) => {
                self.search_query = q;
                if self.global_search_mode {
                    self.global_search_results = self
                        .store
                        .search_messages_global(&self.search_query, self.global_search_filter, 60)
                        .unwrap_or_default();
                }
            }
            UiMsg::ToggleGlobalSearch => {
                self.global_search_mode = !self.global_search_mode;
                if self.global_search_mode {
                    self.global_search_results = self
                        .store
                        .search_messages_global(&self.search_query, self.global_search_filter, 60)
                        .unwrap_or_default();
                }
            }
            UiMsg::SelectGlobalSearchFilter(f) => {
                self.global_search_filter = f;
                self.global_search_results = self
                    .store
                    .search_messages_global(&self.search_query, self.global_search_filter, 60)
                    .unwrap_or_default();
            }
            UiMsg::SettingsSearchChanged(q) => self.settings_search = q,
            UiMsg::PickerSearchChanged(q) => self.picker_search = q,
            UiMsg::ChatSearchChanged(q) => self.chat_search_query = q,
            UiMsg::ParticipantSearchChanged(q) => self.participant_search = q,
            UiMsg::SetRightDrawer(mode) => {
                if self.right_drawer == mode {
                    self.right_drawer = RightDrawerMode::Closed;
                } else {
                    self.right_drawer = mode;
                    if mode == RightDrawerMode::MediaGallery {
                        if let Some(jid) = &self.selected_jid {
                            self.gallery_messages =
                                self.store.list_chat_media(jid, 100).unwrap_or_default();
                            self.warm_media_handles_for_messages();
                        }
                    } else if mode == RightDrawerMode::ContactInfo {
                        if let Some(jid) = &self.selected_jid {
                            if jid.as_str().ends_with("@g.us") {
                                let _ = self.cmd_tx.try_send(WaCommand::FetchGroupInfo {
                                    jid: jid.as_str().to_string(),
                                });
                            }
                        }
                    }
                }
                self.close_popovers();
                self.last_frame = Some(Instant::now());
            }
            UiMsg::SelectMediaGalleryTab(t) => self.media_gallery_tab = t,
            UiMsg::ToggleChatMenu => {
                self.show_chat_menu = !self.show_chat_menu;
                self.show_header_menu = false;
                self.show_attach_menu = false;
                self.show_picker = false;
                self.last_frame = Some(Instant::now());
            }
            UiMsg::ToggleHeaderMenu => {
                self.show_header_menu = !self.show_header_menu;
                self.show_chat_menu = false;
                self.show_attach_menu = false;
                self.show_picker = false;
                self.last_frame = Some(Instant::now());
            }
            UiMsg::DismissOverlays => {
                self.close_popovers();
                self.action_menu_msg = None;
                self.chat_context_menu_jid = None;
                self.chat_area_context_pos = None;
                self.reacting_to_msg = None;
                self.inline_modal = InlineModal::None;
                self.sticker_preview = None;
            }
            UiMsg::CloseChat => {
                self.save_current_draft();
                self.selected_jid = None;
                self.messages.clear();
                self.right_drawer = RightDrawerMode::Closed;
                self.chat_area_context_pos = None;
                self.close_popovers();
            }
            UiMsg::ClearCurrentChat => {
                if let Some(jid) = &self.selected_jid {
                    let _ = self.store.clear_chat_messages(jid);
                    self.messages.clear();
                    self.chats = self.store.list_chats().unwrap_or_default();
                    let _ = self.cmd_tx.try_send(WaCommand::ClearChat { chat_jid: jid.clone() });
                }
                self.close_popovers();
            }
            UiMsg::DeleteCurrentChat => {
                if let Some(jid) = self.selected_jid.take() {
                    let _ = self.store.delete_chat(&jid);
                    self.messages.clear();
                    self.chats = self.store.list_chats().unwrap_or_default();
                    self.right_drawer = RightDrawerMode::Closed;
                    let _ = self.cmd_tx.try_send(WaCommand::DeleteChat { chat_jid: jid });
                }
                self.close_popovers();
            }
            UiMsg::DismissNotice => self.notice_banner = None,
            UiMsg::OpenInlineModal(modal) => {
                self.inline_modal = modal;
                self.action_menu_msg = None;
                self.close_popovers();
            }
            UiMsg::PollQuestionChanged(v) => self.poll_question = v,
            UiMsg::PollOptionChanged(idx, v) => {
                if let Some(slot) = self.poll_options.get_mut(idx) {
                    *slot = v;
                }
            }
            UiMsg::AddPollOption => {
                if self.poll_options.len() < 6 {
                    self.poll_options.push(String::new());
                }
            }
            UiMsg::TogglePollMulti => self.poll_multi = !self.poll_multi,
            UiMsg::SubmitPoll => {
                if let Some(chat_jid) = self.selected_jid.clone() {
                    let q = self.poll_question.trim().to_string();
                    let opts: Vec<String> = self
                        .poll_options
                        .iter()
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .collect();
                    if !q.is_empty() && opts.len() >= 2 {
                        let selectable_count = if self.poll_multi { 0 } else { 1 };
                        let rich = RichMessagePayload {
                            poll: Some(PollData {
                                question: q.clone(),
                                options: opts
                                    .iter()
                                    .map(|name| PollOptionData {
                                        name: name.clone(),
                                        votes: 0,
                                    })
                                    .collect(),
                                selectable_count,
                                my_selected: Vec::new(),
                                creator_jid: self.own_jid.clone().unwrap_or_default(),
                                message_secret: Vec::new(),
                                is_quiz: false,
                                voter_records: Vec::new(),
                            }),
                            ..Default::default()
                        };
                        let local_id = self.record_local_outgoing(&chat_jid, String::new(), None, None, false, rich);
                        let _ = self.cmd_tx.try_send(WaCommand::CreatePoll {
                            local_id,
                            chat_jid,
                            question: q,
                            options: opts,
                            selectable_count,
                            quiz_correct_index: None,
                        });
                        self.poll_question.clear();
                        self.poll_options = vec![String::new(), String::new()];
                        self.inline_modal = InlineModal::None;
                        return self.snap_timeline_bottom();
                    }
                }
            }
            UiMsg::EventTitleChanged(v) => self.event_title = v,
            UiMsg::EventDescChanged(v) => self.event_desc = v,
            UiMsg::EventLocChanged(v) => self.event_loc = v,
            UiMsg::EventTimeChanged(v) => self.event_time = v,
            UiMsg::SubmitEvent => {
                if let Some(chat_jid) = self.selected_jid.clone() {
                    let name = self.event_title.trim().to_string();
                    if !name.is_empty() {
                        let hours: i64 = self.event_time.trim().parse().unwrap_or(2).max(1);
                        let start_time = Some(now_unix_secs() + hours * 3600);
                        let description = (!self.event_desc.trim().is_empty())
                            .then(|| self.event_desc.trim().to_string());
                        let location = (!self.event_loc.trim().is_empty())
                            .then(|| self.event_loc.trim().to_string());
                        let rich = RichMessagePayload {
                            event: Some(EventData {
                                name: name.clone(),
                                description: description.clone(),
                                start_time,
                                location: location.clone(),
                                join_link: None,
                                my_rsvp: None,
                                creator_jid: self.own_jid.clone().unwrap_or_default(),
                                message_secret: Vec::new(),
                            }),
                            ..Default::default()
                        };
                        let local_id = self.record_local_outgoing(&chat_jid, String::new(), None, None, false, rich);
                        let _ = self.cmd_tx.try_send(WaCommand::CreateEvent {
                            local_id,
                            chat_jid,
                            name,
                            description,
                            start_time,
                            location,
                        });
                        self.event_title.clear();
                        self.event_desc.clear();
                        self.event_loc.clear();
                        self.inline_modal = InlineModal::None;
                        return self.snap_timeline_bottom();
                    }
                }
            }
            UiMsg::PickContactQuick(name, phone) => {
                self.contact_name_draft = name;
                self.contact_phone_draft = phone;
            }
            UiMsg::ContactNameChanged(v) => self.contact_name_draft = v,
            UiMsg::ContactPhoneChanged(v) => self.contact_phone_draft = v,
            UiMsg::SubmitContactCard => {
                if let Some(chat_jid) = self.selected_jid.clone() {
                    let name = self.contact_name_draft.trim().to_string();
                    let phone = self.contact_phone_draft.trim().to_string();
                    if !name.is_empty() && !phone.is_empty() {
                        let vcard = formatting::build_vcard(&name, &phone);
                        let rich = RichMessagePayload {
                            contact: Some(ContactCardData {
                                display_name: name.clone(),
                                phone,
                                vcard: vcard.clone(),
                            }),
                            ..Default::default()
                        };
                        let local_id = self.record_local_outgoing(&chat_jid, String::new(), None, None, false, rich);
                        let _ = self.cmd_tx.try_send(WaCommand::SendContactCard {
                            local_id,
                            chat_jid,
                            display_name: name,
                            vcard,
                        });
                        self.contact_name_draft.clear();
                        self.contact_phone_draft.clear();
                        self.inline_modal = InlineModal::None;
                        return self.snap_timeline_bottom();
                    }
                }
            }
            UiMsg::LocNameChanged(v) => self.loc_name_draft = v,
            UiMsg::LocAddrChanged(v) => self.loc_addr_draft = v,
            UiMsg::LocLatChanged(v) => self.loc_lat_draft = v,
            UiMsg::LocLngChanged(v) => self.loc_lng_draft = v,
            UiMsg::SubmitLocation => {
                if let Some(chat_jid) = self.selected_jid.clone() {
                    if let (Ok(lat), Ok(lng)) = (
                        self.loc_lat_draft.trim().parse::<f64>(),
                        self.loc_lng_draft.trim().parse::<f64>(),
                    ) {
                        let name = (!self.loc_name_draft.trim().is_empty())
                            .then(|| self.loc_name_draft.trim().to_string());
                        let address = (!self.loc_addr_draft.trim().is_empty())
                            .then(|| self.loc_addr_draft.trim().to_string());
                        let rich = RichMessagePayload {
                            location: Some(LocationData {
                                latitude: lat,
                                longitude: lng,
                                name: name.clone(),
                                address: address.clone(),
                            }),
                            ..Default::default()
                        };
                        let local_id = self.record_local_outgoing(&chat_jid, String::new(), None, None, false, rich);
                        let _ = self.cmd_tx.try_send(WaCommand::SendLocation {
                            local_id,
                            chat_jid,
                            latitude: lat,
                            longitude: lng,
                            name,
                            address,
                        });
                        self.loc_name_draft.clear();
                        self.loc_addr_draft.clear();
                        self.loc_lat_draft.clear();
                        self.loc_lng_draft.clear();
                        self.inline_modal = InlineModal::None;
                        return self.snap_timeline_bottom();
                    } else {
                        self.notice_banner = Some("Enter valid decimal latitude and longitude.".to_string());
                    }
                }
            }
            UiMsg::NewGroupSubjectChanged(v) => self.new_group_subject = v,
            UiMsg::NewGroupPhonesChanged(v) => self.new_group_phones = v,
            UiMsg::SubmitNewGroup => {
                let subject = self.new_group_subject.trim().to_string();
                let phones: Vec<String> = self
                    .new_group_phones
                    .split(',')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect();
                if !subject.is_empty() && !phones.is_empty() {
                    let _ = self.cmd_tx.try_send(WaCommand::CreateGroup {
                        subject,
                        participant_phones: phones,
                    });
                    self.new_group_subject.clear();
                    self.new_group_phones.clear();
                    self.inline_modal = InlineModal::None;
                }
            }
            UiMsg::OpenMessageActions(mid) => {
                let (cx, cy) = last_cursor_pos();
                self.action_menu_msg = Some((mid, cx, cy));
                self.chat_context_menu_jid = None;
                self.chat_area_context_pos = None;
                self.close_popovers();
            }
            UiMsg::HoverMessage(mid) => {
                if self.hovered_msg != mid && mid.is_some() {
                    self.hover_bar_anim = if self.settings.reduced_motion { 1.0 } else { 0.0 };
                }
                self.hovered_msg = mid;
            }
            UiMsg::OpenChatContextMenu(jid) => {
                let (cx, cy) = last_cursor_pos();
                self.chat_context_menu_jid = Some((jid, cx, cy));
                self.action_menu_msg = None;
                self.chat_area_context_pos = None;
                self.close_popovers();
            }
            UiMsg::OpenChatAreaContextMenu => {
                let (cx, cy) = last_cursor_pos();
                self.chat_area_context_pos = Some((cx, cy));
                self.action_menu_msg = None;
                self.chat_context_menu_jid = None;
                self.close_popovers();
            }
            UiMsg::OpenReactionEmojiPicker(mid) => {
                self.action_menu_msg = None;
                self.reacting_to_msg = Some(mid);
                self.picker_mode = PickerMode::Emoji;
                self.show_picker = true;
                self.last_frame = Some(Instant::now());
            }
            UiMsg::SelectEmojiCategory(cat) => {
                self.emoji_category = cat;
                self.picker_search.clear();
            }
            UiMsg::SelectEmojiSkinTone(tone) => {
                self.emoji_skin_tone = tone;
            }
            UiMsg::ReactToMessage(mid, emoji) => {
                self.action_menu_msg = None;
                self.reacting_to_msg = None;
                self.show_picker = false;
                self.record_recent_emoji(&emoji);
                if let Some(chat_jid) = self.selected_jid.clone() {
                    let me = self.own_jid.clone().unwrap_or_else(|| "me".to_string());
                    if let Some(m) = self.messages.iter_mut().find(|m| m.id == mid) {
                        let already_same = m
                            .reactions
                            .iter()
                            .any(|r| r.sender_jid == me && r.emoji == emoji);
                        let send_emoji = if already_same { String::new() } else { emoji };
                        if !send_emoji.is_empty() && !self.settings.reduced_motion {
                            self.reaction_anims.insert(mid.clone(), (send_emoji.clone(), 0.0));
                        }
                        if let Ok(updated) = self.store.upsert_reaction(&mid, &me, &send_emoji) {
                            m.reactions = updated;
                        }
                        let from_me = matches!(m.direction, MessageDirection::Outgoing);
                        let participant = if !from_me && chat_jid.as_str().ends_with("@g.us") {
                            Some(m.sender.clone())
                        } else {
                            None
                        };
                        let _ = self.cmd_tx.try_send(WaCommand::SendReaction {
                            chat_jid,
                            message_id: mid,
                            from_me,
                            participant,
                            emoji: send_emoji,
                        });
                    }
                }
            }
            UiMsg::BeginReply(mid) => {
                self.action_menu_msg = None;
                self.editing_msg = None;
                if let Some(m) = self.messages.iter().find(|m| m.id == mid) {
                    let preview = if m.body.is_empty() {
                        m.media
                            .as_ref()
                            .map(|a| a.kind.sidebar_label().to_string())
                            .unwrap_or_else(|| "Message".to_string())
                    } else {
                        m.body.clone()
                    };
                    self.replying_to = Some(ReplyQuote {
                        message_id: m.id.as_str().to_string(),
                        sender: clean_display_name(&m.sender, &m.sender),
                        preview,
                    });
                }
            }
            UiMsg::CancelReplyOrEdit => {
                self.replying_to = None;
                self.editing_msg = None;
            }
            UiMsg::BeginEditMessage(mid) => {
                self.action_menu_msg = None;
                self.replying_to = None;
                if let Some(m) = self.messages.iter().find(|m| m.id == mid) {
                    self.composer = text_editor::Content::with_text(&m.body);
                    self.editing_msg = Some(mid);
                }
            }
            UiMsg::OpenForwardModal(mid) => {
                self.action_menu_msg = None;
                self.forward_source_msg = Some(mid);
                self.inline_modal = InlineModal::Forward;
            }
            UiMsg::ConfirmForwardToChat(target_jid) => {
                if let Some(src_id) = self.forward_source_msg.take() {
                    if let Some(m) = self.messages.iter().find(|m| m.id == src_id).cloned() {
                        let eph = self.active_chat_ephemeral_secs(&target_jid);
                        let forwarded_media = m
                            .media
                            .as_ref()
                            .filter(|a| a.local_path.as_ref().is_some_and(|p| p.exists()))
                            .cloned();
                        let fallback_text = if m.body.is_empty() {
                            m.media
                                .as_ref()
                                .map(|a| a.sidebar_preview(""))
                                .unwrap_or_default()
                        } else {
                            m.body.clone()
                        };
                        let local_id = self.record_local_outgoing(
                            &target_jid,
                            fallback_text.clone(),
                            forwarded_media,
                            None,
                            true,
                            RichMessagePayload::default(),
                        );
                        let _ = self.cmd_tx.try_send(WaCommand::ForwardMessage {
                            local_id,
                            target_jid,
                            source_msg_id: src_id,
                            fallback_text,
                            ephemeral_secs: eph,
                        });
                        self.notice_banner = Some("Forwarded message via WhatsApp forward protocol.".to_string());
                    }
                }
                self.inline_modal = InlineModal::None;
            }
            UiMsg::CopyMessageText(txt) => {
                self.action_menu_msg = None;
                if !txt.is_empty() {
                    return clipboard::write(txt);
                }
            }
            UiMsg::DeleteMessageForMe(mid) => {
                self.action_menu_msg = None;
                if let (Some(chat_jid), Some(m)) =
                    (self.selected_jid.clone(), self.messages.iter().find(|m| m.id == mid))
                {
                    let _ = self.cmd_tx.try_send(WaCommand::DeleteMessageForMe {
                        chat_jid,
                        message_id: mid.clone(),
                        from_me: matches!(m.direction, MessageDirection::Outgoing),
                        ts: m.ts,
                    });
                }
                let _ = self.store.delete_message_local(&mid);
                self.messages.retain(|m| m.id != mid);
            }
            UiMsg::RevokeMessageForEveryone(mid) => {
                self.action_menu_msg = None;
                let _ = self.store.mark_message_deleted(&mid);
                if let Some(m) = self.messages.iter_mut().find(|m| m.id == mid) {
                    m.deleted = true;
                    m.body.clear();
                    m.media = None;
                }
                if let Some(chat_jid) = self.selected_jid.clone() {
                    let _ = self.cmd_tx.try_send(WaCommand::RevokeMessage {
                        chat_jid,
                        message_id: mid,
                    });
                }
            }
            UiMsg::PinSpecificMessageWithDuration(mid, duration) => {
                self.action_menu_msg = None;
                if let (Some(chat_jid), Some(m)) =
                    (self.selected_jid.clone(), self.messages.iter().find(|m| m.id == mid))
                {
                    let prev = truncate_single_line(
                        if m.body.is_empty() { "Pinned media" } else { &m.body },
                        64,
                    );
                    let _ = self.store.set_pinned_message(&chat_jid, &mid, &prev);
                    self.pinned_by_chat
                        .insert(chat_jid.as_str().to_string(), (mid.as_str().to_string(), prev));
                    let _ = self.cmd_tx.try_send(WaCommand::PinMessage {
                        chat_jid,
                        message_id: mid,
                        from_me: matches!(m.direction, MessageDirection::Outgoing),
                        unpin: false,
                        duration,
                    });
                }
            }
            UiMsg::InspectMessage(mid) => {
                self.action_menu_msg = None;
                let receipts = self.store.list_message_receipts(mid.as_str());
                let mut av_batch = Vec::new();
                for r in &receipts {
                    let user = formatting::strip_jid_user(&r.participant_jid);
                    if r.participant_jid.ends_with("@lid") && !self.contact_directory.contains_key(user) {
                        let _ = self.cmd_tx.try_send(WaCommand::ResolveLid {
                            jid: r.participant_jid.clone(),
                        });
                    }
                    let av_key = if let Some((pn, _)) = self.contact_directory.get(user) {
                        if !pn.is_empty() {
                            format!("{pn}@s.whatsapp.net")
                        } else {
                            r.participant_jid.clone()
                        }
                    } else {
                        r.participant_jid.clone()
                    };
                    if !self.avatar_requested.contains(&av_key) && !self.avatars.contains_key(&av_key) {
                        self.avatar_requested.insert(av_key.clone());
                        av_batch.push(av_key);
                    }
                }
                if !av_batch.is_empty() {
                    let _ = self.cmd_tx.try_send(WaCommand::FetchAvatarsBatch { jids: av_batch });
                }
                self.inspected_msg_id = Some(mid);
                self.right_drawer = RightDrawerMode::MessageInfo;
                self.last_frame = Some(Instant::now());
            }
            UiMsg::JumpToMessage(mid) => {
                self.highlighted_msg = Some((mid.clone(), 1.2));
                self.last_frame = Some(Instant::now());
                if let Some(idx) = self.messages.iter().position(|m| m.id == mid) {
                    let frac = if self.messages.len() <= 1 {
                        1.0
                    } else {
                        idx as f32 / (self.messages.len() - 1) as f32
                    };
                    return scrollable::snap_to(
                        self.timeline_scroll_id.clone(),
                        scrollable::RelativeOffset { x: 0.0, y: frac },
                    );
                }
            }
            UiMsg::MarkAllRead => {
                let _ = self.store.mark_all_read();
                for c in &self.chats {
                    if c.unread > 0 {
                        let _ = self.cmd_tx.try_send(WaCommand::MarkChatRead {
                            chat_jid: c.jid.clone(),
                            message_ids: Vec::new(),
                            read: true,
                        });
                    }
                }
                self.chats = self.store.list_chats().unwrap_or_default();
                self.close_popovers();
            }
            UiMsg::UnpinCurrentChat => {
                if let Some(jid) = self.selected_jid.clone() {
                    if let Some((mid, _)) = self.pinned_by_chat.remove(jid.as_str()) {
                        let _ = self.store.clear_pinned_message(&jid);
                        let _ = self.cmd_tx.try_send(WaCommand::PinMessage {
                            chat_jid: jid,
                            message_id: MessageId::new(mid),
                            from_me: true,
                            unpin: true,
                            duration: PinDurationChoice::Days7,
                        });
                    }
                }
            }
            UiMsg::ToggleNewChat => {
                self.show_new_chat = !self.show_new_chat;
                self.active_tab = SidebarTab::Chats;
                if !self.show_new_chat {
                    self.new_chat_search.clear();
                    self.phone_check_status = None;
                }
            }
            UiMsg::NewChatSearchChanged(val) => {
                self.new_chat_search = val.clone();
                self.new_chat_phone = val;
                self.phone_check_status = None;
            }
            UiMsg::CheckNewChatPhone => {
                let digits: String = self
                    .new_chat_search
                    .chars()
                    .filter(|c| c.is_ascii_digit())
                    .collect();
                if digits.len() >= 7 {
                    let _ = self.cmd_tx.try_send(WaCommand::CheckPhoneOnWhatsApp { phone: digits });
                }
            }
            UiMsg::StartNewChat => {
                let digits: String = self
                    .new_chat_phone
                    .chars()
                    .filter(|c| c.is_ascii_digit())
                    .collect();
                if !digits.is_empty() {
                    let jid = Jid::new(format!("{digits}@s.whatsapp.net"));
                    self.new_chat_phone.clear();
                    self.new_chat_search.clear();
                    self.phone_check_status = None;
                    self.show_new_chat = false;
                    return self.update(UiMsg::SelectChat(jid));
                }
            }
            UiMsg::ToggleAttachMenu => {
                self.show_attach_menu = !self.show_attach_menu;
                if self.show_attach_menu {
                    self.show_picker = false;
                    self.show_chat_menu = false;
                    self.show_header_menu = false;
                }
                self.last_frame = Some(Instant::now());
            }
            UiMsg::TogglePicker => {
                self.show_picker = !self.show_picker;
                self.reacting_to_msg = None;
                if self.show_picker {
                    self.show_attach_menu = false;
                    self.show_chat_menu = false;
                    self.show_header_menu = false;
                } else {
                    emoji_sprites::trim_to_core();
                    os_integration::trim_working_set();
                }
                self.last_frame = Some(Instant::now());
            }
            UiMsg::SelectPickerMode(mode) => {
                self.picker_mode = mode;
                if mode == PickerMode::Gif
                    && self.settings.tenor_gifs_enabled
                    && self.gif_results.is_empty()
                    && !self.gifs_loading
                {
                    self.gifs_loading = true;
                    self.gif_error = None;
                    let _ = self.cmd_tx.try_send(WaCommand::SearchGifs {
                        query: self.picker_search.clone(),
                        api_key: self.settings.gif_api_key.clone(),
                    });
                }
            }
            UiMsg::SearchGifs => {
                if self.picker_mode == PickerMode::Gif && self.settings.tenor_gifs_enabled {
                    self.gifs_loading = true;
                    self.gif_error = None;
                    let _ = self.cmd_tx.try_send(WaCommand::SearchGifs {
                        query: self.picker_search.clone(),
                        api_key: self.settings.gif_api_key.clone(),
                    });
                }
            }
            UiMsg::PickLocalGif => {
                self.show_picker = false;
                if let Some(chat_jid) = self.selected_jid.clone() {
                    if let Some(path) = rfd::FileDialog::new()
                        .add_filter("Animated GIF / MP4", &["gif", "mp4", "webm"])
                        .pick_file()
                    {
                        let fsize = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                        let fname = path
                            .file_name()
                            .map(|s| s.to_string_lossy().to_string())
                            .unwrap_or_else(|| "Animation.gif".to_string());
                        let mut thumb_path = None;
                        if let Ok(img) = ::image::open(&path) {
                            if let Ok(jpg) = media_cache::encode_jpeg_thumbnail(&img, 360) {
                                let tp = media_cache::persist_inline_thumbnail(
                                    &self.media_dir,
                                    &format!("lgif_{}", now_unix_nanos()),
                                    &jpg,
                                );
                                if let Some(ref p) = tp {
                                    self.cache_media_handle(p.clone(), image::Handle::from_bytes(jpg));
                                }
                                thumb_path = tp;
                            }
                        }
                        let att = MediaAttachment {
                            kind: MediaKind::Gif,
                            local_path: Some(path.clone()),
                            thumb_path,
                            file_name: Some(fname),
                            mime_type: Some("video/mp4".to_string()),
                            file_size: fsize,
                            width: None,
                            height: None,
                        };
                        let local_id = self.record_local_outgoing(
                            &chat_jid,
                            String::new(),
                            Some(att),
                            None,
                            false,
                            RichMessagePayload::default(),
                        );
                        let _ = self.cmd_tx.try_send(WaCommand::SendLocalGif {
                            local_id,
                            chat_jid,
                            path,
                        });
                        return self.snap_timeline_bottom();
                    }
                }
            }
            UiMsg::SaveMediaAs(src_path, suggested_name) => {
                self.action_menu_msg = None;
                let src_path = self.resolve_media_path(&src_path);
                if !src_path.exists() {
                    self.notice_banner = Some("Cached media file is missing on disk.".to_string());
                } else if let Some(dest) = rfd::FileDialog::new()
                    .set_file_name(&suggested_name)
                    .save_file()
                {
                    match std::fs::copy(&src_path, &dest) {
                        Ok(_) => {
                            self.notice_banner = Some(format!("Saved file to {}", dest.display()));
                        }
                        Err(e) => {
                            self.notice_banner = Some(format!("Save failed: {e}"));
                        }
                    }
                }
            }
            UiMsg::RequestDownloadMedia(mid) => {
                self.action_menu_msg = None;
                if let Some(m) = self.messages.iter().find(|m| m.id == mid) {
                    if let Some(att) = &m.media {
                        let _ = self.cmd_tx.try_send(WaCommand::DownloadMedia {
                            message_id: mid,
                            chat_jid: m.chat_jid.clone(),
                            kind: att.kind,
                            mime_type: att.mime_type.clone(),
                            file_name: att.file_name.clone(),
                            sender_jid: Some(m.sender.clone()),
                            from_me: matches!(m.direction, MessageDirection::Outgoing),
                            view_once_meta: m.rich.view_once_meta.clone(),
                        });
                        self.notice_banner = Some("Downloading media from WhatsApp...".to_string());
                    }
                }
            }
            UiMsg::SendGifItem(idx) => {
                self.show_picker = false;
                if let (Some(chat_jid), Some(item)) =
                    (self.selected_jid.clone(), self.gif_results.get(idx))
                {
                    let mp4_url = item.mp4_url.clone();
                    let preview_bytes = item.preview_bytes.clone();
                    let ts_id = format!("gif-{}", now_unix_nanos());
                    let thumb_path =
                        media_cache::persist_inline_thumbnail(&self.media_dir, &ts_id, &preview_bytes);
                    if let Some(ref tp) = thumb_path {
                        self.cache_media_handle(tp.clone(), image::Handle::from_bytes(preview_bytes));
                    }
                    let att = MediaAttachment {
                        kind: MediaKind::Gif,
                        local_path: thumb_path.clone(),
                        thumb_path,
                        file_name: Some("Animation.gif".to_string()),
                        mime_type: Some("video/mp4".to_string()),
                        file_size: 0,
                        width: None,
                        height: None,
                    };
                    let local_id = self.record_local_outgoing(
                        &chat_jid,
                        String::new(),
                        Some(att),
                        None,
                        false,
                        RichMessagePayload::default(),
                    );
                    let _ = self.cmd_tx.try_send(WaCommand::SendGif {
                        local_id,
                        chat_jid,
                        mp4_url,
                    });
                    return self.snap_timeline_bottom();
                }
            }
            UiMsg::CreateSticker => {
                self.close_popovers();
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("Images", &["png", "jpg", "jpeg", "webp"])
                    .pick_file()
                {
                    match convert_to_whatsapp_webp_sticker(&path) {
                        Ok(webp_bytes) => {
                            let saved_path =
                                self.stickers_dir.join(format!("sticker_{}.webp", now_unix_secs()));
                            let _ = std::fs::write(&saved_path, &webp_bytes);
                            let handle = image::Handle::from_bytes(webp_bytes.clone());
                            self.cache_media_handle(saved_path.clone(), handle.clone());
                            self.local_stickers.insert(
                                0,
                                LocalSticker {
                                    path: saved_path.clone(),
                                    sha256: sha256_hex(&webp_bytes),
                                    handle,
                                },
                            );
                            if let Some(chat_jid) = self.selected_jid.clone() {
                                let att = MediaAttachment {
                                    kind: MediaKind::Sticker,
                                    local_path: Some(saved_path.clone()),
                                    thumb_path: Some(saved_path),
                                    file_name: Some("sticker.webp".to_string()),
                                    mime_type: Some("image/webp".to_string()),
                                    file_size: webp_bytes.len() as u64,
                                    width: Some(512),
                                    height: Some(512),
                                };
                                let local_id = self.record_local_outgoing(
                                    &chat_jid,
                                    String::new(),
                                    Some(att),
                                    None,
                                    false,
                                    RichMessagePayload::default(),
                                );
                                let _ = self.cmd_tx.try_send(WaCommand::SendSticker {
                                    local_id,
                                    chat_jid,
                                    webp_bytes,
                                });
                                return self.snap_timeline_bottom();
                            }
                        }
                        Err(e) => {
                            self.notice_banner = Some(format!("Sticker conversion failed: {e}"));
                        }
                    }
                }
            }
            UiMsg::SendSavedSticker(idx) => {
                self.show_picker = false;
                if let (Some(chat_jid), Some(st)) =
                    (self.selected_jid.clone(), self.local_stickers.get(idx))
                {
                    if let Ok(webp_bytes) = std::fs::read(&st.path) {
                        let st_path = st.path.clone();
                        self.cache_media_handle(st_path.clone(), st.handle.clone());
                        let att = MediaAttachment {
                            kind: MediaKind::Sticker,
                            local_path: Some(st_path.clone()),
                            thumb_path: Some(st_path),
                            file_name: Some("sticker.webp".to_string()),
                            mime_type: Some("image/webp".to_string()),
                            file_size: webp_bytes.len() as u64,
                            width: Some(512),
                            height: Some(512),
                        };
                        let local_id = self.record_local_outgoing(
                            &chat_jid,
                            String::new(),
                            Some(att),
                            None,
                            false,
                            RichMessagePayload::default(),
                        );
                        let _ = self.cmd_tx.try_send(WaCommand::SendSticker {
                            local_id,
                            chat_jid,
                            webp_bytes,
                        });
                        return self.snap_timeline_bottom();
                    }
                }
            }
            UiMsg::RemoveSavedSticker(idx) => {
                if idx < self.local_stickers.len() {
                    let removed = self.local_stickers.remove(idx);
                    let _ = std::fs::remove_file(&removed.path);
                    self.notice_banner = Some("Removed sticker from Favorites.".to_string());
                }
            }
            UiMsg::AttachPhoto => {
                self.close_popovers();
                if self.selected_jid.is_some() {
                    if let Some(path) = rfd::FileDialog::new()
                        .add_filter(
                            "Photos & Videos",
                            &["png", "jpg", "jpeg", "webp", "mp4", "mov", "webm"],
                        )
                        .pick_file()
                    {
                        self.stage_outgoing_attachment(&path, MediaKind::Image);
                    }
                }
            }
            UiMsg::AttachDocument => {
                self.close_popovers();
                if self.selected_jid.is_some() {
                    if let Some(path) = rfd::FileDialog::new().pick_file() {
                        self.stage_outgoing_attachment(&path, MediaKind::Document);
                    }
                }
            }
            UiMsg::AttachAudio => {
                self.close_popovers();
                if self.selected_jid.is_some() {
                    if let Some(path) = rfd::FileDialog::new()
                        .add_filter("Audio", &["mp3", "ogg", "opus", "wav", "m4a"])
                        .pick_file()
                    {
                        self.stage_outgoing_attachment(&path, MediaKind::Audio);
                    }
                }
            }
            UiMsg::StartVoiceRecording => {
                if let Some(chat_jid) = self.selected_jid.clone() {
                    let out_path = self.media_dir.join(format!("ptt_{}.ogg", now_unix_nanos()));
                    self.active_audio_player = None;
                    match NativeVoiceRecorder::start(out_path, &self.settings.audio_input_device) {
                        Ok(rec) => {
                            self.voice_recorder = Some((rec, Instant::now()));
                            self.last_frame = Some(Instant::now());
                            let _ = self.cmd_tx.try_send(WaCommand::SendChatState {
                                chat_jid,
                                activity: ChatActivityKind::RecordingAudio,
                            });
                        }
                        Err(e) => {
                            self.notice_banner = Some(e.to_string());
                        }
                    }
                }
            }
            UiMsg::DiscardVoiceRecording => {
                if let Some((rec, _)) = self.voice_recorder.take() {
                    self.active_audio_player = None;
                    rec.discard();
                    if let Some(chat_jid) = self.selected_jid.clone() {
                        let _ = self.cmd_tx.try_send(WaCommand::SendChatState {
                            chat_jid,
                            activity: ChatActivityKind::Idle,
                        });
                    }
                }
            }
            UiMsg::StopAndSendVoiceRecording => {
                if let (Some(chat_jid), Some((rec, _))) =
                    (self.selected_jid.clone(), self.voice_recorder.take())
                {
                    self.active_audio_player = None;
                    let _ = self.cmd_tx.try_send(WaCommand::SendChatState {
                        chat_jid: chat_jid.clone(),
                        activity: ChatActivityKind::Idle,
                    });
                    match rec.finish_encode() {
                        Ok(recorded) => {
                            let fsize = std::fs::metadata(&recorded.path).map(|m| m.len()).unwrap_or(0);
                            let att = MediaAttachment {
                                kind: MediaKind::Audio,
                                local_path: Some(recorded.path.clone()),
                                thumb_path: None,
                                file_name: Some("Voice message".to_string()),
                                mime_type: Some("audio/ogg; codecs=opus".to_string()),
                                file_size: fsize,
                                width: None,
                                height: None,
                            };
                            let vo = self.voice_view_once;
                            self.voice_view_once = false;
                            let local_id = self.record_local_outgoing(
                                &chat_jid,
                                String::new(),
                                Some(att),
                                None,
                                false,
                                RichMessagePayload {
                                    is_ptt: true,
                                    view_once: vo,
                                    audio_waveform: recorded.waveform.clone(),
                                    audio_duration_secs: recorded.duration_secs,
                                    ..Default::default()
                                },
                            );
                            let eph = self.active_chat_ephemeral_secs(&chat_jid);
                            let _ = self.cmd_tx.try_send(WaCommand::SendAudio {
                                local_id,
                                chat_jid,
                                path: recorded.path,
                                mime_type: Some("audio/ogg; codecs=opus".to_string()),
                                ptt: true,
                                view_once: vo,
                                duration_secs: Some(recorded.duration_secs),
                                waveform: Some(recorded.waveform),
                                ephemeral_secs: eph,
                            });
                            return self.snap_timeline_bottom();
                        }
                        Err(e) => {
                            self.notice_banner = Some(format!("Voice recording error: {e}"));
                        }
                    }
                }
            }
            UiMsg::PendingCaptionChanged(val) => {
                if let Some(pending) = self.pending_attachments.get_mut(self.active_pending_idx) {
                    pending.caption = val;
                }
            }
            UiMsg::SelectPendingAttachment(idx) => {
                if idx < self.pending_attachments.len() {
                    self.active_pending_idx = idx;
                }
            }
            UiMsg::RemovePendingAttachment(idx) => {
                if idx < self.pending_attachments.len() {
                    self.pending_attachments.remove(idx);
                    if self.active_pending_idx >= self.pending_attachments.len() {
                        self.active_pending_idx = self.pending_attachments.len().saturating_sub(1);
                    }
                }
            }
            UiMsg::AddMorePendingMedia => {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter(
                        "Photos & Videos",
                        &["png", "jpg", "jpeg", "webp", "mp4", "mov", "webm"],
                    )
                    .pick_file()
                {
                    self.stage_outgoing_attachment(&path, MediaKind::Image);
                }
            }
            UiMsg::RotatePendingImage => {
                if let Some(cur) = self.pending_attachments.get_mut(self.active_pending_idx) {
                    if let Some(cur_path) = cur.attachment.local_path.clone() {
                        match media_cache::rotate_staged_image(&self.media_dir, &cur_path, cur.hd) {
                            Ok(prepared) => {
                                cur.attachment = prepared.attachment;
                                cur.wa_jpeg_thumb = prepared.wa_jpeg_thumb;
                                cur.preview_handle = prepared.preview_bytes.map(image::Handle::from_bytes);
                            }
                            Err(e) => {
                                self.notice_banner = Some(format!("Rotate failed: {e}"));
                            }
                        }
                    }
                }
            }
            UiMsg::TogglePendingHd => {
                if let Some(cur) = self.pending_attachments.get_mut(self.active_pending_idx) {
                    let next_hd = !cur.hd;
                    let src = cur.src_path.clone();
                    let kind = cur.attachment.kind;
                    match media_cache::prepare_outgoing_media_with_quality(
                        &self.media_dir,
                        &src,
                        kind,
                        next_hd,
                    ) {
                        Ok(prepared) => {
                            cur.hd = next_hd;
                            cur.attachment = prepared.attachment;
                            cur.wa_jpeg_thumb = prepared.wa_jpeg_thumb;
                            cur.preview_handle = prepared.preview_bytes.map(image::Handle::from_bytes);
                        }
                        Err(e) => {
                            self.notice_banner = Some(format!("HD toggle failed: {e}"));
                        }
                    }
                }
            }
            UiMsg::TogglePendingPhotoOrDoc => {
                if let Some(cur) = self.pending_attachments.get_mut(self.active_pending_idx) {
                    let next_kind = if cur.attachment.kind == MediaKind::Image {
                        MediaKind::Document
                    } else {
                        MediaKind::Image
                    };
                    let src = cur.src_path.clone();
                    let hd = cur.hd;
                    match media_cache::prepare_outgoing_media_with_quality(
                        &self.media_dir,
                        &src,
                        next_kind,
                        hd,
                    ) {
                        Ok(prepared) => {
                            cur.attachment = prepared.attachment;
                            cur.wa_jpeg_thumb = prepared.wa_jpeg_thumb;
                            cur.preview_handle = prepared.preview_bytes.map(image::Handle::from_bytes);
                        }
                        Err(e) => {
                            self.notice_banner = Some(format!("Mode switch failed: {e}"));
                        }
                    }
                }
            }
            UiMsg::CancelPendingAttachment => {
                self.pending_attachments.clear();
                self.active_pending_idx = 0;
            }
            UiMsg::SendPendingAttachment => {
                if let Some(chat_jid) = self.selected_jid.clone() {
                    if self.group_compose_restriction(&chat_jid).is_some() {
                        self.pending_attachments.clear();
                        self.active_pending_idx = 0;
                        return Task::none();
                    }
                    let items = std::mem::take(&mut self.pending_attachments);
                    self.active_pending_idx = 0;
                    for pending in items {
                        let caption = pending.caption.trim().to_string();
                        let opt_caption = (!caption.is_empty()).then(|| caption.clone());
                        if let (Some(preview_path), Some(handle)) =
                            (pending.attachment.preview_path(), pending.preview_handle)
                        {
                            self.cache_media_handle(preview_path.to_path_buf(), handle);
                        }
                        let send_path = pending.attachment.local_path.clone();
                        let file_name = pending
                            .attachment
                            .file_name
                            .clone()
                            .unwrap_or_else(|| "attachment".to_string());
                        let mime_type = pending.attachment.mime_type.clone();
                        let kind = pending.attachment.kind;
                        let view_once = pending.view_once;
                        let local_id = self.record_local_outgoing(
                            &chat_jid,
                            caption,
                            Some(pending.attachment),
                            None,
                            false,
                            RichMessagePayload {
                                view_once,
                                ..Default::default()
                            },
                        );

                        if let Some(path) = send_path {
                            let eph = self.active_chat_ephemeral_secs(&chat_jid);
                            let cmd = match kind {
                                MediaKind::Image => WaCommand::SendImage {
                                    local_id,
                                    chat_jid: chat_jid.clone(),
                                    path,
                                    caption: opt_caption,
                                    mime_type,
                                    jpeg_thumbnail: pending.wa_jpeg_thumb,
                                    view_once,
                                    ephemeral_secs: eph,
                                },
                                MediaKind::Video | MediaKind::Gif => WaCommand::SendVideo {
                                    local_id,
                                    chat_jid: chat_jid.clone(),
                                    path,
                                    caption: opt_caption,
                                    mime_type,
                                    view_once,
                                    ptv: pending.ptv,
                                    ephemeral_secs: eph,
                                },
                                MediaKind::Audio => WaCommand::SendAudio {
                                    local_id,
                                    chat_jid: chat_jid.clone(),
                                    path,
                                    mime_type,
                                    ptt: false,
                                    view_once,
                                    duration_secs: None,
                                    waveform: None,
                                    ephemeral_secs: eph,
                                },
                                MediaKind::Document | MediaKind::Sticker => WaCommand::SendDocument {
                                    local_id,
                                    chat_jid: chat_jid.clone(),
                                    path,
                                    file_name,
                                    mime_type,
                                    caption: opt_caption,
                                    view_once,
                                    ephemeral_secs: eph,
                                },
                            };
                            let _ = self.cmd_tx.try_send(cmd);
                        }
                    }
                    return self.snap_timeline_bottom();
                }
            }
            UiMsg::OpenLightbox(display_path, file_name, meta_line, open_path) => {
                let matched_msg = self.messages.iter().find(|m| {
                    m.media.as_ref().is_some_and(|a| {
                        a.local_path.as_ref() == Some(&display_path)
                            || a.thumb_path.as_ref() == Some(&display_path)
                    })
                });
                let resolved_display = self.resolve_media_path(&display_path);
                let open_path = open_path.map(|p| self.resolve_media_path(&p));
                let (sender_name, sender_key, time_label, message_id, starred) =
                    if let Some(m) = matched_msg {
                        let is_out = matches!(m.direction, MessageDirection::Outgoing);
                        let sname = if is_out {
                            "You".to_string()
                        } else {
                            self.resolve_display_name(&m.sender, &m.sender)
                        };
                        let skey = if is_out { "me".to_string() } else { m.sender.clone() };
                        let tlbl = format!(
                            "{} at {}",
                            formatting::format_date_divider(m.ts),
                            formatting::format_local_time(m.ts)
                        );
                        (sname, skey, tlbl, Some(m.id.clone()), m.starred)
                    } else {
                        ("Media".to_string(), "me".to_string(), String::new(), None, false)
                    };

                let handle_opt = std::fs::read(&resolved_display)
                    .ok()
                    .map(image::Handle::from_bytes)
                    .or_else(|| self.media_handles.get(&display_path).cloned())
                    .or_else(|| self.media_handles.get(&resolved_display).cloned());
                if let Some(handle) = handle_opt {
                    let (img_w, img_h) = matched_msg
                        .and_then(|m| m.media.as_ref())
                        .and_then(|a| Some((a.width?, a.height?)))
                        .or_else(|| ::image::image_dimensions(&resolved_display).ok())
                        .unwrap_or((900, 620));
                    // Preload bottom filmstrip thumbnails for all media in this chat so none show blank.
                    let preload_paths: Vec<PathBuf> = self
                        .lightbox_media_list()
                        .into_iter()
                        .filter_map(|g| g.thumb_path)
                        .take(32)
                        .collect();
                    for tp in preload_paths {
                        if !self.media_handles.contains_key(&tp) {
                            let resolved_tp = self.resolve_media_path(&tp);
                            if let Ok(bytes) = std::fs::read(&resolved_tp) {
                                self.cache_media_handle(tp, image::Handle::from_bytes(bytes));
                            }
                        }
                    }
                        self.lightbox_anim = if self.settings.reduced_motion { 1.0 } else { 0.0 };
                    self.lightbox = Some(LightboxMedia {
                        handle,
                        file_name,
                        meta_line,
                        sender_name,
                        sender_key,
                        time_label,
                        message_id,
                        starred,
                        zoom_pct: 100,
                        img_w,
                        img_h,
                        open_path,
                        source_path: display_path,
                        is_view_once: false,
                        is_video: false,
                        video_path: None,
                        video_error: None,
                    });
                } else {
                    self.notice_banner = Some("Preview image is no longer on disk.".to_string());
                }
            }
            UiMsg::OpenVideoLightbox(mid, video_path, file_name, meta_line) => {
                let video_path = self.resolve_media_path(&video_path);
                let matched_msg = self.messages.iter().find(|m| m.id == mid);
                let (sender_name, sender_key, time_label, starred, thumb_opt) =
                    if let Some(m) = matched_msg {
                        let is_out = matches!(m.direction, MessageDirection::Outgoing);
                        let sname = if is_out {
                            "You".to_string()
                        } else {
                            self.resolve_display_name(&m.sender, &m.sender)
                        };
                        let skey = if is_out { "me".to_string() } else { m.sender.clone() };
                        let tlbl = format!(
                            "{} at {}",
                            formatting::format_date_divider(m.ts),
                            formatting::format_local_time(m.ts)
                        );
                        let th = m
                            .media
                            .as_ref()
                            .and_then(|a| a.thumb_path.as_ref())
                            .and_then(|tp| {
                                let rtp = self.resolve_media_path(tp);
                                self.media_handles
                                    .get(tp)
                                    .cloned()
                                    .or_else(|| std::fs::read(&rtp).ok().map(image::Handle::from_bytes))
                            });
                        (sname, skey, tlbl, m.starred, th)
                    } else {
                        ("Video".to_string(), "me".to_string(), String::new(), false, None)
                    };

                self.video_pip_detached = false;
                let mut video_error: Option<String> = None;
                let already_same = self
                    .active_video_player
                    .as_ref()
                    .is_some_and(|vp| vp.id == mid.as_str());
                if !already_same {
                    self.active_video_player = None;
                    self.active_audio_player = None;
                    match InlineVideoPlayer::open_with_audio(
                        mid.as_str().to_string(),
                        video_path.clone(),
                        false,
                        1920,
                        &self.settings.audio_output_device,
                        false,
                    ) {
                        Ok(vp) => {
                            self.active_video_player = Some(vp);
                        }
                        Err(e) => {
                            video_error = Some(e.to_string());
                            self.notice_banner = Some(format!(
                                "Inline video decode unavailable ({e}); click external icon to open."
                            ));
                        }
                    }
                } else if let Some(vp) = self.active_video_player.as_mut() {
                    vp.set_max_edge(1920);
                    if !vp.playing {
                        vp.toggle_play();
                    }
                }
                let fallback_handle = self
                    .active_video_player
                    .as_ref()
                    .and_then(|vp| vp.current_handle().cloned())
                    .or(thumb_opt)
                    .unwrap_or_else(|| image::Handle::from_rgba(1, 1, vec![16, 18, 20, 255]));
                self.lightbox_anim = if self.settings.reduced_motion { 1.0 } else { 0.0 };
                let preload_paths: Vec<PathBuf> = self
                    .lightbox_media_list()
                    .into_iter()
                    .filter_map(|g| g.thumb_path)
                    .take(32)
                    .collect();
                for tp in preload_paths {
                    if !self.media_handles.contains_key(&tp) {
                        let resolved_tp = self.resolve_media_path(&tp);
                        if let Ok(bytes) = std::fs::read(&resolved_tp) {
                            self.cache_media_handle(tp, image::Handle::from_bytes(bytes));
                        }
                    }
                }
                self.lightbox = Some(LightboxMedia {
                    handle: fallback_handle,
                    file_name,
                    meta_line,
                    sender_name,
                    sender_key,
                    time_label,
                    message_id: Some(mid),
                    starred,
                    zoom_pct: 100,
                    img_w: 900,
                    img_h: 620,
                    open_path: Some(video_path.clone()),
                    source_path: video_path.clone(),
                    is_view_once: false,
                    is_video: true,
                    video_path: Some(video_path),
                    video_error,
                });
            }
            UiMsg::StepLightbox(delta) => {
                if let Some(fp) = self.file_preview.as_mut() {
                    let path = fp.path.clone();
                    if let Some((bytes, pidx, zoom)) = fp.step_pdf_page(delta) {
                        return spawn_pdf_render_task(path, bytes, pidx, zoom);
                    }
                    fp.step_slide(delta);
                    return Task::none();
                }
                if self.lightbox.is_none() {
                    return Task::none();
                }
                let gallery = self.lightbox_media_list();
                if let Some(cur) = &self.lightbox {
                    if let Some(pos) = gallery.iter().position(|g| g.source_path == cur.source_path) {
                        let next_idx = (pos as i32 + delta).clamp(0, (gallery.len() - 1) as i32) as usize;
                        if next_idx != pos {
                            return self.open_lightbox_gallery_item(gallery[next_idx].clone());
                        }
                    }
                }
            }
            UiMsg::JumpLightboxIndex(idx) => {
                let gallery = self.lightbox_media_list();
                if let Some(item) = gallery.get(idx).cloned() {
                    return self.open_lightbox_gallery_item(item);
                }
            }
            UiMsg::ZoomLightbox(delta) => {
                if let Some(fp) = self.file_preview.as_mut() {
                    let path = fp.path.clone();
                    if let Some((bytes, pidx, zoom)) = fp.zoom_pdf(delta) {
                        return spawn_pdf_render_task(path, bytes, pidx, zoom);
                    }
                    return Task::none();
                }
                if self.lightbox.is_none() {
                    return Task::none();
                }
                if let Some(lb) = &mut self.lightbox {
                    if delta == 0 {
                        lb.zoom_pct = 100;
                    } else {
                        lb.zoom_pct = (i32::from(lb.zoom_pct) + i32::from(delta)).clamp(50, 400) as u16;
                    }
                }
            }
            UiMsg::LightboxReply(mid) => {
                self.lightbox = None;
                return self.update(UiMsg::BeginReply(mid));
            }
            UiMsg::LightboxForward(mid) => {
                self.lightbox = None;
                return self.update(UiMsg::OpenForwardModal(mid));
            }
            UiMsg::CloseLightbox => {
                let was_video = self.lightbox.as_ref().is_some_and(|l| l.is_video);
                self.lightbox = None;
                if was_video && !self.video_pip_detached {
                    self.active_video_player = None;
                }
                self.store.shrink_memory();
                os_integration::trim_working_set();
            }
            UiMsg::OpenFilePreview(path, file_name) => {
                let orig_path = path.clone();
                let path = self.resolve_media_path(&path);
                if crate::types::is_image_extension(&path) {
                    let meta = std::fs::metadata(&path)
                        .map(|m| format_file_size(m.len()))
                        .unwrap_or_default();
                    return self.update(UiMsg::OpenLightbox(path.clone(), file_name, meta, Some(path)));
                }
                if crate::file_preview::is_video_extension(&path) {
                    let meta = std::fs::metadata(&path)
                        .map(|m| format_file_size(m.len()))
                        .unwrap_or_default();
                    let mid = MessageId::new(format!("docvid-{}", file_name));
                    return self.update(UiMsg::OpenVideoLightbox(mid, path, file_name, meta));
                }
                if crate::file_preview::is_audio_extension(&path) {
                    let mid = MessageId::new(format!("docaud-{}", file_name));
                    self.start_voice_note_playback(mid, path);
                    self.notice_banner = Some(format!("Playing audio in-app: {file_name}"));
                    return Task::none();
                }
                let matched_msg = self.messages.iter().find(|m| {
                    m.media
                        .as_ref()
                        .is_some_and(|a| {
                            a.local_path.as_ref() == Some(&path)
                                || a.local_path.as_ref() == Some(&orig_path)
                        })
                });
                let (sender_name, sender_key, time_label, message_id, starred) =
                    if let Some(m) = matched_msg {
                        let is_out = matches!(m.direction, MessageDirection::Outgoing);
                        let sname = if is_out {
                            "You".to_string()
                        } else {
                            self.resolve_display_name(&m.sender, &m.sender)
                        };
                        let skey = if is_out { "me".to_string() } else { m.sender.clone() };
                        let tlbl = format!(
                            "{} at {}",
                            formatting::format_date_divider(m.ts),
                            formatting::format_local_time(m.ts)
                        );
                        (sname, skey, tlbl, Some(m.id.clone()), m.starred)
                    } else {
                        ("Document".to_string(), "me".to_string(), String::new(), None, false)
                    };
                let fp_state = crate::file_preview::FilePreviewState::open(&path, &file_name)
                    .with_context(sender_name, sender_key, time_label, message_id.clone(), starred);
                // Backfill PDF page count into the chat bubble & SQLite if WhatsApp omitted it.
                if let (
                    Some(mid),
                    crate::file_preview::FilePreviewContent::Pdf { page_count, .. },
                ) = (&message_id, &fp_state.content)
                {
                    if *page_count > 0 {
                        if let Some(m) = self.messages.iter_mut().find(|m| &m.id == mid) {
                            if m.rich.doc_page_count == 0 {
                                m.rich.doc_page_count = *page_count as u32;
                                let _ = self.store.update_message_rich(mid, &m.rich);
                            }
                        }
                    }
                }
                let pdf_job = fp_state.pending_pdf_render_job();
                let fp_path = fp_state.path.clone();
                self.file_preview = Some(fp_state);
                if let Some((bytes, pidx, zoom)) = pdf_job {
                    return spawn_pdf_render_task(fp_path, bytes, pidx, zoom);
                }
            }
            UiMsg::CloseFilePreview => {
                self.file_preview = None;
                self.store.shrink_memory();
                os_integration::trim_working_set();
            }
            UiMsg::StepPdfPage(delta) => {
                if let Some(fp) = self.file_preview.as_mut() {
                    let path = fp.path.clone();
                    if let Some((bytes, pidx, zoom)) = fp.step_pdf_page(delta) {
                        return spawn_pdf_render_task(path, bytes, pidx, zoom);
                    }
                }
            }
            UiMsg::ZoomPdfPreview(delta) => {
                if let Some(fp) = self.file_preview.as_mut() {
                    let path = fp.path.clone();
                    if let Some((bytes, pidx, zoom)) = fp.zoom_pdf(delta) {
                        return spawn_pdf_render_task(path, bytes, pidx, zoom);
                    }
                }
            }
            UiMsg::PdfPageRendered {
                path,
                page_index,
                zoom_pct,
                result,
            } => {
                if let Some(fp) = self.file_preview.as_mut() {
                    if fp.path == path {
                        fp.apply_pdf_render_result(page_index, zoom_pct, result);
                    }
                }
            }
            UiMsg::SelectPreviewSheet(idx) => {
                if let Some(fp) = self.file_preview.as_mut() {
                    fp.select_sheet(idx);
                }
            }
            UiMsg::StepPreviewSlide(delta) => {
                if let Some(fp) = self.file_preview.as_mut() {
                    fp.step_slide(delta);
                }
            }
            UiMsg::CopyFilePreviewText => {
                if let Some(text_to_copy) = self.file_preview.as_ref().and_then(|fp| fp.copyable_text()) {
                    if let Ok(mut cb) = arboard::Clipboard::new() {
                        let _ = cb.set_text(text_to_copy);
                        self.notice_banner = Some("Copied document text to clipboard.".to_string());
                    }
                }
                if let Some(fp) = self.file_preview.as_mut() {
                    fp.show_edit_menu = false;
                }
            }
            UiMsg::ToggleFilePreviewEditMenu => {
                if let Some(fp) = self.file_preview.as_mut() {
                    fp.show_edit_menu = !fp.show_edit_menu;
                }
            }
            UiMsg::ToggleFilePreviewSearch => {
                if let Some(fp) = self.file_preview.as_mut() {
                    fp.search_open = !fp.search_open;
                    if !fp.search_open {
                        fp.search_query.clear();
                    }
                }
            }
            UiMsg::FilePreviewSearchChanged(q) => {
                if let Some(fp) = self.file_preview.as_mut() {
                    fp.search_query = q;
                }
            }
            UiMsg::FilePreviewReply(mid) => {
                self.file_preview = None;
                return self.update(UiMsg::BeginReply(mid));
            }
            UiMsg::FilePreviewForward(mid) => {
                self.file_preview = None;
                return self.update(UiMsg::OpenForwardModal(mid));
            }
            UiMsg::OpenStickerPreview(path) => {
                self.action_menu_msg = None;
                if let Ok(bytes) = std::fs::read(&path) {
                    let sha = sha256_hex(&bytes);
                    self.sticker_preview = Some(StickerPreview {
                        path,
                        sha256: sha,
                        handle: image::Handle::from_bytes(bytes),
                    });
                } else {
                    self.notice_banner = Some("Sticker file is not cached on disk yet.".to_string());
                }
            }
            UiMsg::CloseStickerPreview => self.sticker_preview = None,
            UiMsg::ToggleFavoriteSticker => {
                if let Some(path) = self.sticker_preview.as_ref().map(|s| s.path.clone()) {
                    self.toggle_favorite_sticker_path(&path);
                }
            }
            UiMsg::ToggleFavoriteStickerByPath(path) => {
                self.action_menu_msg = None;
                self.toggle_favorite_sticker_path(&path);
            }
            UiMsg::OpenMediaFile(path) => {
                let path = self.resolve_media_path(&path);
                if let Err(e) = media_cache::open_in_os(&path) {
                    self.notice_banner = Some(format!("Could not open file: {e}"));
                }
            }
            UiMsg::OpenMediaFileWith(path) => {
                let path = self.resolve_media_path(&path);
                if let Err(e) = media_cache::open_with_in_os(&path) {
                    self.notice_banner = Some(format!("Could not open app chooser: {e}"));
                }
            }
            UiMsg::OpenExternalUrl(url) => {
                if let Err(e) = os_integration::open_url_in_browser(&url) {
                    self.notice_banner = Some(format!("Could not open link: {e}"));
                }
            }
            UiMsg::ToggleStarMessage(msg_id) => {
                self.action_menu_msg = None;
                if let Ok(new_state) = self.store.toggle_star_message(&msg_id) {
                    let mut from_me = false;
                    for m in &mut self.messages {
                        if m.id == msg_id {
                            m.starred = new_state;
                            from_me = matches!(m.direction, MessageDirection::Outgoing);
                            break;
                        }
                    }
                    if let Some(lb) = &mut self.lightbox {
                        if lb.message_id.as_ref() == Some(&msg_id) {
                            lb.starred = new_state;
                        }
                    }
                    self.starred_messages = self.store.list_starred_messages().unwrap_or_default();
                    if let Some(chat_jid) = self.selected_jid.clone() {
                        let _ = self.cmd_tx.try_send(WaCommand::StarMessage {
                            chat_jid,
                            message_id: msg_id,
                            from_me,
                            starred: new_state,
                        });
                    }
                }
            }
            UiMsg::VotePollOption(mid, opt_idx) => {
                if let Some(m) = self.messages.iter_mut().find(|m| m.id == mid) {
                    let vote_payload = if let Some(poll) = &mut m.rich.poll {
                        if poll.selectable_count == 1 {
                            for &prev in &poll.my_selected {
                                if let Some(o) = poll.options.get_mut(prev) {
                                    o.votes = o.votes.saturating_sub(1);
                                }
                            }
                            if poll.my_selected == vec![opt_idx] {
                                poll.my_selected.clear();
                            } else {
                                poll.my_selected = vec![opt_idx];
                                if let Some(o) = poll.options.get_mut(opt_idx) {
                                    o.votes += 1;
                                }
                            }
                        } else if let Some(pos) = poll.my_selected.iter().position(|&i| i == opt_idx) {
                            poll.my_selected.remove(pos);
                            if let Some(o) = poll.options.get_mut(opt_idx) {
                                o.votes = o.votes.saturating_sub(1);
                            }
                        } else {
                            poll.my_selected.push(opt_idx);
                            if let Some(o) = poll.options.get_mut(opt_idx) {
                                o.votes += 1;
                            }
                        }
                        let option_names: Vec<String> = poll
                            .my_selected
                            .iter()
                            .filter_map(|&idx| poll.options.get(idx).map(|o| o.name.clone()))
                            .collect();
                        Some((
                            poll.creator_jid.clone(),
                            poll.message_secret.clone(),
                            option_names,
                        ))
                    } else {
                        None
                    };
                    if let Some((creator_jid, message_secret, option_names)) = vote_payload {
                        let _ = self.store.update_message_rich(&mid, &m.rich);
                        if let Some(chat_jid) = self.selected_jid.clone() {
                            let _ = self.cmd_tx.try_send(WaCommand::VotePoll {
                                chat_jid,
                                poll_msg_id: mid.clone(),
                                creator_jid,
                                message_secret,
                                option_names,
                            });
                        }
                    }
                }
            }
            UiMsg::RsvpEvent(mid, choice) => {
                if let Some(m) = self.messages.iter_mut().find(|m| m.id == mid) {
                    let rsvp_payload = if let Some(ev) = &mut m.rich.event {
                        let chosen = choice.clone();
                        ev.my_rsvp = if ev.my_rsvp.as_deref() == Some(choice.as_str()) {
                            None
                        } else {
                            Some(choice)
                        };
                        Some((ev.creator_jid.clone(), ev.message_secret.clone(), chosen))
                    } else {
                        None
                    };
                    if let Some((creator_jid, message_secret, chosen)) = rsvp_payload {
                        let _ = self.store.update_message_rich(&mid, &m.rich);
                        if let Some(chat_jid) = self.selected_jid.clone() {
                            let _ = self.cmd_tx.try_send(WaCommand::RsvpEvent {
                                chat_jid,
                                event_msg_id: mid.clone(),
                                creator_jid,
                                message_secret,
                                response: chosen,
                            });
                        }
                    }
                }
            }
            UiMsg::OpenViewOnce(mid) => {
                if let Some(m) = self.messages.iter_mut().find(|m| m.id == mid) {
                    if m.rich.view_once && !m.rich.view_once_opened {
                        if let Some(att) = &mut m.media {
                            let kind = att.kind;
                            // Never open a tiny blurred `thumb_path` as the view-once payload and permanently burn it;
                            // require the full decrypted `local_path` (otherwise trigger DownloadMedia first).
                            let dp = att.local_path.clone().filter(|p| p.exists());
                            if let Some(path) = dp {
                                let fname = att
                                    .file_name
                                    .clone()
                                    .unwrap_or_else(|| "View-once media".to_string());
                                let ext = media_cache::ext_from_mime_or_name(
                                    att.mime_type.as_deref(),
                                    att.file_name.as_deref(),
                                );
                                let meta = format!("View once · {}", format_file_size(att.file_size));
                                let chat_jid_rcpt = m.chat_jid.clone();
                                let sender_rcpt = Some(m.sender.clone());
                                let raw_bytes = std::fs::read(&path).ok();
                                // Mark as opened and permanently purge cached files from disk & SQLite
                                m.rich.view_once_opened = true;
                                m.rich.view_once_meta = None;
                                let lp_del = att.local_path.take();
                                let tp_del = att.thumb_path.take();
                                let _ = self.store.update_message_rich(&mid, &m.rich);
                                let _ = self.store.purge_view_once_media(&mid);
                                let mut defer_video_shred = false;
                                if let Some(bytes) = raw_bytes {
                                    if kind == MediaKind::Image {
                                        self.lightbox_anim = if self.settings.reduced_motion { 1.0 } else { 0.0 };
                                        let (img_w, img_h) = ::image::load_from_memory(&bytes)
                                            .map(|im| (im.width(), im.height()))
                                            .unwrap_or((900, 620));
                                        self.lightbox = Some(LightboxMedia {
                                            handle: image::Handle::from_bytes(bytes),
                                            file_name: fname,
                                            meta_line: meta,
                                            sender_name: "View-once photo".to_string(),
                                            sender_key: "me".to_string(),
                                            time_label: String::new(),
                                            message_id: None,
                                            starred: false,
                                            zoom_pct: 100,
                                            img_w,
                                            img_h,
                                            open_path: None,
                                            source_path: path,
                                            is_view_once: true,
                                            is_video: false,
                                            video_path: None,
                                            video_error: None,
                                        });
                                    } else if kind == MediaKind::Audio {
                                        let started = audio_engine::decode_audio_file(&path).and_then(|decoded| {
                                            ActiveAudioPlayer::start(
                                                mid.as_str().to_string(),
                                                decoded,
                                                self.audio_speed_x10,
                                                &self.settings.audio_output_device,
                                            )
                                        });
                                        match started {
                                            Ok(player) => {
                                                self.active_audio_player = Some(player);
                                                self.notice_banner = Some(
                                                    "Playing view-once voice note inline (cache purged)."
                                                        .to_string(),
                                                );
                                            }
                                            Err(_) => {
                                                let _ = os_integration::open_temp_view_once_and_shred(bytes, &ext);
                                            }
                                        }
                                    } else if kind == MediaKind::Video {
                                        let opened_inline = InlineVideoPlayer::open_with_audio(
                                            mid.as_str().to_string(),
                                            path.clone(),
                                            false,
                                            1280,
                                            &self.settings.audio_output_device,
                                            true,
                                        );
                                        match opened_inline {
                                            Ok(vp) => {
                                                defer_video_shred = true;
                                                self.active_video_player = Some(vp);
                                                self.notice_banner = Some(
                                                    "Playing view-once video inline (auto-shreds on close)."
                                                        .to_string(),
                                                );
                                            }
                                            Err(_) => {
                                                let _ = os_integration::open_temp_view_once_and_shred(bytes, &ext);
                                            }
                                        }
                                    } else {
                                        match os_integration::open_temp_view_once_and_shred(bytes, &ext) {
                                            Ok(_) => {
                                                self.notice_banner = Some(
                                                    "Opened view-once media once (local cache purged; temp file auto-shreds)."
                                                        .to_string(),
                                                );
                                            }
                                            Err(e) => {
                                                self.notice_banner =
                                                    Some(format!("Could not open view-once media: {e}"));
                                            }
                                        }
                                    }
                                }
                                if let Some(p) = lp_del {
                                    self.media_handles.remove(&p);
                                    if !defer_video_shred {
                                        let _ = std::fs::remove_file(p);
                                    }
                                }
                                if let Some(p) = tp_del {
                                    self.media_handles.remove(&p);
                                    let _ = std::fs::remove_file(p);
                                }
                                let _ = self.cmd_tx.try_send(WaCommand::MarkViewOnceOpened {
                                    chat_jid: chat_jid_rcpt,
                                    message_id: mid,
                                    sender_jid: sender_rcpt,
                                    played: matches!(kind, MediaKind::Audio | MediaKind::Video | MediaKind::Image),
                                });
                            } else {
                                self.pending_open_view_once = Some(mid.clone());
                                self.notice_banner = Some("Downloading view-once media...".to_string());
                                let _ = self.cmd_tx.try_send(WaCommand::DownloadMedia {
                                    message_id: mid,
                                    chat_jid: m.chat_jid.clone(),
                                    kind: att.kind,
                                    mime_type: att.mime_type.clone(),
                                    file_name: att.file_name.clone(),
                                    sender_jid: Some(m.sender.clone()),
                                    from_me: matches!(m.direction, MessageDirection::Outgoing),
                                    view_once_meta: m.rich.view_once_meta.clone(),
                                });
                            }
                        }
                    }
                }
            }
            UiMsg::CycleAudioSpeed => {
                self.audio_speed_x10 = match self.audio_speed_x10 {
                    10 => 15,
                    15 => 20,
                    _ => 10,
                };
                if let Some(ref player) = self.active_audio_player {
                    player.set_speed_x10(self.audio_speed_x10);
                }
            }
            UiMsg::ToggleMultiSelectMode => {
                self.multi_select_mode = !self.multi_select_mode;
                if !self.multi_select_mode {
                    self.selected_msg_ids.clear();
                }
                self.chat_area_context_pos = None;
                self.close_popovers();
            }
            UiMsg::BeginSelectWith(mid) => {
                self.action_menu_msg = None;
                self.multi_select_mode = true;
                self.selected_msg_ids.clear();
                self.selected_msg_ids.insert(mid);
            }
            UiMsg::ToggleSelectMessage(mid) => {
                if !self.selected_msg_ids.remove(&mid) {
                    self.selected_msg_ids.insert(mid);
                }
            }
            UiMsg::BulkStarSelected => {
                let ids: Vec<MessageId> = self.selected_msg_ids.drain().collect();
                for mid in ids {
                    let _ = self.store.set_message_starred(&mid, true);
                    if let Some(m) = self.messages.iter_mut().find(|m| m.id == mid) {
                        m.starred = true;
                    }
                }
                self.starred_messages = self.store.list_starred_messages().unwrap_or_default();
                self.multi_select_mode = false;
                self.notice_banner = Some("Starred selected messages.".to_string());
            }
            UiMsg::BulkDeleteSelected => {
                let ids: Vec<MessageId> = self.selected_msg_ids.drain().collect();
                for mid in &ids {
                    let _ = self.store.delete_message_local(mid);
                }
                self.messages.retain(|m| !ids.contains(&m.id));
                self.multi_select_mode = false;
                self.notice_banner = Some(format!("Deleted {} message(s) locally.", ids.len()));
            }
            UiMsg::ScheduleMinsChanged(v) => self.schedule_mins_draft = v,
            UiMsg::SubmitScheduledMessage => {
                if let Some(chat_jid) = self.selected_jid.clone() {
                    let body = self.composer.text().trim().to_string();
                    let mins: i64 = self.schedule_mins_draft.trim().parse().unwrap_or(15).clamp(1, 43_200);
                    if body.is_empty() {
                        self.notice_banner = Some("Type a message in the composer first to schedule it.".to_string());
                    } else {
                        let send_at = now_unix_secs() + mins * 60;
                        let _ = self.cmd_tx.try_send(WaCommand::ScheduleServerMessage {
                            chat_jid: chat_jid.clone(),
                            text: body,
                            send_at: send_at.max(0) as u64,
                        });
                        self.composer = text_editor::Content::new();
                        let _ = self.store.save_draft(&chat_jid, "");
                        self.chat_drafts.remove(chat_jid.as_str());
                        self.inline_modal = InlineModal::None;
                        self.notice_banner = Some(format!(
                            "Scheduling message on WhatsApp servers for {}...",
                            formatting::format_local_time(send_at)
                        ));
                    }
                }
            }
            UiMsg::CancelScheduledMessage(id) => {
                if let Some(item) = self.scheduled_messages.iter().find(|s| s.id == id).cloned() {
                    if !item.reveal_key_id.is_empty() {
                        let _ = self.cmd_tx.try_send(WaCommand::CancelServerScheduled {
                            chat_jid: Jid::new(item.chat_jid),
                            message_id: item.id,
                            reveal_key_id: item.reveal_key_id,
                        });
                    }
                }
                let _ = self.store.delete_scheduled_message(&id);
                self.scheduled_messages = self.store.list_scheduled_messages();
                self.notice_banner = Some("Canceled scheduled message.".to_string());
            }
            UiMsg::EscapePressed => {
                if self.qr_data.is_some() && self.account_registry.accounts.len() > 1 {
                    return self.update(UiMsg::CancelAddAccount);
                }
                if self.story_viewer_idx.is_some() {
                    self.story_viewer_idx = None;
                    self.story_progress = 0.0;
                    self.story_paused = false;
                } else if self.selecting_msg.is_some() {
                    self.selecting_msg = None;
                } else if self.show_account_switcher {
                    self.show_account_switcher = false;
                } else if self.file_preview.is_some() {
                    self.file_preview = None;
                    os_integration::trim_working_set();
                } else if self.lightbox.is_some() {
                    return self.update(UiMsg::CloseLightbox);
                } else if self.sticker_preview.is_some() {
                    self.sticker_preview = None;
                } else if self.action_menu_msg.is_some() {
                    self.action_menu_msg = None;
                } else if self.chat_area_context_pos.is_some() {
                    self.chat_area_context_pos = None;
                } else if self.multi_select_mode {
                    self.multi_select_mode = false;
                    self.selected_msg_ids.clear();
                } else if self.chat_context_menu_jid.is_some() {
                    self.chat_context_menu_jid = None;
                } else if self.inline_modal != InlineModal::None {
                    self.inline_modal = InlineModal::None;
                } else if self.show_new_chat {
                    self.show_new_chat = false;
                } else if !self.pending_attachments.is_empty() {
                    self.pending_attachments.clear();
                    self.active_pending_idx = 0;
                } else if self.show_attach_menu
                    || self.show_picker
                    || self.show_chat_menu
                    || self.show_header_menu
                    || self.show_privacy_blur_menu
                {
                    self.close_popovers();
                } else if self.right_drawer != RightDrawerMode::Closed {
                    self.right_drawer = RightDrawerMode::Closed;
                    self.last_frame = Some(Instant::now());
                } else if self.replying_to.is_some() || self.editing_msg.is_some() {
                    self.replying_to = None;
                    self.editing_msg = None;
                }
            }
            UiMsg::InsertEmoji(emoji) => {
                self.record_recent_emoji(&emoji);
                if let Some(pending) = self.pending_attachments.get_mut(self.active_pending_idx) {
                    pending.caption.push_str(&emoji);
                } else {
                    self.composer.perform(text_editor::Action::Edit(
                        text_editor::Edit::Paste(Arc::new(emoji)),
                    ));
                    return self.auto_scroll_composer();
                }
            }
            UiMsg::InsertMention(mention, target_jid) => {
                let current = self.composer.text();
                let updated = if let Some(at_pos) = current.rfind('@') {
                    format!("{}@{} ", &current[..at_pos], mention)
                } else {
                    format!("{current}@{mention} ")
                };
                if !self
                    .pending_mentions
                    .iter()
                    .any(|(d, j)| d == &mention && j == &target_jid)
                {
                    self.pending_mentions.push((mention, target_jid));
                }
                self.composer = text_editor::Content::with_text(&updated);
                return self.auto_scroll_composer();
            }
            UiMsg::ComposerAction(action) => {
                let is_edit = action.is_edit();
                self.composer.perform(action);
                if is_edit {
                    if let Some(chat_jid) = self.selected_jid.clone() {
                        let should_ping = self
                            .last_typing_sent
                            .map(|t| t.elapsed().as_secs() >= 4)
                            .unwrap_or(true);
                        if should_ping {
                            self.last_typing_sent = Some(Instant::now());
                            let _ = self.cmd_tx.try_send(WaCommand::SendChatState {
                                chat_jid,
                                activity: ChatActivityKind::Typing,
                            });
                        }
                    }
                    return self.auto_scroll_composer();
                }
            }
            UiMsg::SendMessage => {
                if let Some(chat_jid) = &self.selected_jid {
                    if self.group_compose_restriction(chat_jid).is_some() {
                        return Task::none();
                    }
                }
                if self.show_picker {
                    self.show_picker = false;
                    emoji_sprites::trim_to_core();
                    os_integration::trim_working_set();
                }
                if !self.pending_attachments.is_empty() {
                    return self.update(UiMsg::SendPendingAttachment);
                }
                let raw = self.composer.text();
                let mut body = raw.trim().to_string();
                if body.is_empty() {
                    return Task::none();
                }
                if self.settings.replace_text_with_emoji {
                    body = formatting::replace_emoticons(&body);
                }
                if let Some(chat_jid) = self.selected_jid.clone() {
                    // Handle editing an existing message
                    if let Some(edit_id) = self.editing_msg.take() {
                        let _ = self.store.apply_message_edit(&edit_id, &body);
                        if let Some(m) = self.messages.iter_mut().find(|m| m.id == edit_id) {
                            m.body = body.clone();
                            m.edited = true;
                        }
                        self.composer = text_editor::Content::new();
                        let _ = self.cmd_tx.try_send(WaCommand::EditMessage {
                            chat_jid,
                            message_id: edit_id,
                            new_text: body,
                        });
                        return Task::none();
                    }

                    // If replying as a Community Announcement / Group Thread Comment
                    if let Some((parent_id, parent_sender, parent_from_me, _preview)) =
                        self.commenting_on_msg.take()
                    {
                        self.composer = text_editor::Content::new();
                        let _ = self.cmd_tx.try_send(WaCommand::SendComment {
                            chat_jid,
                            parent_msg_id: parent_id.as_str().to_string(),
                            parent_sender,
                            parent_from_me,
                            text: body,
                        });
                        return self.snap_timeline_bottom();
                    }

                    let reply_to = self.replying_to.take();
                    let (wire_body, mentioned_jids) =
                        self.prepare_outgoing_mentions(&chat_jid, &body);
                    self.pending_mentions.clear();
                    let ephemeral_secs = self.active_chat_ephemeral_secs(&chat_jid);
                    let local_id = self.record_local_outgoing(
                        &chat_jid,
                        wire_body.clone(),
                        None,
                        reply_to.clone(),
                        false,
                        RichMessagePayload::default(),
                    );
                    self.composer = text_editor::Content::new();
                    let _ = self.store.save_draft(&chat_jid, "");
                    self.chat_drafts.remove(chat_jid.as_str());
                    if self.settings.outgoing_sounds {
                        os_integration::play_sound_cue(false, &self.settings.audio_output_device);
                    }
                    let _ = self.cmd_tx.try_send(WaCommand::SendText {
                        local_id,
                        chat_jid: chat_jid.clone(),
                        text: wire_body,
                        reply_to,
                        forwarded: false,
                        mentioned_jids,
                        ephemeral_secs,
                        disable_link_preview: self.settings.disable_link_previews,
                    });
                    let _ = self.cmd_tx.try_send(WaCommand::SendChatState {
                        chat_jid,
                        activity: ChatActivityKind::Idle,
                    });
                    return self.snap_timeline_bottom();
                }
            }
            UiMsg::Logout => {
                let _ = self.cmd_tx.try_send(WaCommand::Logout);
            }
            UiMsg::StartVoiceCall(peer_jid, peer_name, is_group) => {
                let _ = self.cmd_tx.try_send(WaCommand::StartVoiceCall {
                    peer_jid,
                    peer_name,
                    is_group,
                });
            }
            UiMsg::AcceptIncomingCall(call_id) => {
                self.incoming_call = None;
                let _ = self.cmd_tx.try_send(WaCommand::AcceptIncomingCall { call_id });
            }
            UiMsg::RejectIncomingCall(call_id) => {
                self.incoming_call = None;
                let _ = self.cmd_tx.try_send(WaCommand::RejectIncomingCall { call_id });
            }
            UiMsg::ToggleCallMute => {
                if let Some(call) = &self.active_call {
                    let _ = self.cmd_tx.try_send(WaCommand::ToggleCallMute { muted: !call.muted });
                }
            }
            UiMsg::HangupCall => {
                let _ = self.cmd_tx.try_send(WaCommand::HangupCall);
                self.active_call = None;
            }
            UiMsg::CreateCallLink(video) => {
                let _ = self.cmd_tx.try_send(WaCommand::CreateCallLink { video });
            }
            UiMsg::CallLinkInputChanged(v) => self.call_link_input = v,
            UiMsg::JoinCallLink(video) => {
                let token = self.call_link_input.trim().to_string();
                if !token.is_empty() {
                    let _ = self.cmd_tx.try_send(WaCommand::JoinCallLink {
                        token_or_url: token,
                        video,
                    });
                    self.call_link_input.clear();
                }
            }
            UiMsg::CopyText(txt) => {
                self.notice_banner = Some("Copied to clipboard.".to_string());
                return clipboard::write(txt);
            }
            UiMsg::SetChatDisappearingTimer(chat_jid, secs) => {
                let _ = self.store.set_chat_disappearing(&chat_jid, secs);
                self.chats = self.store.list_chats().unwrap_or_default();
                let _ = self.cmd_tx.try_send(WaCommand::SetChatDisappearing {
                    chat_jid,
                    duration_secs: secs,
                });
            }
            UiMsg::SetChatColorTheme(chat_jid, theme) => {
                let tid = theme.id().to_string();
                let _ = self.store.set_chat_theme(&chat_jid, &tid);
                self.chats = self.store.list_chats().unwrap_or_default();
                let _ = self.cmd_tx.try_send(WaCommand::SetChatTheme {
                    chat_jid,
                    theme_id: tid,
                });
            }
            UiMsg::ToggleChatLock(chat_jid) => {
                let next = !self.chats.iter().any(|c| c.jid == chat_jid && c.locked);
                let _ = self.store.set_chat_locked(&chat_jid, next);
                self.chats = self.store.list_chats().unwrap_or_default();
                let _ = self.cmd_tx.try_send(WaCommand::SetChatLocked {
                    chat_jid,
                    locked: next,
                });
            }
            UiMsg::PinMessageWithDuration(mid, duration) => {
                self.action_menu_msg = None;
                if let (Some(chat_jid), Some(m)) =
                    (self.selected_jid.clone(), self.messages.iter().find(|m| m.id == mid))
                {
                    let prev = truncate_single_line(
                        if m.body.is_empty() { "Pinned media" } else { &m.body },
                        64,
                    );
                    let _ = self.store.set_pinned_message(&chat_jid, &mid, &prev);
                    self.pinned_by_chat
                        .insert(chat_jid.as_str().to_string(), (mid.as_str().to_string(), prev));
                    let _ = self.cmd_tx.try_send(WaCommand::PinMessage {
                        chat_jid,
                        message_id: mid,
                        from_me: matches!(m.direction, MessageDirection::Outgoing),
                        unpin: false,
                        duration,
                    });
                }
            }
            UiMsg::KeepMessageToggle(mid, keep) => {
                self.action_menu_msg = None;
                if let (Some(chat_jid), Some(m)) = (
                    self.selected_jid.clone(),
                    self.messages.iter_mut().find(|m| m.id == mid),
                ) {
                    m.rich.kept = keep;
                    let _ = self.store.update_message_rich(&mid, &m.rich);
                    let _ = self.cmd_tx.try_send(WaCommand::KeepMessage {
                        chat_jid,
                        message_id: mid,
                        from_me: matches!(m.direction, MessageDirection::Outgoing),
                        keep,
                    });
                }
            }
            UiMsg::ReportMessageSpam(mid) => {
                self.action_menu_msg = None;
                if let (Some(chat_jid), Some(m)) =
                    (self.selected_jid.clone(), self.messages.iter().find(|m| m.id == mid))
                {
                    let _ = self.cmd_tx.try_send(WaCommand::ReportSpam {
                        chat_jid,
                        message_id: mid,
                        ts: m.ts.max(0) as u64,
                        sender_jid: Some(m.sender.clone()),
                    });
                }
            }
            UiMsg::FetchGroupInviteLink(jid, reset) => {
                let _ = self.cmd_tx.try_send(WaCommand::FetchGroupInviteLink { jid, reset });
            }
            UiMsg::ToggleGroupLocked(jid, locked) => {
                let _ = self.cmd_tx.try_send(WaCommand::SetGroupLocked { jid, locked });
            }
            UiMsg::ToggleGroupAnnounce(jid, announce) => {
                let _ = self.cmd_tx.try_send(WaCommand::SetGroupAnnounce { jid, announce });
            }
            UiMsg::ToggleGroupApproval(jid, enabled) => {
                let _ = self.cmd_tx.try_send(WaCommand::SetGroupApproval { jid, enabled });
            }
            UiMsg::FetchGroupJoinRequests(jid) => {
                let _ = self.cmd_tx.try_send(WaCommand::FetchGroupJoinRequests { jid });
            }
            UiMsg::HandleGroupJoinRequest(jid, member_jid, approve) => {
                let _ = self.cmd_tx.try_send(WaCommand::HandleGroupJoinRequest {
                    jid: jid.clone(),
                    member_jid: member_jid.clone(),
                    approve,
                });
                if let Some(list) = self.group_join_requests.get_mut(&jid) {
                    list.retain(|r| r.jid != member_jid);
                }
            }
            UiMsg::SetGroupMemberAdmin(jid, member_jid, promote) => {
                let _ = self.cmd_tx.try_send(WaCommand::SetGroupAdmin {
                    jid: jid.clone(),
                    member_jid,
                    promote,
                });
                let _ = self.cmd_tx.try_send(WaCommand::FetchGroupInfo { jid });
            }
            UiMsg::RemoveGroupMember(jid, member_jid) => {
                let _ = self.cmd_tx.try_send(WaCommand::RemoveGroupParticipants {
                    jid: jid.clone(),
                    member_jids: vec![member_jid],
                });
                let _ = self.cmd_tx.try_send(WaCommand::FetchGroupInfo { jid });
            }
            UiMsg::LeaveGroup(jid) => {
                let _ = self.cmd_tx.try_send(WaCommand::LeaveGroup { jid });
                self.right_drawer = RightDrawerMode::Closed;
            }
            UiMsg::SetStatusAudience(aud) => self.status_audience = aud,
            UiMsg::SetStatusFont(f) => self.status_font = f,
            UiMsg::NewCommunityNameChanged(v) => self.new_community_name = v,
            UiMsg::CreateCommunity => {
                let name = self.new_community_name.trim().to_string();
                if !name.is_empty() {
                    let _ = self.cmd_tx.try_send(WaCommand::CreateCommunity {
                        name,
                        description: None,
                    });
                    self.new_community_name.clear();
                }
            }
            UiMsg::FetchCollections => {
                if let Some(jid) = &self.own_jid {
                    let _ = self.cmd_tx.try_send(WaCommand::FetchCollections {
                        business_jid: jid.clone(),
                    });
                }
            }
            UiMsg::OrderIdDraftChanged(v) => self.order_id_draft = v,
            UiMsg::OrderTokenDraftChanged(v) => self.order_token_draft = v,
            UiMsg::LookupOrder => {
                if let Some(jid) = &self.own_jid {
                    let oid = self.order_id_draft.trim().to_string();
                    let tok = self.order_token_draft.trim().to_string();
                    if !oid.is_empty() && !tok.is_empty() {
                        let _ = self.cmd_tx.try_send(WaCommand::FetchOrder {
                            business_jid: jid.clone(),
                            order_id: oid,
                            token: tok,
                        });
                    }
                }
            }
            UiMsg::TogglePrivacyBlurMenu => {
                let next = !self.show_privacy_blur_menu;
                self.close_popovers();
                self.show_privacy_blur_menu = next;
            }
            UiMsg::TogglePrivacyBlurField(field) => {
                match field {
                    PrivacyBlurField::Master => {
                        self.privacy_blur.enabled = !self.privacy_blur.enabled;
                        self.notice_banner = Some(if self.privacy_blur.enabled {
                            "Privacy Blur enabled (hover any block to reveal · Ctrl+Shift+B)."
                                .to_string()
                        } else {
                            "Privacy Blur disabled.".to_string()
                        });
                    }
                    PrivacyBlurField::Messages => {
                        self.privacy_blur.blur_messages = !self.privacy_blur.blur_messages;
                    }
                    PrivacyBlurField::Previews => {
                        self.privacy_blur.blur_previews = !self.privacy_blur.blur_previews;
                    }
                    PrivacyBlurField::Contacts => {
                        self.privacy_blur.blur_contacts = !self.privacy_blur.blur_contacts;
                    }
                    PrivacyBlurField::Media => {
                        self.privacy_blur.blur_media = !self.privacy_blur.blur_media;
                    }
                    PrivacyBlurField::Composer => {
                        self.privacy_blur.blur_composer = !self.privacy_blur.blur_composer;
                    }
                }
                let _ = self.store.save_privacy_blur(self.privacy_blur);
                if self.privacy_blur.enabled {
                    self.warm_media_handles_for_messages();
                } else {
                    self.blurred_media.clear();
                }
            }
            UiMsg::SetPrivacyBlurStrength(st) => {
                self.privacy_blur.strength = st;
                let _ = self.store.save_privacy_blur(self.privacy_blur);
                self.blurred_media.clear();
                if self.privacy_blur.enabled {
                    self.warm_media_handles_for_messages();
                }
            }
            UiMsg::SetPrivacyBlurAll(on) => {
                self.privacy_blur.enabled = on;
                if on {
                    self.privacy_blur.blur_messages = true;
                    self.privacy_blur.blur_previews = true;
                    self.privacy_blur.blur_contacts = true;
                    self.privacy_blur.blur_media = true;
                    self.privacy_blur.blur_composer = true;
                    self.warm_media_handles_for_messages();
                } else {
                    self.blurred_media.clear();
                }
                let _ = self.store.save_privacy_blur(self.privacy_blur);
            }
            UiMsg::LeaveMessage(mid) => {
                if self.hovered_msg.as_ref() == Some(&mid) {
                    self.hovered_msg = None;
                }
            }
            UiMsg::HoverChatRow(jid) => {
                self.hovered_chat_row = Some(jid);
            }
            UiMsg::LeaveChatRow(jid) => {
                if self.hovered_chat_row.as_ref() == Some(&jid) {
                    self.hovered_chat_row = None;
                }
            }
            UiMsg::HoverChatHeader(hov) => {
                self.hovered_chat_header = hov;
            }
            UiMsg::HoverComposer(hov) => {
                self.hovered_composer = hov;
            }
            UiMsg::HoverRightDrawer(hov) => {
                self.hovered_right_drawer = hov;
            }
            UiMsg::HoverPinnedBanner(hov) => {
                self.hovered_pinned_banner = hov;
            }
            UiMsg::WindowResized(w, h) => {
                // Windows emits `Resized(0, 0)` when minimizing; ignoring it prevents
                // switching into the mobile single-pane layout and unmounting the chat scrollable.
                if w < 100.0 || h < 100.0 {
                    self.was_minimized = true;
                    return Task::none();
                }
                let restoring = self.was_minimized;
                self.was_minimized = false;
                let w = w.max(360.0);
                let h = h.max(420.0);
                if (self.win_w - w).abs() > 1.0 || (self.win_h - h).abs() > 1.0 {
                    self.win_w = w;
                    self.win_h = h;
                    self.doodle_cache.clear();
                }
                if restoring && self.selected_jid.is_some() {
                    let y = self.timeline_scroll_rel_y.clamp(0.0, 1.0);
                    return scrollable::snap_to(
                        self.timeline_scroll_id.clone(),
                        scrollable::RelativeOffset { x: 0.0, y },
                    );
                }
            }
            UiMsg::MobileBackToList => {
                self.mobile_show_detail = false;
                self.right_drawer = RightDrawerMode::Closed;
                self.close_popovers();
            }
            UiMsg::PickCustomWallpaper => {
                if let Some(src) = rfd::FileDialog::new()
                    .add_filter("Background Images", &["png", "jpg", "jpeg", "webp"])
                    .pick_file()
                {
                    match media_cache::prepare_custom_wallpaper(&src, &self.data_dir) {
                        Ok(dest) => {
                            let p_str = dest.to_string_lossy().to_string();
                            self.custom_wallpaper_handle =
                                std::fs::read(&dest).ok().map(image::Handle::from_bytes);
                            self.settings.custom_bg_path = p_str.clone();
                            let _ = self.store.save_setting("custom_bg_path", &p_str);
                            os_integration::trim_working_set();
                            self.notice_banner = Some(
                                "Custom background image applied (optimized to max 1920px)."
                                    .to_string(),
                            );
                        }
                        Err(e) => {
                            self.notice_banner =
                                Some(format!("Failed to load background image: {e}"));
                        }
                    }
                }
            }
            UiMsg::ClearCustomWallpaper => {
                if !self.settings.custom_bg_path.is_empty() {
                    let _ = std::fs::remove_file(&self.settings.custom_bg_path);
                }
                self.settings.custom_bg_path.clear();
                self.custom_wallpaper_handle = None;
                let _ = self.store.save_setting("custom_bg_path", "");
                os_integration::trim_working_set();
                self.notice_banner = Some("Custom background image removed.".to_string());
            }
            UiMsg::SetCustomBgDim(pct) => {
                self.settings.custom_bg_dim = pct.min(85);
                let _ = self
                    .store
                    .save_setting("custom_bg_dim", &self.settings.custom_bg_dim.to_string());
            }
            UiMsg::CustomBgHexChanged(v) => {
                self.custom_bg_hex_draft = v;
            }
            UiMsg::ApplyCustomBgHex => {
                let raw = self.custom_bg_hex_draft.trim().to_string();
                if crate::ui::palette::parse_hex_color(&raw).is_some() {
                    let normalized = if raw.starts_with('#') {
                        raw
                    } else {
                        format!("#{raw}")
                    };
                    self.settings.custom_bg_color = normalized.clone();
                    self.custom_bg_hex_draft = normalized.clone();
                    let _ = self.store.save_setting("custom_bg_color", &normalized);
                    self.doodle_cache.clear();
                    self.notice_banner = Some(format!("Custom background color set to {normalized}."));
                } else {
                    self.notice_banner =
                        Some("Enter a valid 6-digit hex color like #101820.".to_string());
                }
            }
            UiMsg::SetCustomBgHexPreset(hex) => {
                self.settings.custom_bg_color = hex.clone();
                self.custom_bg_hex_draft = hex.clone();
                let _ = self.store.save_setting("custom_bg_color", &hex);
                self.doodle_cache.clear();
            }
            UiMsg::ClearCustomBgHex => {
                self.settings.custom_bg_color.clear();
                self.custom_bg_hex_draft.clear();
                let _ = self.store.save_setting("custom_bg_color", "");
                self.doodle_cache.clear();
            }
            UiMsg::TogglePendingViewOnce => {
                if let Some(cur) = self.pending_attachments.get_mut(self.active_pending_idx) {
                    cur.view_once = !cur.view_once;
                }
            }
            UiMsg::ToggleVoiceViewOnce => {
                self.voice_view_once = !self.voice_view_once;
            }
            UiMsg::TrayEvent(action) => match action {
                TrayAction::ShowWindow => {
                    self.window_hidden = false;
                    if self.custom_wallpaper_handle.is_none()
                        && !self.settings.custom_bg_path.trim().is_empty()
                    {
                        self.custom_wallpaper_handle = std::fs::read(&self.settings.custom_bg_path)
                            .ok()
                            .map(image::Handle::from_bytes);
                    }
                    self.warm_media_handles_for_messages();
                    let restore_scroll = if self.selected_jid.is_some() {
                        let y = self.timeline_scroll_rel_y.clamp(0.0, 1.0);
                        scrollable::snap_to(
                            self.timeline_scroll_id.clone(),
                            scrollable::RelativeOffset { x: 0.0, y },
                        )
                    } else {
                        Task::none()
                    };
                    return Task::batch([
                        window::get_oldest().and_then(|id| {
                        Task::batch([
                            window::change_mode(id, window::Mode::Windowed),
                            window::gain_focus(id),
                        ])
                        }),
                        restore_scroll,
                    ]);
                }
                TrayAction::ToggleMuteNotifications => {
                    let next = !self.settings.notify_messages;
                    self.settings.notify_messages = next;
                    let _ = self.store.save_setting("notify_messages", if next { "1" } else { "0" });
                    self.notice_banner = Some(if next {
                        "Desktop alerts unmuted.".to_string()
                    } else {
                        "Desktop alerts muted.".to_string()
                    });
                }
                TrayAction::QuitApp => {
                    let _ = self.cmd_tx.try_send(WaCommand::Shutdown);
                    return iced::exit();
                }
            },
            UiMsg::WindowCloseRequested(id) => {
                if self.settings.minimize_to_tray
                    && cfg!(any(target_os = "windows", target_os = "macos", target_os = "linux"))
                {
                    self.window_hidden = true;
                    self.active_audio_player = None;
                    // Evict heavy GPU media/animation/wallpaper textures while hidden in tray
                    self.media_handles.clear();
                    self.blurred_media.clear();
                    self.media_lru.clear();
                    self.anim_cache.clear();
                    self.custom_wallpaper_handle = None;
                    self.store.shrink_memory();
                    os_integration::trim_working_set();
                    return window::change_mode(id, window::Mode::Hidden);
                } else {
                    let _ = self.cmd_tx.try_send(WaCommand::Shutdown);
                    return window::close(id);
                }
            }
            UiMsg::TogglePlayVoiceNote(mid, path) => {
                if let Some(ref player) = self.active_audio_player {
                    if player.msg_id == mid.as_str() && !player.is_finished() {
                        let next = !player.is_playing();
                        player.set_playing(next);
                        return Task::none();
                    }
                }
                self.start_voice_note_playback(mid, path);
            }
            UiMsg::SeekVoiceNote(mid, path, frac) => {
                let already = self
                    .active_audio_player
                    .as_ref()
                    .is_some_and(|p| p.msg_id == mid.as_str() && !p.is_finished());
                if !already {
                    self.start_voice_note_playback(mid, path);
                }
                if let Some(ref player) = self.active_audio_player {
                    player.seek_fraction(frac);
                    player.set_playing(true);
                }
            }
            UiMsg::TogglePauseVoiceRecording => {
                if let Some((ref rec, _)) = self.voice_recorder {
                    rec.set_paused(!rec.is_paused());
                }
            }
            UiMsg::PreviewVoiceRecording => {
                if let Some((ref rec, _)) = self.voice_recorder {
                    rec.set_paused(true);
                    if let Some(decoded) = rec.preview_decoded() {
                        if let Ok(player) = ActiveAudioPlayer::start(
                            "__preview__".to_string(),
                            decoded,
                            self.audio_speed_x10,
                            &self.settings.audio_output_device,
                        ) {
                            self.active_audio_player = Some(player);
                        }
                    } else {
                        self.notice_banner = Some("Record a bit more audio before previewing.".to_string());
                    }
                }
            }
            UiMsg::PasteClipboardOrImage => {
                if self.selected_jid.is_some() {
                    if let Some(png_path) = os_integration::read_clipboard_image_to_png(&self.media_dir) {
                        self.active_edit_tool = EditTool::None;
                        self.stage_outgoing_attachment(&png_path, MediaKind::Image);
                        self.notice_banner = Some("Pasted image from clipboard.".to_string());
                        return Task::none();
                    }
                }
                if let Ok(mut cb) = arboard::Clipboard::new() {
                    if let Ok(txt) = cb.get_text() {
                        if !txt.is_empty() {
                            self.composer.perform(text_editor::Action::Edit(
                                text_editor::Edit::Paste(Arc::new(txt)),
                            ));
                            return self.auto_scroll_composer();
                        }
                    }
                }
            }
            UiMsg::PasteClipboardImageOnly => {
                if self.selected_jid.is_some() && self.pending_attachments.is_empty() {
                    if let Some(png_path) = os_integration::read_clipboard_image_to_png(&self.media_dir) {
                        self.active_edit_tool = EditTool::None;
                        self.stage_outgoing_attachment(&png_path, MediaKind::Image);
                        self.notice_banner = Some("Pasted screenshot into Media Composer.".to_string());
                    }
                }
            }
            UiMsg::BeginBubbleTextSelect(mid, body) => {
                self.action_menu_msg = None;
                self.selecting_msg = Some((mid, text_editor::Content::with_text(&body)));
            }
            UiMsg::BubbleSelectAction(act) => {
                if !act.is_edit() {
                    if let Some((_, ref mut content)) = self.selecting_msg {
                        content.perform(act);
                    }
                }
            }
            UiMsg::CloseBubbleTextSelect => {
                self.selecting_msg = None;
            }
            UiMsg::ToggleAccountSwitcher => {
                let next = !self.show_account_switcher;
                self.close_popovers();
                self.show_account_switcher = next;
            }
            UiMsg::NewAccountDraftChanged(v) => self.new_account_draft = v,
            UiMsg::AddAccount => {
                let prev_id = self.account_registry.active_id.clone();
                let label = std::mem::take(&mut self.new_account_draft);
                let profile = self.account_registry.add_account(&self.root_data_dir, label);
                self.pending_new_account_return_to = Some(prev_id);
                self.show_account_switcher = false;
                self.switch_to_account(&profile.id);
            }
            UiMsg::SwitchAccount(id) => {
                self.pending_new_account_return_to = None;
                self.show_account_switcher = false;
                self.switch_to_account(&id);
            }
            UiMsg::RemoveAccount(id) => {
                let was_active = self.account_registry.active_id == id;
                if was_active && self.account_registry.accounts.len() > 1 {
                    if let Some(next_id) = self
                        .account_registry
                        .accounts
                        .iter()
                        .find(|a| a.id != id)
                        .map(|a| a.id.clone())
                    {
                        self.switch_to_account_inner(&next_id, true);
                    }
                }
                if self.account_registry.remove_account(&self.root_data_dir, &id) {
                    self.notice_banner = Some(if was_active {
                        "Account unlinked and deleted.".to_string()
                    } else {
                        "Account deleted.".to_string()
                    });
                }
            }
            UiMsg::CancelAddAccount => {
                if self.account_registry.accounts.len() > 1 {
                    let cur_id = self.account_registry.active_id.clone();
                    let cur_unlinked = self.qr_data.is_some()
                        || !matches!(self.status, LinkStatus::Connected);
                    let preferred = self
                        .pending_new_account_return_to
                        .take()
                        .filter(|pid| {
                            pid != &cur_id
                                && self.account_registry.accounts.iter().any(|a| &a.id == pid)
                        })
                        .or_else(|| {
                            self.account_registry
                                .accounts
                                .iter()
                                .find(|a| a.id != cur_id)
                                .map(|a| a.id.clone())
                        });
                    if let Some(target_id) = preferred {
                        self.switch_to_account(&target_id);
                        if cur_unlinked {
                            let _ = self
                                .account_registry
                                .remove_account(&self.root_data_dir, &cur_id);
                        }
                        self.notice_banner = Some("Canceled linking. Returned to your account.".to_string());
                    }
                }
            }
            UiMsg::SelectImageEditTool(tool) => {
                self.active_edit_tool = tool;
            }
            UiMsg::ApplyPendingImageEdit(op) => {
                if let Some(cur) = self.pending_attachments.get_mut(self.active_pending_idx) {
                    cur.edit_ops.push(op);
                    self.reapply_pending_image_edits();
                }
            }
            UiMsg::UndoPendingImageEdit => {
                if let Some(cur) = self.pending_attachments.get_mut(self.active_pending_idx) {
                    if cur.edit_ops.pop().is_some() {
                        self.reapply_pending_image_edits();
                    }
                }
            }
            UiMsg::ResetPendingImageEdits => {
                if let Some(cur) = self.pending_attachments.get_mut(self.active_pending_idx) {
                    if !cur.edit_ops.is_empty() {
                        cur.edit_ops.clear();
                        self.reapply_pending_image_edits();
                    }
                }
            }
            UiMsg::EditLastSentMessage => {
                if self.composer.text().trim().is_empty() && self.editing_msg.is_none() {
                    if let Some(last_mine) = self.messages.iter().rev().find(|m| {
                        matches!(m.direction, MessageDirection::Outgoing)
                            && !m.deleted
                            && !m.body.trim().is_empty()
                    }) {
                        let mid = last_mine.id.clone();
                        let body = last_mine.body.clone();
                        self.editing_msg = Some(mid);
                        self.composer = text_editor::Content::with_text(&body);
                    }
                }
            }
            UiMsg::CycleChat(delta) => {
                let visible: Vec<Jid> = self
                    .chats
                    .iter()
                    .filter(|c| !c.archived)
                    .map(|c| c.jid.clone())
                    .collect();
                if !visible.is_empty() {
                    let cur_idx = self
                        .selected_jid
                        .as_ref()
                        .and_then(|sel| visible.iter().position(|j| j == sel));
                    let next_idx = match cur_idx {
                        Some(i) => (i as i32 + delta).rem_euclid(visible.len() as i32) as usize,
                        None => 0,
                    };
                    let next_jid = visible[next_idx].clone();
                    return self.update(UiMsg::SelectChat(next_jid));
                }
            }
            UiMsg::ComposerFormat(marker) => {
                if let Some(sel) = self.composer.selection() {
                    if !sel.is_empty() {
                        let wrapped = format!("{marker}{sel}{marker}");
                        self.composer.perform(text_editor::Action::Edit(
                            text_editor::Edit::Paste(Arc::new(wrapped)),
                        ));
                        return Task::none();
                    }
                }
                self.composer.perform(text_editor::Action::Edit(
                    text_editor::Edit::Paste(Arc::new(format!("{marker}{marker}"))),
                ));
            }
            UiMsg::QuickMuteActiveChat => {
                if let Some(jid) = self.selected_jid.clone() {
                    let is_muted = self
                        .chats
                        .iter()
                        .find(|c| c.jid == jid)
                        .is_some_and(|c| c.muted_until > 0);
                    let dur = if is_muted {
                        MuteDuration::Unmute
                    } else {
                        MuteDuration::Hours8
                    };
                    return self.update(UiMsg::SetChatMuteDuration(jid, dur));
                }
            }
            UiMsg::QuickArchiveActiveChat => {
                if let Some(jid) = self.selected_jid.clone() {
                    return self.update(UiMsg::ToggleArchiveChat(jid));
                }
            }
            UiMsg::QuickPinActiveChat => {
                if let Some(jid) = self.selected_jid.clone() {
                    return self.update(UiMsg::TogglePinChat(jid));
                }
            }
            UiMsg::OpenStoryViewer => {
                if !self.status_updates.is_empty() {
                    let idx = self
                        .selected_status_id
                        .as_deref()
                        .and_then(|id| self.status_updates.iter().position(|s| s.id == id))
                        .unwrap_or(0);
                    self.story_viewer_idx = Some(idx);
                    self.story_progress = 0.0;
                    self.story_paused = false;
                    self.story_video_player = self
                        .status_updates
                        .get(idx)
                        .and_then(|s| s.media.as_ref())
                        .filter(|a| a.kind == MediaKind::Video)
                        .and_then(|a| a.local_path.clone())
                        .and_then(|p| InlineVideoPlayer::open("story".to_string(), p, true, 1280).ok());
                    self.last_frame = Some(Instant::now());
                }
            }
            UiMsg::CloseStoryViewer => {
                self.story_viewer_idx = None;
                self.story_progress = 0.0;
                self.story_paused = false;
                self.story_video_player = None;
                os_integration::trim_working_set();
            }
            UiMsg::StepStory(delta) => {
                if let Some(idx) = self.story_viewer_idx {
                    let next = idx as i32 + delta;
                    if next >= 0 && (next as usize) < self.status_updates.len() {
                        self.story_viewer_idx = Some(next as usize);
                        self.story_progress = 0.0;
                        self.story_video_player = self
                            .status_updates
                            .get(next as usize)
                            .and_then(|s| s.media.as_ref())
                            .filter(|a| a.kind == MediaKind::Video)
                            .and_then(|a| a.local_path.clone())
                            .and_then(|p| InlineVideoPlayer::open("story".to_string(), p, true, 1280).ok());
                    } else if delta > 0 {
                        self.story_viewer_idx = None;
                        self.story_video_player = None;
                        os_integration::trim_working_set();
                        self.story_progress = 0.0;
                    }
                }
            }
            UiMsg::ToggleStoryPause => {
                self.story_paused = !self.story_paused;
            }
            UiMsg::QuickReactStatus(sender_jid, _status_body, emoji) => {
                let target = Jid::new(sender_jid);
                let local_id = self.record_local_outgoing(
                    &target,
                    emoji.clone(),
                    None,
                    None,
                    false,
                    RichMessagePayload::default(),
                );
                let _ = self.cmd_tx.try_send(WaCommand::SendText {
                    local_id,
                    chat_jid: target,
                    text: emoji,
                    reply_to: None,
                    forwarded: false,
                    mentioned_jids: Vec::new(),
                    ephemeral_secs: 0,
                    disable_link_preview: true,
                });
                self.notice_banner = Some("Reaction sent to status author.".to_string());
            }
            UiMsg::StartSidebarResize => {
                self.resizing_sidebar = true;
                self.last_frame = Some(Instant::now());
            }
            UiMsg::StopSidebarResize => {
                self.dragging_call_pip = false;
                if self.resizing_sidebar {
                    self.resizing_sidebar = false;
                    let _ = self
                        .store
                        .save_setting("sidebar_width", &self.settings.sidebar_width.to_string());
                }
            }
            UiMsg::ToggleCallHandRaised => {
                if let Some(ref c) = self.active_call {
                    let _ = self.cmd_tx.try_send(WaCommand::SetCallHandRaised(!c.hand_raised));
                }
            }
            UiMsg::ToggleCallScreenShare => {
                if let Some(ref c) = self.active_call {
                    let _ = self.cmd_tx.try_send(WaCommand::SetCallScreenShare(!c.screen_sharing));
                }
            }
            UiMsg::SendCallReaction(emoji) => {
                let _ = self.cmd_tx.try_send(WaCommand::SendCallReaction(emoji));
            }
            UiMsg::AdmitCallWaitingUser(u) => {
                let _ = self.cmd_tx.try_send(WaCommand::AdmitCallWaitingUser(u));
            }
            UiMsg::DenyCallWaitingUser(u) => {
                let _ = self.cmd_tx.try_send(WaCommand::DenyCallWaitingUser(u));
            }
            UiMsg::SetGroupHistory(jid, enabled) => {
                let _ = self.cmd_tx.try_send(WaCommand::SetGroupHistory { jid, enabled });
            }
            UiMsg::SetGroupLimitSharing(jid, enabled) => {
                let _ = self.cmd_tx.try_send(WaCommand::SetGroupLimitSharing { jid, enabled });
            }
            UiMsg::PickGroupPicture(jid) => {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("Images", &["jpg", "jpeg", "png", "webp"])
                    .pick_file()
                {
                    if let Ok(raw) = std::fs::read(&path) {
                        if let Ok(img) = ::image::load_from_memory(&raw) {
                            if let Ok(jpeg) = media_cache::encode_jpeg_thumbnail(&img, 640) {
                                let _ = self.cmd_tx.try_send(WaCommand::SetGroupPicture { jid, jpeg });
                            }
                        }
                    }
                }
            }
            UiMsg::MemberLabelDraftChanged(v) => self.member_label_draft = v,
            UiMsg::SaveGroupMemberLabel(jid) => {
                let label = std::mem::take(&mut self.member_label_draft);
                let _ = self.cmd_tx.try_send(WaCommand::UpdateGroupMemberLabel { jid, label });
            }
            UiMsg::ReportMessageToGroupAdmins(jid, mid) => {
                self.action_menu_msg = None;
                let _ = self.cmd_tx.try_send(WaCommand::ReportGroupMessagesToAdmins {
                    jid,
                    message_ids: vec![mid],
                });
            }
            UiMsg::FetchSecurityCode(jid) => {
                let _ = self.cmd_tx.try_send(WaCommand::FetchSecurityCode { jid });
            }
            UiMsg::SaveContactToWa(jid, full_name) => {
                let user = formatting::strip_jid_user(&jid).to_string();
                let pn = self
                    .contact_directory
                    .get(&user)
                    .map(|(p, _)| p.clone())
                    .filter(|p| !p.is_empty())
                    .unwrap_or_else(|| {
                        if jid.ends_with("@s.whatsapp.net") {
                            user.clone()
                        } else {
                            String::new()
                        }
                    });
                let _ = self.store.upsert_saved_contact(&user, &pn, &full_name);
                if !user.is_empty() && !full_name.trim().is_empty() {
                    self.saved_contacts.insert(user, full_name.trim().to_string());
                }
                if !pn.is_empty() && !full_name.trim().is_empty() {
                    self.saved_contacts.insert(pn, full_name.trim().to_string());
                }
                self.chats = self.store.list_chats().unwrap_or_default();
                let _ = self.cmd_tx.try_send(WaCommand::SaveContact { jid, full_name });
            }
            UiMsg::ClearCurrentChatKeepStarred => {
                if let Some(chat_jid) = self.selected_jid.clone() {
                    let _ = self.cmd_tx.try_send(WaCommand::ClearChatKeepStarred { chat_jid });
                }
            }
            UiMsg::ResyncAppState => {
                let _ = self.cmd_tx.try_send(WaCommand::ResyncAppState);
            }
            UiMsg::SelectAudioInput(dev) => {
                self.settings.audio_input_device = dev.clone();
                let _ = self.store.save_setting("audio_input_device", &dev);
                let _ = self.cmd_tx.try_send(WaCommand::UpdateAudioDevices {
                    input: self.settings.audio_input_device.clone(),
                    output: self.settings.audio_output_device.clone(),
                });
            }
            UiMsg::SelectAudioOutput(dev) => {
                self.settings.audio_output_device = dev.clone();
                let _ = self.store.save_setting("audio_output_device", &dev);
                let _ = self.cmd_tx.try_send(WaCommand::UpdateAudioDevices {
                    input: self.settings.audio_input_device.clone(),
                    output: self.settings.audio_output_device.clone(),
                });
            }
            UiMsg::RefreshAudioDevices => {
                self.input_devices = audio_engine::list_input_devices();
                self.output_devices = audio_engine::list_output_devices();
            }
            UiMsg::TestAudioChime => {
                os_integration::play_sound_cue(true, &self.settings.audio_output_device);
            }
            UiMsg::GroupSubjectDraftChanged(v) => self.group_subject_draft = v,
            UiMsg::SubmitGroupSubject(jid) => {
                let subject = std::mem::take(&mut self.group_subject_draft).trim().to_string();
                if !subject.is_empty() {
                    let _ = self.cmd_tx.try_send(WaCommand::UpdateGroupSubject { jid, subject });
                }
            }
            UiMsg::GroupDescDraftChanged(v) => self.group_desc_draft = v,
            UiMsg::SubmitGroupDesc(jid) => {
                let desc = std::mem::take(&mut self.group_desc_draft).trim().to_string();
                let description = (!desc.is_empty()).then_some(desc);
                let _ = self.cmd_tx.try_send(WaCommand::UpdateGroupDescription { jid, description });
            }
            UiMsg::GroupAddPhoneDraftChanged(v) => self.group_add_phone_draft = v,
            UiMsg::SubmitAddGroupMember(jid) => {
                let raw = std::mem::take(&mut self.group_add_phone_draft);
                let phones: Vec<String> = raw
                    .split(',')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect();
                if !phones.is_empty() {
                    if self.share_history_on_add {
                        let recent_messages: Vec<(String, String, bool, i64, String)> = self
                            .messages
                            .iter()
                            .rev()
                            .filter(|m| !m.deleted && !m.body.trim().is_empty())
                            .take(20)
                            .map(|m| {
                                (
                                    m.id.as_str().to_string(),
                                    m.sender.clone(),
                                    matches!(m.direction, MessageDirection::Outgoing),
                                    m.ts,
                                    m.body.clone(),
                                )
                            })
                            .collect();
                        let _ = self.cmd_tx.try_send(WaCommand::AddGroupParticipantsWithHistory {
                            jid,
                            phones,
                            recent_messages,
                        });
                    } else {
                        let _ = self.cmd_tx.try_send(WaCommand::AddGroupParticipants { jid, phones });
                    }
                }
            }
            UiMsg::JoinGroupInviteDraftChanged(v) => self.join_group_invite_draft = v,
            UiMsg::SubmitJoinGroupInvite => {
                let code = std::mem::take(&mut self.join_group_invite_draft).trim().to_string();
                if !code.is_empty() {
                    let clean = code
                        .rsplit('/')
                        .next()
                        .unwrap_or(&code)
                        .trim()
                        .to_string();
                    let _ = self.cmd_tx.try_send(WaCommand::JoinGroupByInvite { code: clean });
                }
            }
            UiMsg::RemoveGroupPicture(jid) => {
                let _ = self.cmd_tx.try_send(WaCommand::RemoveGroupPicture { jid });
            }
            UiMsg::SetGroupMemberAddMode(jid, admins_only) => {
                let _ = self.cmd_tx.try_send(WaCommand::SetGroupMemberAddMode { jid, admins_only });
            }
            UiMsg::SetGroupNoFrequentlyForwarded(jid, restrict) => {
                let _ = self.cmd_tx.try_send(WaCommand::SetGroupNoFrequentlyForwarded { jid, restrict });
            }
            UiMsg::NewChannelNameChanged(v) => self.new_channel_name_draft = v,
            UiMsg::CreateChannel => {
                let name = std::mem::take(&mut self.new_channel_name_draft).trim().to_string();
                if !name.is_empty() {
                    let _ = self.cmd_tx.try_send(WaCommand::CreateChannel {
                        name,
                        description: None,
                    });
                }
            }
            UiMsg::ChannelPostDraftChanged(v) => self.channel_post_draft = v,
            UiMsg::PublishChannelText(jid) => {
                let text = std::mem::take(&mut self.channel_post_draft).trim().to_string();
                if !text.is_empty() {
                    let _ = self.cmd_tx.try_send(WaCommand::PostChannelText { jid, text });
                }
            }
            UiMsg::PublishChannelPoll(jid) => {
                let question = std::mem::take(&mut self.channel_post_draft).trim().to_string();
                let q = if question.is_empty() {
                    "Quick poll".to_string()
                } else {
                    question
                };
                let _ = self.cmd_tx.try_send(WaCommand::PostChannelPoll {
                    jid,
                    question: q,
                    options: vec!["Yes".to_string(), "No".to_string()],
                    selectable_count: 1,
                });
            }
            UiMsg::DeleteChannelPost(jid, message_id) => {
                let _ = self.cmd_tx.try_send(WaCommand::DeleteChannelPost { jid, message_id });
            }
            UiMsg::DeleteChannel(jid) => {
                let _ = self.cmd_tx.try_send(WaCommand::DeleteChannel { jid });
            }
            UiMsg::ChannelEditNameChanged(v) => self.channel_edit_name_draft = v,
            UiMsg::ChannelEditDescChanged(v) => self.channel_edit_desc_draft = v,
            UiMsg::UpdateChannelInfo(jid) => {
                let name = std::mem::take(&mut self.channel_edit_name_draft).trim().to_string();
                let desc = std::mem::take(&mut self.channel_edit_desc_draft).trim().to_string();
                let _ = self.cmd_tx.try_send(WaCommand::UpdateChannel {
                    jid,
                    name: (!name.is_empty()).then_some(name),
                    description: (!desc.is_empty()).then_some(desc),
                });
            }
            UiMsg::VoteChannelPoll(jid, server_id, option_names) => {
                let _ = self.cmd_tx.try_send(WaCommand::VoteChannelPoll {
                    jid,
                    server_id,
                    option_names,
                });
            }
            UiMsg::FetchChannelFollowers(jid) => {
                let _ = self.cmd_tx.try_send(WaCommand::FetchChannelFollowers { jid });
            }
            UiMsg::FetchChannelAdminInfo(jid) => {
                let _ = self.cmd_tx.try_send(WaCommand::FetchChannelAdminInfo { jid });
            }
            UiMsg::SubgroupNameDraftChanged(v) => self.subgroup_name_draft = v,
            UiMsg::CreateCommunitySubgroup(community_jid) => {
                let name = std::mem::take(&mut self.subgroup_name_draft).trim().to_string();
                if !name.is_empty() {
                    let _ = self.cmd_tx.try_send(WaCommand::CreateCommunitySubgroup {
                        community_jid,
                        name,
                        participant_phones: Vec::new(),
                    });
                }
            }
            UiMsg::LinkGroupJidDraftChanged(v) => self.link_group_jid_draft = v,
            UiMsg::LinkCommunitySubgroup(community_jid) => {
                let group_jid = std::mem::take(&mut self.link_group_jid_draft).trim().to_string();
                if !group_jid.is_empty() {
                    let _ = self.cmd_tx.try_send(WaCommand::LinkSubgroupToCommunity {
                        community_jid,
                        group_jid,
                    });
                }
            }
            UiMsg::UnlinkCommunitySubgroup(community_jid, group_jid) => {
                let _ = self.cmd_tx.try_send(WaCommand::UnlinkSubgroupFromCommunity {
                    community_jid,
                    group_jid,
                });
            }
            UiMsg::DeactivateCommunity(community_jid) => {
                let _ = self.cmd_tx.try_send(WaCommand::DeactivateCommunity { community_jid });
            }
            UiMsg::RevokeStatusItem(id) => {
                let recipients: Vec<String> = self
                    .chats
                    .iter()
                    .filter(|c| c.jid.as_str().ends_with("@s.whatsapp.net"))
                    .map(|c| c.jid.as_str().to_string())
                    .take(50)
                    .collect();
                let _ = self.store.delete_status_update(&id);
                self.status_updates = self.store.list_status_updates();
                self.selected_status_id = None;
                let _ = self.cmd_tx.try_send(WaCommand::RevokeStatus {
                    message_id: id,
                    recipients,
                });
            }
            UiMsg::MuteUserStatus(jid, muted) => {
                let _ = self.cmd_tx.try_send(WaCommand::SetUserStatusMute { jid, muted });
                self.notice_banner = Some("Updated status mute preference.".to_string());
            }
            UiMsg::RemoveContactFromWa(jid) => {
                let _ = self.cmd_tx.try_send(WaCommand::RemoveContact { jid });
            }
            UiMsg::UsernameLookupDraftChanged(v) => self.username_lookup_draft = v,
            UiMsg::SubmitUsernameLookup => {
                let username = std::mem::take(&mut self.username_lookup_draft)
                    .trim()
                    .trim_start_matches('@')
                    .to_string();
                if !username.is_empty() {
                    let _ = self.cmd_tx.try_send(WaCommand::LookupUsername { username });
                }
            }
            UiMsg::LoadBotsDirectory => {
                let _ = self.cmd_tx.try_send(WaCommand::FetchBots);
            }
            UiMsg::ToggleMessageLabel(chat_jid, message_id, label_id, attached) => {
                self.action_menu_msg = None;
                let _ = self.store.toggle_message_label(&message_id, &label_id, attached);
                for m in &mut self.messages {
                    if m.id.as_str() == message_id {
                        if attached {
                            if !m.rich.label_ids.iter().any(|l| l == &label_id) {
                                m.rich.label_ids.push(label_id.clone());
                            }
                        } else {
                            m.rich.label_ids.retain(|l| l != &label_id);
                        }
                    }
                }
                let _ = self.cmd_tx.try_send(WaCommand::SetMessageLabel {
                    chat_jid,
                    message_id,
                    label_id,
                    attached,
                });
            }
            UiMsg::ToggleCallApprovalRequired => {
                if let Some(ref c) = self.active_call {
                    let _ = self.cmd_tx.try_send(WaCommand::SetCallApprovalRequired(!c.approval_required));
                }
            }
            UiMsg::InviteActiveChatToCall => {
                if let Some(ref jid) = self.selected_jid {
                    let _ = self.cmd_tx.try_send(WaCommand::InviteCallParticipant(jid.as_str().to_string()));
                } else {
                    self.notice_banner = Some("Open a chat first to invite that contact into the active call.".to_string());
                }
            }
            UiMsg::InspectOrderFromCard { seller_jid, order_id, token } => {
                let target_biz = if seller_jid.is_empty() {
                    self.selected_jid
                        .as_ref()
                        .map(|j| j.as_str().to_string())
                        .unwrap_or_default()
                } else {
                    seller_jid
                };
                self.order_id_draft = order_id.clone();
                self.order_token_draft = token.clone();
                self.active_tab = SidebarTab::BusinessTools;
                let _ = self.cmd_tx.try_send(WaCommand::FetchOrder {
                    business_jid: target_biz,
                    order_id,
                    token,
                });
            }
            UiMsg::JoinGroupInviteV4 { group_jid, code, expiration, admin_jid } => {
                let _ = self.cmd_tx.try_send(WaCommand::JoinGroupInviteV4 {
                    group_jid,
                    code,
                    expiration,
                    admin_jid,
                });
            }
            UiMsg::RetryUndecryptableMessage(mid) => {
                let _ = self.cmd_tx.try_send(WaCommand::RetryUndecryptableMessage {
                    message_id: mid.as_str().to_string(),
                });
            }
            UiMsg::BeginComment(mid) => {
                if let Some(m) = self.messages.iter().find(|m| m.id == mid) {
                    let preview: String = m.body.chars().take(48).collect();
                    self.commenting_on_msg = Some((
                        mid,
                        m.sender.clone(),
                        matches!(m.direction, MessageDirection::Outgoing),
                        if preview.is_empty() { "Post".to_string() } else { preview },
                    ));
                    self.replying_to = None;
                    self.action_menu_msg = None;
                }
            }
            UiMsg::CancelComment => {
                self.commenting_on_msg = None;
            }
            UiMsg::SendPendingAsSticker => {
                if let (Some(chat_jid), Some(cur)) = (
                    self.selected_jid.clone(),
                    self.pending_attachments.get(self.active_pending_idx).cloned(),
                ) {
                    match media_cache::encode_webp_sticker(&cur.src_path, &cur.edit_ops) {
                        Ok(webp_bytes) => {
                            let sticker_path = self
                                .stickers_dir
                                .join(format!("custom_sticker_{}.webp", now_unix_nanos()));
                            let _ = std::fs::create_dir_all(&self.stickers_dir);
                            let _ = std::fs::write(&sticker_path, &webp_bytes);
                            let att = MediaAttachment {
                                kind: MediaKind::Sticker,
                                local_path: Some(sticker_path.clone()),
                                thumb_path: Some(sticker_path),
                                file_name: Some("sticker.webp".to_string()),
                                mime_type: Some("image/webp".to_string()),
                                file_size: webp_bytes.len() as u64,
                                width: Some(512),
                                height: Some(512),
                            };
                            let local_id = self.record_local_outgoing(
                                &chat_jid,
                                String::new(),
                                Some(att),
                                None,
                                false,
                                RichMessagePayload::default(),
                            );
                            let _ = self.cmd_tx.try_send(WaCommand::SendSticker {
                                local_id,
                                chat_jid,
                                webp_bytes,
                            });
                            self.pending_attachments.remove(self.active_pending_idx);
                            self.active_pending_idx = 0;
                            self.local_stickers = load_saved_stickers(&self.stickers_dir);
                            self.notice_banner = Some("Sent custom 512x512 WebP sticker!".to_string());
                            return self.snap_timeline_bottom();
                        }
                        Err(e) => {
                            self.notice_banner = Some(format!("Sticker encode failed: {e}"));
                        }
                    }
                }
            }
            UiMsg::RingActiveChatInCall => {
                if let Some(ref jid) = self.selected_jid {
                    let _ = self.cmd_tx.try_send(WaCommand::RingCallParticipant(jid.as_str().to_string()));
                } else {
                    self.notice_banner = Some("Open a chat to ring that participant.".to_string());
                }
            }
            UiMsg::PickCustomChatWallpaper(jid_str) => {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("Images", &["png", "jpg", "jpeg", "webp"])
                    .pick_file()
                {
                    if let Ok(bytes) = std::fs::read(&path) {
                        let _ = self.cmd_tx.try_send(WaCommand::SetChatCustomWallpaper {
                            chat_jid: Jid::new(jid_str),
                            image_bytes: bytes,
                            dim_level: Some(self.settings.custom_bg_dim as f32 / 100.0),
                        });
                    }
                }
            }
            UiMsg::ToggleFavoriteActiveChat => {
                if let Some(chat_jid) = self.selected_jid.clone() {
                    let currently_fav = self
                        .chats
                        .iter()
                        .find(|c| c.jid == chat_jid)
                        .is_some_and(|c| c.favorite);
                    let _ = self.store.set_chat_favorite(&chat_jid, !currently_fav);
                    self.chats = self.store.list_chats().unwrap_or_default();
                    let favs = self.store.list_favorites();
                    let _ = self.cmd_tx.try_send(WaCommand::SyncFavorites { chat_jids: favs });
                    self.notice_banner = Some(if !currently_fav {
                        "Added chat to Favorites (synced).".to_string()
                    } else {
                        "Removed chat from Favorites (synced).".to_string()
                    });
                }
            }
            UiMsg::FetchOlderHistoryFromPhone => {
                if let Some(chat_jid) = self.selected_jid.clone() {
                    if let Some(oldest) = self.messages.first() {
                        let _ = self.cmd_tx.try_send(WaCommand::FetchOlderHistory {
                            chat_jid,
                            oldest_msg_id: oldest.id.as_str().to_string(),
                            oldest_from_me: matches!(oldest.direction, MessageDirection::Outgoing),
                            oldest_ts_ms: oldest.ts.saturating_mul(1000),
                            count: 50,
                        });
                    } else {
                        self.notice_banner = Some("No anchor message yet to request older history.".to_string());
                    }
                }
            }
            UiMsg::ContactNoteDraftChanged(v) => self.contact_note_draft = v,
            UiMsg::SaveContactNote(chat_jid) => {
                let content = self.contact_note_draft.trim().to_string();
                if !content.is_empty() {
                    let id = format!("note_{}", now_unix_nanos());
                    let now = now_unix_secs();
                    let _ = self.store.upsert_contact_note(&ContactNote {
                        id: id.clone(),
                        chat_jid: chat_jid.clone(),
                        content: content.clone(),
                        updated_at: now,
                    });
                    self.contact_note_draft.clear();
                    let _ = self.cmd_tx.try_send(WaCommand::UpsertContactNote {
                        id,
                        chat_jid,
                        content,
                    });
                }
            }
            UiMsg::DeleteContactNote(id, chat_jid) => {
                let _ = self.store.delete_contact_note(&id);
                let _ = self.cmd_tx.try_send(WaCommand::DeleteContactNote { id, chat_jid });
            }
            UiMsg::PreviewCallLink(video) => {
                let raw = self.call_link_input.trim().to_string();
                if !raw.is_empty() {
                    let _ = self.cmd_tx.try_send(WaCommand::PreviewCallLink {
                        token_or_url: raw,
                        video,
                    });
                }
            }
            UiMsg::SendCatalogProductToActiveChat(product) => {
                if let Some(chat_jid) = self.selected_jid.clone() {
                    let biz_jid = self.own_jid.clone().unwrap_or_else(|| chat_jid.as_str().to_string());
                    let eph = self.active_chat_ephemeral_secs(&chat_jid);
                    let local_id = self.record_local_outgoing(
                        &chat_jid,
                        format!("{} - {}", product.name, product.price_display),
                        None,
                        None,
                        false,
                        RichMessagePayload::default(),
                    );
                    let _ = self.cmd_tx.try_send(WaCommand::SendCatalogProduct {
                        local_id,
                        chat_jid,
                        business_jid: biz_jid,
                        product,
                        ephemeral_secs: eph,
                    });
                    self.active_tab = SidebarTab::Chats;
                    return self.snap_timeline_bottom();
                } else {
                    self.notice_banner = Some("Open a chat first before sending a catalog product card.".to_string());
                }
            }
            UiMsg::SaveBusinessHours(is_24h) => {
                let _ = self.cmd_tx.try_send(WaCommand::UpdateBusinessProfile {
                    description: None,
                    address: None,
                    email: None,
                    websites: Vec::new(),
                    categories: None,
                    hours_note: None,
                    hours_open_mins: if is_24h { None } else { Some(540) },
                    hours_close_mins: if is_24h { None } else { Some(1080) },
                    hours_24h: is_24h,
                    latitude: None,
                    longitude: None,
                });
            }
            UiMsg::SaveBroadcastList => {
                let recipients: Vec<String> = self.broadcast_targets.iter().cloned().collect();
                if recipients.is_empty() {
                    self.notice_banner = Some("Select at least one recipient to save a broadcast list.".to_string());
                } else {
                    let id = format!("bcast_{}", now_unix_secs());
                    let name = format!("Broadcast ({})", recipients.len());
                    let _ = self.cmd_tx.try_send(WaCommand::SaveBusinessBroadcastList {
                        id,
                        name,
                        recipients,
                    });
                }
            }
            UiMsg::RequestFullHistorySync => {
                let _ = self.cmd_tx.try_send(WaCommand::RequestFullHistorySync {
                    duration_days: Some(90),
                });
            }
            UiMsg::InsertEmojiShortcode(emoji) => {
                let current = self.composer.text();
                let updated = if let Some(colon_pos) = current.rfind(':') {
                    format!("{}{emoji} ", &current[..colon_pos])
                } else {
                    format!("{current}{emoji} ")
                };
                self.composer = text_editor::Content::with_text(&updated);
                return self.auto_scroll_composer();
            }
            UiMsg::SelectCustomList(list_id) => {
                self.active_custom_list = list_id;
            }
            UiMsg::ToggleNewCustomListInput => {
                self.show_new_custom_list = !self.show_new_custom_list;
                self.new_custom_list_draft.clear();
            }
            UiMsg::NewCustomListDraftChanged(v) => self.new_custom_list_draft = v,
            UiMsg::CreateCustomList => {
                let name = self.new_custom_list_draft.trim().to_string();
                if !name.is_empty() {
                    let id = format!("list_{}", now_unix_secs() % 100_000);
                    let _ = self.store.upsert_custom_list(&id, &name, now_unix_secs());
                    if let Some(ref sel) = self.selected_jid {
                        let _ = self.store.set_custom_list_member(&id, sel.as_str(), true);
                    }
                    self.custom_lists = self.store.list_custom_lists();
                    let _ = self.cmd_tx.try_send(WaCommand::EditLabel {
                        id,
                        name: name.clone(),
                        color: 4,
                        is_custom_list: true,
                    });
                    self.new_custom_list_draft.clear();
                    self.show_new_custom_list = false;
                    self.notice_banner = Some(format!("Created custom list '{name}' (synced)."));
                }
            }
            UiMsg::OpenMetaAiQuick => {
                if self.bots.is_empty() {
                    let _ = self.cmd_tx.try_send(WaCommand::FetchBots);
                    self.active_tab = SidebarTab::Chats;
                    self.show_new_chat = true;
                    self.notice_banner = Some("Loading Meta AI & official bots directory...".to_string());
                } else if let Some(first) = self.bots.first() {
                    let jid = Jid::new(first.jid.clone());
                    self.active_tab = SidebarTab::Chats;
                    return self.update(UiMsg::SelectChat(jid));
                }
            }
            UiMsg::TogglePlayVideo(mid, path) => {
                let path = self.resolve_media_path(&path);
                let same = self
                    .active_video_player
                    .as_ref()
                    .is_some_and(|vp| vp.id == mid.as_str());
                if same {
                    if let Some(vp) = self.active_video_player.as_mut() {
                        vp.toggle_play();
                    }
                } else {
                    self.active_video_player = None;
                    self.active_audio_player = None;
                    match InlineVideoPlayer::open_with_audio(
                        mid.as_str().to_string(),
                        path,
                        false,
                        960,
                        &self.settings.audio_output_device,
                        false,
                    ) {
                        Ok(vp) => {
                            self.active_video_player = Some(vp);
                        }
                        Err(e) => {
                            self.notice_banner = Some(format!(
                                "Inline video decode unavailable ({e}); click external icon to open."
                            ));
                        }
                    }
                }
            }
            UiMsg::StartVideoCall(peer_jid, peer_name, is_group) => {
                self.remote_call_video = None;
                let _ = self.cmd_tx.try_send(WaCommand::StartVideoCall {
                    peer_jid,
                    peer_name,
                    is_group,
                });
            }
            UiMsg::UpgradeCallToVideo => {
                let _ = self.cmd_tx.try_send(WaCommand::UpgradeCallToVideo);
            }
            UiMsg::AcceptCallVideoUpgrade => {
                let _ = self.cmd_tx.try_send(WaCommand::AcceptCallVideoUpgrade);
            }
            UiMsg::StopCallVideo => {
                self.remote_call_video = None;
                let _ = self.cmd_tx.try_send(WaCommand::StopCallVideo);
                os_integration::trim_working_set();
            }
            UiMsg::TogglePendingPtv => {
                if let Some(cur) = self.pending_attachments.get_mut(self.active_pending_idx) {
                    cur.ptv = !cur.ptv;
                }
            }
            UiMsg::SetGroupAddVisibility(aud) => {
                self.settings.group_add_visibility = aud;
                let _ = self.store.save_setting("group_add_visibility", aud.as_str());
                let _ = self.cmd_tx.try_send(WaCommand::UpdatePrivacy {
                    field: PrivacySettingField::GroupAdd,
                    audience: aud,
                    enabled: true,
                });
            }
            UiMsg::ChannelDirectoryQueryChanged(v) => self.channel_directory_query = v,
            UiMsg::BrowseChannelsDirectory => {
                let q = self.channel_directory_query.trim().to_string();
                self.notice_banner = Some("Searching public WhatsApp Channels...".to_string());
                let _ = self.cmd_tx.try_send(WaCommand::BrowseChannelsDirectory { query: q });
            }
            UiMsg::FollowDirectoryChannel(jid) => {
                let _ = self.cmd_tx.try_send(WaCommand::FollowChannel { jid });
                let _ = self.cmd_tx.try_send(WaCommand::FetchChannels);
            }
            UiMsg::PinChannelPost(jid, server_id, pin) => {
                let _ = self.cmd_tx.try_send(WaCommand::PinChannelPost { jid, server_id, pin });
            }
            UiMsg::FetchChannelInsights(jid) => {
                let _ = self.cmd_tx.try_send(WaCommand::FetchChannelInsights { jid });
            }
            UiMsg::ChannelAdminInviteDraftChanged(v) => self.channel_admin_invite_draft = v,
            UiMsg::InviteChannelAdmin(jid) => {
                let raw = std::mem::take(&mut self.channel_admin_invite_draft).trim().to_string();
                if !raw.is_empty() {
                    let user_jid = if raw.contains('@') {
                        raw
                    } else {
                        let digits: String = raw.chars().filter(|c| c.is_ascii_digit()).collect();
                        format!("{digits}@s.whatsapp.net")
                    };
                    let _ = self.cmd_tx.try_send(WaCommand::InviteChannelAdmin { jid, user_jid });
                }
            }
            UiMsg::AcceptChannelAdminInvite(jid) => {
                let _ = self.cmd_tx.try_send(WaCommand::AcceptChannelAdminInvite { jid });
            }
            UiMsg::StickerPackDraftChanged(v) => self.sticker_pack_draft = v,
            UiMsg::FetchStickerPack => {
                let pid = std::mem::take(&mut self.sticker_pack_draft).trim().to_string();
                if !pid.is_empty() {
                    self.notice_banner = Some(format!("Downloading sticker pack '{pid}'..."));
                    let _ = self.cmd_tx.try_send(WaCommand::FetchStickerPack {
                        pack_id: pid,
                        stickers_dir: self.stickers_dir.clone(),
                    });
                }
            }
            UiMsg::ToggleShareHistoryOnAdd => {
                self.share_history_on_add = !self.share_history_on_add;
            }
            UiMsg::FetchGroupReportedMessages(jid) => {
                let _ = self.cmd_tx.try_send(WaCommand::FetchGroupReportedMessages { jid });
            }
            UiMsg::OwnUsernameDraftChanged(v) => self.own_username_draft = v,
            UiMsg::CheckOwnUsernameAvailability => {
                let u = self.own_username_draft.trim().to_string();
                if !u.is_empty() {
                    self.username_status = Some("Checking availability...".to_string());
                    let _ = self.cmd_tx.try_send(WaCommand::CheckUsernameAvailability { username: u });
                }
            }
            UiMsg::SetOwnUsername => {
                let u = self.own_username_draft.trim().to_string();
                if !u.is_empty() {
                    let _ = self.cmd_tx.try_send(WaCommand::SetOwnUsername { username: u });
                }
            }
            UiMsg::ToggleVideoMute => {
                if let Some(vp) = self.active_video_player.as_mut() {
                    let _ = vp.toggle_mute();
                }
            }
            UiMsg::SeekVideo(frac) => {
                if let Some(vp) = self.active_video_player.as_mut() {
                    vp.seek_fraction(frac);
                }
            }
            UiMsg::SetVideoVolume(pct) => {
                if let Some(vp) = self.active_video_player.as_mut() {
                    vp.set_volume_pct(pct);
                }
            }
            UiMsg::ToggleVideoPip => {
                if self.active_video_player.is_some() {
                    self.video_pip_detached = !self.video_pip_detached;
                    if self.video_pip_detached && self.lightbox.as_ref().is_some_and(|l| l.is_video) {
                        self.lightbox = None;
                    }
                } else {
                    self.video_pip_detached = false;
                }
            }
            UiMsg::CloseVideoPip => {
                self.video_pip_detached = false;
                self.active_video_player = None;
            }
            UiMsg::SwitchCallVideoSource(mode) => {
                let _ = self.cmd_tx.try_send(WaCommand::SwitchCallVideoSource(mode));
            }
            UiMsg::ToggleCallMinimized => {
                self.call_hud_minimized = !self.call_hud_minimized;
                if self.call_hud_minimized && self.call_pip_pos.0 <= 30.0 && self.call_pip_pos.1 <= 30.0 {
                    self.call_pip_pos = ((self.win_w - 324.0).max(20.0), 22.0);
                }
            }
            UiMsg::StartDragCallPip => {
                self.dragging_call_pip = true;
            }
            UiMsg::ToggleVoiceRecLock => {
                self.voice_rec_locked = !self.voice_rec_locked;
            }
            UiMsg::DismissComposerLinkPreview(url) => {
                self.dismissed_composer_preview_url = Some(url);
            }
            UiMsg::ExportActiveChat => {
                self.show_header_menu = false;
                if let Some(jid) = self.selected_jid.clone() {
                    let chat_name = self.resolve_display_name(
                        self.chats
                            .iter()
                            .find(|c| c.jid == jid)
                            .map(|c| c.name.as_str())
                            .unwrap_or(""),
                        jid.as_str(),
                    );
                    let safe_name: String = chat_name
                        .chars()
                        .map(|c| if c.is_alphanumeric() || c == ' ' || c == '-' || c == '_' { c } else { '_' })
                        .collect();
                    let default_file = format!("WhatsApp Chat - {}.txt", safe_name.trim());
                    if let Some(dest) = rfd::FileDialog::new()
                        .set_file_name(&default_file)
                        .add_filter("Text file", &["txt"])
                        .save_file()
                    {
                        let msgs = self.store.load_messages(&jid, 50_000).unwrap_or_default();
                        let mut out = String::new();
                        for m in &msgs {
                            let ts_str = formatting::format_chat_list_time(m.ts);
                            let who = if matches!(m.direction, MessageDirection::Outgoing) {
                                "You".to_string()
                            } else {
                                self.resolve_display_name("", &m.sender)
                            };
                            let content = if m.deleted {
                                "This message was deleted".to_string()
                            } else if let Some(att) = &m.media {
                                att.sidebar_preview(&m.body)
                            } else if let Some(cb) = &m.rich.call_bubble {
                                if cb.missed {
                                    "Missed call".to_string()
                                } else if cb.is_video {
                                    "Video call".to_string()
                                } else {
                                    "Voice call".to_string()
                                }
                            } else {
                                m.body.clone()
                            };
                            out.push_str(&format!("[{ts_str}] {who}: {content}\n"));
                        }
                        match std::fs::write(&dest, out) {
                            Ok(()) => {
                                self.notice_banner = Some(format!(
                                    "Exported {} messages to {}",
                                    msgs.len(),
                                    dest.display()
                                ));
                            }
                            Err(e) => {
                                self.notice_banner = Some(format!("Chat export failed: {e}"));
                            }
                        }
                    }
                }
            }
            UiMsg::AddProductToCart(prod) => {
                if let Some(existing) = self.biz_cart.iter_mut().find(|i| i.product.id == prod.id) {
                    existing.quantity = existing.quantity.saturating_add(1);
                } else {
                    self.biz_cart.push(crate::types::CartItem {
                        product: prod,
                        quantity: 1,
                    });
                }
            }
            UiMsg::RemoveProductFromCart(pid) => {
                self.biz_cart.retain(|i| i.product.id != pid);
            }
            UiMsg::ClearBusinessCart => {
                self.biz_cart.clear();
            }
            UiMsg::SubmitBusinessOrder => {
                if !self.biz_cart.is_empty() {
                    let biz_jid = self
                        .selected_jid
                        .as_ref()
                        .map(|j| j.as_str().to_string())
                        .or_else(|| self.own_jid.clone())
                        .unwrap_or_default();
                    let items: Vec<serde_json::Value> = self
                        .biz_cart
                        .iter()
                        .map(|i| {
                            serde_json::json!({
                                "id": i.product.id,
                                "name": i.product.name,
                                "quantity": i.quantity,
                            })
                        })
                        .collect();
                    let products_json = serde_json::Value::Array(items).to_string();
                    let _ = self.cmd_tx.try_send(WaCommand::CreateBusinessOrder {
                        business_jid: biz_jid,
                        products_json,
                    });
                    self.biz_cart.clear();
                    self.notice_banner = Some("Submitting business order...".to_string());
                }
            }
            UiMsg::ReportCatalogProduct(product_id) => {
                let biz_jid = self
                    .selected_jid
                    .as_ref()
                    .map(|j| j.as_str().to_string())
                    .or_else(|| self.own_jid.clone())
                    .unwrap_or_default();
                let _ = self.cmd_tx.try_send(WaCommand::ReportCatalogProduct {
                    business_jid: biz_jid,
                    product_id,
                });
            }
            UiMsg::BizCoverTokenDraftChanged(v) => self.biz_cover_token_draft = v,
            UiMsg::SetBusinessCoverPhoto => {
                let id = self.biz_cover_id_draft.trim().to_string();
                let token = self.biz_cover_token_draft.trim().to_string();
                if !id.is_empty() && !token.is_empty() {
                    let _ = self.cmd_tx.try_send(WaCommand::SetBusinessCoverPhoto {
                        id,
                        token,
                        timestamp: now_unix_secs(),
                    });
                } else {
                    self.notice_banner = Some("Enter both cover photo fbid and meta_hmac token first.".to_string());
                }
            }
            UiMsg::BizCategoryQueryChanged(v) => self.biz_cat_query_draft = v,
            UiMsg::FetchBusinessCategories => {
                let query = self.biz_cat_query_draft.clone();
                let _ = self.cmd_tx.try_send(WaCommand::FetchBusinessCategories { query });
            }
            UiMsg::FetchBusinessShortLinks => {
                if let Some(biz_jid) = self.own_jid.clone() {
                    let _ = self.cmd_tx.try_send(WaCommand::FetchBusinessShortLinks {
                        business_jid: biz_jid,
                    });
                }
            }
            UiMsg::ToggleBusinessAiAutoReply => {
                self.biz_ai_autoreply_enabled = !self.biz_ai_autoreply_enabled;
                let target = self
                    .selected_jid
                    .as_ref()
                    .map(|j| j.as_str().to_string())
                    .unwrap_or_default();
                let (consumer_lid, phone_number) = if target.ends_with("@lid") {
                    (target, None)
                } else {
                    let digits: String = formatting::strip_jid_user(&target)
                        .chars()
                        .filter(|c| c.is_ascii_digit())
                        .collect();
                    (String::new(), digits.parse::<i64>().ok())
                };
                let _ = self.cmd_tx.try_send(WaCommand::SetBusinessAiAutoReply {
                    consumer_lid,
                    phone_number,
                    enabled: self.biz_ai_autoreply_enabled,
                });
            }
            UiMsg::LabelChannelPostAi(jid, server_id) => {
                let _ = self.cmd_tx.try_send(WaCommand::LabelChannelPostAi { jid, server_id });
            }
            UiMsg::LabelChannelPostPaidPartnership(jid, server_id) => {
                let _ = self
                    .cmd_tx
                    .try_send(WaCommand::LabelChannelPostPaidPartnership { jid, server_id });
            }
            UiMsg::ReRequestCallVideoUpgrade => {
                let _ = self.cmd_tx.try_send(WaCommand::ReRequestCallVideoUpgrade);
                self.notice_banner = Some("Re-requested video upgrade from peer.".to_string());
            }
            UiMsg::RotateCallVideoOrientation => {
                self.call_video_orientation = (self.call_video_orientation + 1) % 4;
                let _ = self
                    .cmd_tx
                    .try_send(WaCommand::SetCallVideoOrientation(self.call_video_orientation));
            }
            #[cfg(feature = "passkey")]
            UiMsg::ConfirmPasskey => {
                let _ = self.cmd_tx.try_send(WaCommand::ConfirmPasskey);
                self.notice_banner = Some("Sent passkey confirmation to WhatsApp.".to_string());
            }
            UiMsg::ExportCurrentChat => {
                if let Some(jid) = self.selected_jid.clone() {
                    let chat_name = self.resolve_display_name(
                        self.chats
                            .iter()
                            .find(|c| c.jid == jid)
                            .map(|c| c.name.as_str())
                            .unwrap_or(""),
                        jid.as_str(),
                    );
                    let safe_name: String = chat_name
                        .chars()
                        .map(|c| if c.is_alphanumeric() || c == ' ' || c == '-' || c == '_' { c } else { '_' })
                        .collect();
                    let default_file = format!("WhatsApp Chat - {}.txt", safe_name.trim());
                    if let Some(dest) = rfd::FileDialog::new()
                        .set_file_name(&default_file)
                        .add_filter("Text file", &["txt"])
                        .save_file()
                    {
                        let rows = self.store.list_all_messages_for_export(&jid).unwrap_or_default();
                        let mut out = String::new();
                        for (ts, sender, from_me, body, media_name) in &rows {
                            let ts_str = formatting::format_chat_list_time(*ts);
                            let who = if *from_me {
                                "You".to_string()
                            } else {
                                self.resolve_display_name(sender, sender)
                            };
                            let content = if !body.trim().is_empty() {
                                self.resolve_message_body(body)
                            } else if let Some(mn) = media_name {
                                format!("<Media: {mn}>")
                            } else {
                                "<Media omitted>".to_string()
                            };
                            out.push_str(&format!("[{ts_str}] {who}: {content}\n"));
                        }
                        match std::fs::write(&dest, out) {
                            Ok(_) => {
                                self.notice_banner = Some(format!(
                                    "Exported {} messages to {}",
                                    rows.len(),
                                    dest.display()
                                ));
                            }
                            Err(e) => {
                                self.notice_banner = Some(format!("Chat export failed: {e}"));
                            }
                        }
                    }
                }
            }
            UiMsg::BatchReuploadChatMedia => {
                if let Some(jid) = self.selected_jid.clone() {
                    let items: Vec<(MessageId, bool)> = self
                        .messages
                        .iter()
                        .rev()
                        .filter(|m| m.media.is_some())
                        .take(20)
                        .map(|m| (m.id.clone(), matches!(m.direction, MessageDirection::Outgoing)))
                        .collect();
                    if items.is_empty() {
                        self.notice_banner = Some("No media messages in this chat to refresh.".to_string());
                    } else {
                        let _ = self.cmd_tx.try_send(WaCommand::RequestMediaReuploadBatch {
                            chat_jid: jid,
                            items,
                        });
                        self.notice_banner = Some("Requesting batch media re-upload...".to_string());
                    }
                }
            }
            UiMsg::FetchContactUserInfo(jid) => {
                let _ = self.cmd_tx.try_send(WaCommand::FetchUserInfo { jids: vec![jid] });
                self.notice_banner = Some("Refreshing verified contact info via usync...".to_string());
            }
            UiMsg::PickStatusAudio => {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("Audio", &["ogg", "opus", "mp3", "wav", "m4a"])
                    .pick_file()
                {
                    let recipients: Vec<String> = self
                        .chats
                        .iter()
                        .filter(|c| !c.jid.as_str().ends_with("@g.us"))
                        .map(|c| c.jid.as_str().to_string())
                        .take(250)
                        .collect();
                    let _ = self.cmd_tx.try_send(WaCommand::PostAudioStatus {
                        path,
                        recipients,
                        audience: self.status_audience,
                    });
                    self.notice_banner = Some("Uploading voice status...".to_string());
                }
            }
            UiMsg::LikeStatus(status_id, sender_jid) => {
                let _ = self.cmd_tx.try_send(WaCommand::LikeStatus { status_id, sender_jid });
            }
            UiMsg::FetchChannelMyAddOns(jid) => {
                let _ = self.cmd_tx.try_send(WaCommand::FetchChannelMyAddOns { jid });
            }
            UiMsg::ToggleChannelAdminMute(jid, muted) => {
                let _ = self.cmd_tx.try_send(WaCommand::SetChannelAdminMute { jid, muted });
            }
            UiMsg::FetchCommunityLinkedStats(community_jid) => {
                let _ = self.cmd_tx.try_send(WaCommand::FetchCommunityLinkedStats { community_jid });
            }
            UiMsg::RemoveCommunityMember(community_jid) => {
                let raw = self.link_group_jid_draft.trim().to_string();
                if raw.is_empty() {
                    self.notice_banner = Some(
                        "Enter a member phone or JID in the input box above first to remove them from the community."
                            .to_string(),
                    );
                } else {
                    let jid = if raw.contains('@') {
                        raw
                    } else {
                        let digits: String = raw.chars().filter(char::is_ascii_digit).collect();
                        format!("{digits}@s.whatsapp.net")
                    };
                    let _ = self.cmd_tx.try_send(WaCommand::RemoveCommunityParticipants {
                        community_jid,
                        participant_jids: vec![jid],
                    });
                    self.link_group_jid_draft.clear();
                }
            }
            UiMsg::TranscribeVoiceNote(mid, path) => {
                if self.voice_transcripts.contains_key(mid.as_str()) {
                    self.notice_banner = Some("Transcript already loaded.".to_string());
                } else {
                    let _ = self.cmd_tx.try_send(WaCommand::TranscribeVoiceNote {
                        message_id: mid,
                        path,
                        whisper_cli: self.settings.whisper_cli_path.clone(),
                    });
                    self.notice_banner = Some("Transcribing voice note offline...".to_string());
                }
            }
            UiMsg::ToggleAwayMessage => {
                self.settings.away_message_enabled = !self.settings.away_message_enabled;
                let _ = self.store.save_setting(
                    "away_message_enabled",
                    if self.settings.away_message_enabled { "1" } else { "0" },
                );
                self.auto_replied_chats.clear();
            }
            UiMsg::AwayMessageTextChanged(v) => {
                self.settings.away_message_text = v;
            }
            UiMsg::ToggleGreetingMessage => {
                self.settings.greeting_message_enabled = !self.settings.greeting_message_enabled;
                let _ = self.store.save_setting(
                    "greeting_message_enabled",
                    if self.settings.greeting_message_enabled { "1" } else { "0" },
                );
                self.auto_replied_chats.clear();
            }
            UiMsg::GreetingMessageTextChanged(v) => {
                self.settings.greeting_message_text = v;
            }
            UiMsg::SaveBusinessAutomation => {
                let _ = self.store.save_setting("away_message_text", &self.settings.away_message_text);
                let _ = self.store.save_setting("greeting_message_text", &self.settings.greeting_message_text);
                self.notice_banner = Some("Business automation messages saved.".to_string());
            }
            UiMsg::ToggleBizScheduleDay(idx) => {
                if idx < 7 {
                    self.biz_schedule_days[idx] = !self.biz_schedule_days[idx];
                }
            }
            UiMsg::BizScheduleOpenChanged(v) => self.biz_schedule_open_draft = v,
            UiMsg::BizScheduleCloseChanged(v) => self.biz_schedule_close_draft = v,
            UiMsg::ToggleBizSchedule24h => self.biz_schedule_24h = !self.biz_schedule_24h,
            UiMsg::BizScheduleNoteChanged(v) => self.biz_schedule_note_draft = v,
            UiMsg::SubmitBusinessSchedule => {
                let parse_hhmm = |s: &str, fallback: u32| -> u32 {
                    let parts: Vec<&str> = s.trim().split(':').collect();
                    if parts.len() == 2
                        && let (Ok(h), Ok(m)) = (parts[0].parse::<u32>(), parts[1].parse::<u32>())
                    {
                        return (h.min(23) * 60 + m.min(59)).min(1439);
                    }
                    fallback
                };
                let open_mins = parse_hhmm(&self.biz_schedule_open_draft, 540);
                let close_mins = parse_hhmm(&self.biz_schedule_close_draft, 1080);
                let _ = self.cmd_tx.try_send(WaCommand::UpdateBusinessSchedule {
                    days_enabled: self.biz_schedule_days,
                    open_mins,
                    close_mins,
                    open_24h: self.biz_schedule_24h,
                    note: (!self.biz_schedule_note_draft.trim().is_empty())
                        .then(|| self.biz_schedule_note_draft.trim().to_string()),
                });
            }
            UiMsg::BizProdNameChanged(v) => self.biz_prod_name_draft = v,
            UiMsg::BizProdPriceChanged(v) => self.biz_prod_price_draft = v,
            UiMsg::BizProdCurrencyChanged(v) => self.biz_prod_currency_draft = v,
            UiMsg::BizProdDescChanged(v) => self.biz_prod_desc_draft = v,
            UiMsg::BizProdUrlChanged(v) => self.biz_prod_url_draft = v,
            UiMsg::SubmitCatalogProduct => {
                let name = self.biz_prod_name_draft.trim().to_string();
                if !name.is_empty() {
                    let _ = self.cmd_tx.try_send(WaCommand::UpsertBusinessCatalogProduct {
                        id: None,
                        name,
                        description: self.biz_prod_desc_draft.trim().to_string(),
                        price_text: self.biz_prod_price_draft.trim().to_string(),
                        currency: self.biz_prod_currency_draft.trim().to_string(),
                        url: self.biz_prod_url_draft.trim().to_string(),
                    });
                    self.biz_prod_name_draft.clear();
                    self.biz_prod_price_draft.clear();
                    self.biz_prod_desc_draft.clear();
                    self.biz_prod_url_draft.clear();
                }
            }
            UiMsg::DeleteCatalogProduct(product_id) => {
                let _ = self.cmd_tx.try_send(WaCommand::DeleteBusinessCatalogProduct { product_id });
            }
            UiMsg::WhisperCliDraftChanged(v) => {
                self.whisper_cli_draft = v.clone();
                self.settings.whisper_cli_path = v;
            }
            UiMsg::SaveWhisperCliPath => {
                self.settings.whisper_cli_path = self.settings.whisper_cli_path.trim().to_string();
                self.whisper_cli_draft = self.settings.whisper_cli_path.clone();
                let _ = self
                    .store
                    .save_setting("whisper_cli_path", &self.settings.whisper_cli_path);
                self.notice_banner = Some("Offline STT binary path saved.".to_string());
            }
            UiMsg::ToggleExpandMessage(mid) => {
                if !self.expanded_messages.remove(&mid) {
                    self.expanded_messages.insert(mid);
                }
            }
            UiMsg::ToggleActiveVideoPlay => {
                if let Some(vp) = self.active_video_player.as_mut() {
                    vp.toggle_play();
                }
            }
            UiMsg::OpenSenderContactInfo(raw_sender) => {
                let user = formatting::strip_jid_user(&raw_sender).to_string();
                if !user.is_empty() && user != "You" {
                    let target_jid_str = if let Some((pn, _)) = self.contact_directory.get(&user) {
                        if !pn.is_empty() {
                            format!("{pn}@s.whatsapp.net")
                        } else if raw_sender.contains('@') {
                            raw_sender.clone()
                        } else {
                            format!("{user}@s.whatsapp.net")
                        }
                    } else if raw_sender.contains('@') {
                        raw_sender.clone()
                    } else {
                        format!("{user}@s.whatsapp.net")
                    };
                    let target_jid = Jid::new(target_jid_str.clone());
                    let display = self.resolve_display_name(&raw_sender, &target_jid_str);
                    let _ = self.store.upsert_history_chat(
                        &target_jid,
                        &display,
                        0,
                        "",
                        0,
                        false,
                        false,
                        0,
                    );
                    self.chats = self.store.list_chats().unwrap_or_default();
                    self.active_tab = SidebarTab::Chats;
                    let task = self.update(UiMsg::SelectChat(target_jid));
                    self.right_drawer = RightDrawerMode::ContactInfo;
                    let _ = self
                        .cmd_tx
                        .try_send(WaCommand::FetchAvatar { jid: target_jid_str.clone() });
                    let _ = self
                        .cmd_tx
                        .try_send(WaCommand::FetchUserInfo { jids: vec![target_jid_str] });
                    return task;
                }
            }
            UiMsg::RequestMediaReupload(mid) => {
                if let Some(m) = self.messages.iter().find(|m| m.id == mid) {
                    let _ = self.cmd_tx.try_send(WaCommand::RequestMediaReupload {
                        chat_jid: m.chat_jid.clone(),
                        message_id: mid,
                        from_me: matches!(m.direction, MessageDirection::Outgoing),
                    });
                    self.notice_banner = Some("Requested media re-upload from sender/phone...".to_string());
                }
            }
            UiMsg::SetLinkPlatformMode(mode) => {
                self.settings.link_platform_mode = mode;
                let _ = self.store.save_setting("link_platform_mode", mode.as_str());
                let _ = self.cmd_tx.try_send(WaCommand::SetLinkPlatformMode(mode));
                if self.status != LinkStatus::Connected {
                    // Immediately respawn the unpaired WhatsApp worker so the displayed QR code
                    // carries the newly chosen Tablet / iPad / Desktop DeviceProps right away.
                    let _ = self.cmd_tx.try_send(WaCommand::Shutdown);
                    let paths = self
                        .account_registry
                        .paths_for(&self.root_data_dir, &self.account_registry.active_id);
                    let poll_secrets = self.store.load_poll_secrets();
                    let new_handle = crate::wa_bridge::spawn_whatsapp_worker(
                        paths.session_db,
                        self.media_dir.clone(),
                        self.settings.auto_download_config(),
                        poll_secrets,
                        mode,
                    );
                    let _ = new_handle.cmd_tx.try_send(WaCommand::UpdateAudioDevices {
                        input: self.settings.audio_input_device.clone(),
                        output: self.settings.audio_output_device.clone(),
                    });
                    self.cmd_tx = new_handle.cmd_tx;
                    self.event_rx = new_handle.event_rx;
                    self.wa_worker_gen = self.wa_worker_gen.wrapping_add(1);
                    self.qr_data = None;
                    self.pair_code = None;
                    self.status = LinkStatus::Connecting;
                    self.notice_banner = Some(format!(
                        "Regenerating QR code as {}... scan the fresh QR on your phone.",
                        mode.label()
                    ));
                } else {
                    self.notice_banner = Some(format!(
                        "Link platform set to {}. Log out and scan a fresh QR to re-link as {}.",
                        mode.label(),
                        mode.label()
                    ));
                }
            }
            UiMsg::PrivacyDisallowDraftChanged(v) => self.privacy_disallow_draft = v,
            UiMsg::UpdatePrivacyDisallowed(add) => {
                let raw = std::mem::take(&mut self.privacy_disallow_draft).trim().to_string();
                if !raw.is_empty() {
                    let jid = if raw.contains('@') {
                        raw
                    } else {
                        let digits: String = raw.chars().filter(|c| c.is_ascii_digit()).collect();
                        format!("{digits}@s.whatsapp.net")
                    };
                    let (add_jids, remove_jids) = if add {
                        (vec![jid], Vec::new())
                    } else {
                        (Vec::new(), vec![jid])
                    };
                    let _ = self.cmd_tx.try_send(WaCommand::UpdatePrivacyDisallowedList {
                        field: PrivacySettingField::LastSeen,
                        add_jids,
                        remove_jids,
                    });
                }
            }
            UiMsg::RemoveOwnProfilePicture => {
                self.avatars.remove("me");
                let _ = self.cmd_tx.try_send(WaCommand::RemoveOwnProfilePicture);
            }
            UiMsg::SetTimedAbout(expiry_secs) => {
                let text_val = self.profile_about_draft.trim().to_string();
                let _ = self.cmd_tx.try_send(WaCommand::SetTimedAbout {
                    text: text_val,
                    emoji: None,
                    expiry_secs,
                });
            }
            UiMsg::PreviewGroupInvite => {
                let raw = self.join_group_invite_draft.trim();
                if !raw.is_empty() {
                    let code = raw.rsplit('/').next().unwrap_or(raw).trim().to_string();
                    let _ = self.cmd_tx.try_send(WaCommand::PreviewGroupInvite { code });
                }
            }
            UiMsg::FetchCommunitySubgroups(community_jid) => {
                let _ = self.cmd_tx.try_send(WaCommand::FetchCommunitySubgroups { community_jid });
            }
            UiMsg::JoinCommunitySubgroup(community_jid, subgroup_jid) => {
                let _ = self.cmd_tx.try_send(WaCommand::JoinCommunitySubgroup {
                    community_jid,
                    subgroup_jid,
                });
            }
            UiMsg::PickChannelPicture(jid) => {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("Images", &["png", "jpg", "jpeg", "webp"])
                    .pick_file()
                {
                    if let Ok(img) = ::image::open(&path) {
                        if let Ok(jpeg) = media_cache::encode_jpeg_with_quality(&img, 640, 82) {
                            let _ = self.cmd_tx.try_send(WaCommand::SetChannelPicture { jid, jpeg });
                        }
                    }
                }
            }
            UiMsg::RemoveChannelPicture(jid) => {
                let _ = self.cmd_tx.try_send(WaCommand::RemoveChannelPicture { jid });
            }
            UiMsg::PickChannelImage(jid) => {
                if let Some(path) = rfd::FileDialog::new()
                    .add_filter("Images", &["png", "jpg", "jpeg", "webp"])
                    .pick_file()
                {
                    let cap = std::mem::take(&mut self.channel_post_draft);
                    let _ = self.cmd_tx.try_send(WaCommand::PostChannelImage {
                        jid,
                        path,
                        caption: (!cap.trim().is_empty()).then_some(cap),
                    });
                }
            }
            UiMsg::EditChannelPost(jid, message_id) => {
                let new_text = std::mem::take(&mut self.channel_post_draft).trim().to_string();
                if new_text.is_empty() {
                    self.notice_banner = Some("Type replacement text in the channel composer first, then click Edit.".to_string());
                } else {
                    let _ = self.cmd_tx.try_send(WaCommand::EditChannelPost {
                        jid,
                        message_id,
                        new_text,
                    });
                }
            }
            UiMsg::ChangeChannelOwner(jid) => {
                let raw = std::mem::take(&mut self.channel_admin_invite_draft).trim().to_string();
                if !raw.is_empty() {
                    let user_jid = if raw.contains('@') {
                        raw
                    } else {
                        let digits: String = raw.chars().filter(|c| c.is_ascii_digit()).collect();
                        format!("{digits}@s.whatsapp.net")
                    };
                    let _ = self.cmd_tx.try_send(WaCommand::ChangeChannelOwner { jid, user_jid });
                } else {
                    self.notice_banner = Some("Enter target admin JID/phone in the Invite Admin box first.".to_string());
                }
            }
            UiMsg::DemoteChannelAdmin(jid) => {
                let raw = std::mem::take(&mut self.channel_admin_invite_draft).trim().to_string();
                if !raw.is_empty() {
                    let user_jid = if raw.contains('@') {
                        raw
                    } else {
                        let digits: String = raw.chars().filter(|c| c.is_ascii_digit()).collect();
                        format!("{digits}@s.whatsapp.net")
                    };
                    let _ = self.cmd_tx.try_send(WaCommand::DemoteChannelAdmin { jid, user_jid });
                } else {
                    self.notice_banner = Some("Enter target admin JID/phone in the Invite Admin box first.".to_string());
                }
            }
            UiMsg::BizCoverIdDraftChanged(v) => self.biz_cover_id_draft = v,
            UiMsg::RemoveBusinessCoverPhoto => {
                let id = std::mem::take(&mut self.biz_cover_id_draft).trim().to_string();
                if !id.is_empty() {
                    let _ = self.cmd_tx.try_send(WaCommand::RemoveBusinessCoverPhoto { id });
                }
            }
            UiMsg::DeleteCustomList(id) => {
                let _ = self.store.delete_custom_list(&id);
                if self.active_custom_list.as_deref() == Some(id.as_str()) {
                    self.active_custom_list = None;
                }
                self.custom_lists = self.store.list_custom_lists();
                let _ = self.cmd_tx.try_send(WaCommand::DeleteLabel { id });
            }
            UiMsg::ReorderCustomLists => {
                if self.custom_lists.len() > 1 {
                    self.custom_lists.rotate_left(1);
                    let ids: Vec<i32> = self
                        .custom_lists
                        .iter()
                        .filter_map(|l| l.id.parse::<i32>().ok())
                        .collect();
                    let _ = self.cmd_tx.try_send(WaCommand::ReorderLabels(ids));
                    self.notice_banner = Some("Rotated custom list order (synced).".to_string());
                }
            }
            UiMsg::DownloadChannelMedia(channel_jid, server_id, kind) => {
                self.notice_banner = Some("Downloading channel media...".to_string());
                let _ = self.cmd_tx.try_send(WaCommand::DownloadChannelMedia {
                    channel_jid,
                    server_id,
                    kind,
                });
            }
            UiMsg::CompleteDeferredBoot => {
                self.quick_replies = self.store.list_quick_replies();
                self.call_logs = self.store.list_call_logs();
                self.status_updates = self.store.list_status_updates();
                self.channels = self.store.list_channels();
                self.scheduled_messages = self.store.list_scheduled_messages();
                self.starred_messages = self.store.list_starred_messages().unwrap_or_default();
                self.pinned_by_chat = self.store.load_pinned_messages();
            }
            UiMsg::BackgroundBootLoaded {
                stickers,
                input_devs,
                output_devs,
                wp_bytes,
            } => {
                if self.local_stickers.is_empty() {
                    self.local_stickers = stickers;
                }
                if self.input_devices.is_empty() {
                    self.input_devices = input_devs;
                }
                if self.output_devices.is_empty() {
                    self.output_devices = output_devs;
                }
                if self.custom_wallpaper_handle.is_none() {
                    if let Some(bytes) = wp_bytes {
                        self.custom_wallpaper_handle = Some(image::Handle::from_bytes(bytes));
                    }
                }
            }
        }
        Task::none()
    }

    fn handle_wa_event(&mut self, ev: WaEvent) -> Task<UiMsg> {
        match ev {
            WaEvent::Connecting => self.status = LinkStatus::Connecting,
            WaEvent::QrCode { code, timeout_secs } => {
                self.qr_data = qr_code::Data::new(&code).ok();
                self.status = LinkStatus::WaitingForQr(timeout_secs);
            }
            WaEvent::PairCode { code, timeout_secs } => {
                self.pair_code = Some((code, timeout_secs));
            }
            WaEvent::Connected {
                account_kind,
                own_jid,
                push_name,
            } => {
                self.qr_data = None;
                self.pair_code = None;
                self.show_phone_pairing = false;
                self.pending_new_account_return_to = None;
                if let Some(biz) = account_kind.business_info() {
                    self.biz_desc_draft = biz.description.clone().unwrap_or_default();
                    self.biz_addr_draft = biz.address.clone().unwrap_or_default();
                    self.biz_email_draft = biz.email.clone().unwrap_or_default();
                    self.biz_web_draft = biz.websites.join(", ");
                }
                self.account_kind = account_kind;
                self.own_jid = own_jid;
                self.push_name = push_name.clone();
                self.profile_name_draft = push_name;
                self.status = LinkStatus::Connected;
                let phone_hint = self
                    .own_jid
                    .as_deref()
                    .map(formatting::format_jid_human)
                    .unwrap_or_default();
                self.account_registry.update_active_meta(
                    &self.root_data_dir,
                    &self.push_name,
                    &phone_hint,
                    self.account_kind.is_business(),
                );
                let _ = self.cmd_tx.try_send(WaCommand::FetchOwnUsername);
                if !self.account_kind.is_business()
                    && matches!(
                        self.active_settings_section,
                        SettingsSection::MetaOne | SettingsSection::BusinessTools
                    )
                {
                    self.active_settings_section = SettingsSection::General;
                }
                self.request_missing_avatars();
                // Proactively fetch metadata for the open group + top groups so all participant LIDs resolve immediately.
                let mut fetched_groups = 0usize;
                if let Some(sel) = &self.selected_jid {
                    if sel.as_str().ends_with("@g.us") {
                        let _ = self.cmd_tx.try_send(WaCommand::FetchGroupInfo {
                            jid: sel.as_str().to_string(),
                        });
                        fetched_groups += 1;
                    }
                }
                for c in &self.chats {
                    if fetched_groups >= 8 {
                        break;
                    }
                    if c.jid.as_str().ends_with("@g.us")
                        && !self.group_info_cache.contains_key(c.jid.as_str())
                    {
                        let _ = self.cmd_tx.try_send(WaCommand::FetchGroupInfo {
                            jid: c.jid.as_str().to_string(),
                        });
                        fetched_groups += 1;
                    }
                }
            }
            WaEvent::AvatarLoaded { jid, bytes } => {
                if self.avatars.len() < MAX_CACHED_AVATARS || jid == "me" {
                    let blurred_handle = media_cache::circular_blurred_avatar_rgba(&bytes, 48, 4.5)
                        .map(|(w, h, rgba)| image::Handle::from_rgba(w, h, rgba));
                    let handle = if let Some((w, h, rgba)) = media_cache::circular_avatar_rgba(&bytes, 96) {
                        image::Handle::from_rgba(w, h, rgba)
                    } else {
                        image::Handle::from_bytes(bytes)
                    };
                    let user = formatting::strip_jid_user(&jid).to_string();
                    if !user.is_empty() && jid != "me" {
                        if let Some(ref bh) = blurred_handle {
                            self.blurred_avatars.insert(user.clone(), bh.clone());
                        }
                        self.avatars.insert(user, handle.clone());
                    }
                    if let Some(bh) = blurred_handle {
                        self.blurred_avatars.insert(jid.clone(), bh);
                    }
                    self.avatars.insert(jid, handle);
                }
            }
            WaEvent::GifsLoaded(items) => {
                self.gifs_loading = false;
                self.gif_error = None;
                self.gif_results = items
                    .into_iter()
                    .map(|g: GifItem| CachedGif {
                        mp4_url: g.mp4_url,
                        preview_bytes: g.preview_bytes.clone(),
                        handle: image::Handle::from_bytes(g.preview_bytes),
                    })
                    .collect();
            }
            WaEvent::GifSearchError(err) => {
                self.gifs_loading = false;
                self.gif_error = Some(err);
            }
            WaEvent::LoggedOut => {
                let _ = self.store.clear_all();
                self.chats.clear();
                self.messages.clear();
                self.avatars.clear();
                self.avatar_requested.clear();
                self.media_handles.clear();
                self.media_lru.clear();
                self.pending_attachments.clear();
                self.active_pending_idx = 0;
                self.lightbox = None;
                self.sticker_preview = None;
                self.starred_messages.clear();
                self.pinned_by_chat.clear();
                self.selected_jid = None;
                self.own_jid = None;
                self.push_name.clear();
                self.account_kind = AccountKind::Unknown;
                self.active_tab = SidebarTab::Chats;
                self.right_drawer = RightDrawerMode::Closed;
                self.status = LinkStatus::LoggedOut;
            }
            WaEvent::MessageSentId {
                local_id,
                server_id,
                chat_jid,
            } => {
                let buffered = self.pending_receipts.remove(&server_id);
                let effective_status = buffered
                    .unwrap_or(MessageStatus::Sent)
                    .max(MessageStatus::Sent);
                let _ = self
                    .store
                    .replace_message_id_with_status(&local_id, &server_id, effective_status);
                if let Some(m) = self.messages.iter_mut().find(|m| m.id == local_id) {
                    m.id = server_id;
                    if effective_status > m.status {
                        m.status = effective_status;
                    }
                }
                if let Some(chat_row) = self.chats.iter_mut().find(|c| c.jid == chat_jid) {
                    if chat_row.last_from_me && effective_status > chat_row.last_status {
                        chat_row.last_status = effective_status;
                    }
                }
            }
            WaEvent::HistoryBatch(batch) => {
                let _ = self.store.run_in_transaction(|store| {
                    for chat in batch {
                        let _ = store.upsert_history_chat(
                            &chat.jid,
                            &chat.name,
                            chat.unread,
                            &chat.last_preview,
                            chat.last_ts,
                            chat.pinned,
                            chat.archived,
                            chat.muted_until,
                        );
                        for m in chat.messages {
                            let _ = store.insert_message(
                                &MessageRow {
                                    id: m.id,
                                    chat_jid: m.chat_jid,
                                    sender: m.sender,
                                    direction: m.direction,
                                    body: m.body,
                                    ts: m.ts,
                                    media: m.media,
                                    starred: false,
                                    status: MessageStatus::Delivered,
                                    reply_to: m.reply_to,
                                    reactions: Vec::new(),
                                    edited: false,
                                    deleted: false,
                                    forwarded: m.forwarded,
                                    rich: m.rich,
                                },
                                false,
                            );
                        }
                    }
                    Ok(())
                });
                let _ = self.store.prune_expired_statuses(now_unix_secs());
                self.store.shrink_memory();
                os_integration::trim_working_set();
                self.chats = self.store.list_chats().unwrap_or_default();
                if let Some(jid) = &self.selected_jid {
                    self.messages = self.store.load_messages(jid, MESSAGE_PAGE_SIZE).unwrap_or_default();
                    self.total_chat_messages = self.store.count_chat_messages(jid);
                    self.warm_media_handles_for_messages();
                }
                self.request_missing_avatars();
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
                // Never allow Channels (@newsletter) or Status broadcasts into the Chats sidebar.
                if chat_jid.as_str().ends_with("@newsletter")
                    || chat_jid.as_str() == "status@broadcast"
                {
                    return Task::none();
                }
                let is_open_chat = self.selected_jid.as_ref() == Some(&chat_jid);
                let is_incoming = matches!(direction, MessageDirection::Incoming);
                let row = MessageRow {
                    id: id.clone(),
                    chat_jid: chat_jid.clone(),
                    sender: sender.clone(),
                    direction,
                    body: body.clone(),
                    ts,
                    media,
                    starred: false,
                    status: MessageStatus::Delivered,
                    reply_to,
                    reactions: Vec::new(),
                    edited: false,
                    deleted: false,
                    forwarded,
                    rich,
                };
                let _ = self.store.insert_message(&row, !is_open_chat);
                self.chats = self.store.list_chats().unwrap_or_default();

                if is_incoming {
                    let is_group = chat_jid.as_str().ends_with("@g.us");
                    let muted = self
                        .chats
                        .iter()
                        .any(|c| c.jid == chat_jid && c.muted_until > 0);
                    let allow_notify = !muted
                        && ((is_group && self.settings.notify_groups)
                            || (!is_group && self.settings.notify_messages));
                    if allow_notify && !is_open_chat {
                        let resolved_sender_name = self.resolve_display_name(&sender, &sender);
                        let title = if is_group {
                            let grp_name = self
                                .chats
                                .iter()
                                .find(|c| c.jid == chat_jid)
                                .map(|c| self.resolve_display_name(&c.name, c.jid.as_str()))
                                .unwrap_or_else(|| self.resolve_display_name("", chat_jid.as_str()));
                            format!("{resolved_sender_name} · {grp_name}")
                        } else {
                            self.resolve_display_name(&sender, chat_jid.as_str())
                        };
                        let preview = if self.settings.notify_previews {
                            if body.is_empty() {
                                "New media message".to_string()
                            } else {
                                formatting::strip_mention_markers(&self.resolve_message_body(&body))
                            }
                        } else {
                            "New WhatsApp message".to_string()
                        };
                        os_integration::send_desktop_notification(title, preview);
                    }
                    if !muted && self.settings.incoming_sounds {
                        os_integration::play_sound_cue(true, &self.settings.audio_output_device);
                    }
                    // Live Business Away / Greeting auto-responder for 1:1 incoming DMs (once per chat per toggle).
                    if !is_group
                        && !self.auto_replied_chats.contains(chat_jid.as_str())
                        && (self.settings.away_message_enabled || self.settings.greeting_message_enabled)
                    {
                        let auto_text = if self.settings.away_message_enabled
                            && !self.settings.away_message_text.trim().is_empty()
                        {
                            Some(self.settings.away_message_text.trim().to_string())
                        } else if self.settings.greeting_message_enabled
                            && !self.settings.greeting_message_text.trim().is_empty()
                        {
                            Some(self.settings.greeting_message_text.trim().to_string())
                        } else {
                            None
                        };
                        if let Some(reply_body) = auto_text {
                            self.auto_replied_chats.insert(chat_jid.as_str().to_string());
                            let ts_now = SystemTime::now()
                                .duration_since(UNIX_EPOCH)
                                .map(|d| d.as_secs())
                                .unwrap_or(0);
                            let local_id = MessageId::new(format!("auto_{ts_now}"));
                            let _ = self.cmd_tx.try_send(WaCommand::SendText {
                                local_id,
                                chat_jid: chat_jid.clone(),
                                text: reply_body,
                                reply_to: None,
                                forwarded: false,
                                mentioned_jids: Vec::new(),
                                ephemeral_secs: 0,
                                disable_link_preview: true,
                            });
                        }
                    }
                }
                self.sync_tray_badge();

                if is_open_chat {
                    if let Some(p) = row.media.as_ref().and_then(|a| a.preview_path()) {
                        let p_buf = p.to_path_buf();
                        self.ensure_media_loaded(&p_buf);
                    }
                    let is_grp = chat_jid.as_str().ends_with("@g.us");
                    if !self.settings.reduced_motion {
                        self.msg_entrance_anims.insert(row.id.clone(), 0.0);
                    }
                    self.messages.push(row);
                    self.total_chat_messages += 1;
                    if is_grp && is_incoming {
                        self.request_missing_sender_avatars();
                    }
                    if is_incoming {
                        if self.settings.read_receipts {
                            let _ = self.cmd_tx.try_send(WaCommand::MarkChatRead {
                                chat_jid,
                                message_ids: vec![id.as_str().to_string()],
                                read: true,
                            });
                        } else {
                            let _ = self.cmd_tx.try_send(WaCommand::MarkChatReadSelfOnly {
                                chat_jid,
                                message_ids: vec![id.as_str().to_string()],
                            });
                        }
                    }
                    return self.snap_timeline_bottom();
                }
                self.request_missing_avatars();
            }
            WaEvent::ReactionReceived {
                chat_jid,
                target_id,
                sender_jid,
                emoji,
            } => {
                if let Ok(updated) = self.store.upsert_reaction(&target_id, &sender_jid, &emoji) {
                    if self.selected_jid.as_ref() == Some(&chat_jid) {
                        if let Some(m) = self.messages.iter_mut().find(|m| m.id == target_id) {
                            m.reactions = updated;
                            if !emoji.is_empty() && !self.settings.reduced_motion {
                                self.reaction_anims.insert(target_id.clone(), (emoji.clone(), 0.0));
                            }
                        }
                    }
                }
                if self.settings.notify_reactions && !emoji.is_empty() {
                    os_integration::send_desktop_notification(
                        self.resolve_display_name(&sender_jid, &sender_jid),
                        format!("Reacted {emoji} to a message"),
                    );
                }
            }
            WaEvent::MessageEdited {
                chat_jid,
                target_id,
                new_body,
            } => {
                let _ = self.store.apply_message_edit(&target_id, &new_body);
                if self.selected_jid.as_ref() == Some(&chat_jid) {
                    if let Some(m) = self.messages.iter_mut().find(|m| m.id == target_id) {
                        m.body = new_body;
                        m.edited = true;
                    }
                }
            }
            WaEvent::MessageRevoked {
                chat_jid,
                target_id,
            } => {
                let _ = self.store.mark_message_deleted(&target_id);
                if self.selected_jid.as_ref() == Some(&chat_jid) {
                    if let Some(m) = self.messages.iter_mut().find(|m| m.id == target_id) {
                        m.deleted = true;
                        m.body.clear();
                        m.media = None;
                    }
                }
            }
            WaEvent::ReceiptUpdate {
                chat_jid,
                message_ids,
                status,
                participant_jid,
                ts,
            } => {
                for mid in &message_ids {
                    let _ = self.store.update_message_status(mid, status);
                    if chat_jid.as_str() == "status@broadcast" && !participant_jid.is_empty() {
                        let is_own_st = self
                            .status_updates
                            .iter()
                            .find(|s| s.id == mid.as_str())
                            .is_some_and(|s| self.is_own_jid(&s.sender_jid));
                        if is_own_st && !self.is_own_jid(&participant_jid) {
                            let _ = self.store.record_status_viewer(mid.as_str(), &participant_jid, ts);
                        }
                    }
                    if !participant_jid.is_empty() {
                        let _ = self.store.upsert_message_receipt(
                            mid.as_str(),
                            &participant_jid,
                            status,
                            ts,
                        );
                    }
                    let mut matched_live = false;
                    for m in &mut self.messages {
                        if &m.id == mid {
                            if status > m.status {
                                if matches!(status, MessageStatus::Read | MessageStatus::Played)
                                    && !matches!(m.status, MessageStatus::Read | MessageStatus::Played)
                                    && !self.settings.reduced_motion
                                {
                                    self.tick_read_anims.insert(mid.clone(), 0.0);
                                }
                                m.status = status;
                            }
                            matched_live = true;
                        }
                    }
                    if !matched_live {
                        if self.pending_receipts.len() >= 256 {
                            self.pending_receipts.clear();
                        }
                        let entry = self.pending_receipts.entry(mid.clone()).or_insert(status);
                        if status > *entry {
                            *entry = status;
                        }
                    }
                }
                if let Some(chat_row) = self.chats.iter_mut().find(|c| c.jid == chat_jid) {
                    if chat_row.last_from_me && status > chat_row.last_status {
                        chat_row.last_status = status;
                    }
                }
            }
            WaEvent::PresenceChanged {
                jid,
                online,
                last_seen,
            } => {
                if jid.ends_with("@g.us") {
                    return Task::none();
                }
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
                let resolved_name = self.resolve_display_name(&sender, &sender);
                let sender_user = formatting::strip_jid_user(&sender).to_string();
                if sender.ends_with("@lid")
                    && resolved_name.chars().all(|c| c.is_ascii_digit())
                    && self.lid_requested.insert(sender_user.clone())
                {
                    let _ = self.cmd_tx.try_send(WaCommand::ResolveLid { jid: sender.clone() });
                }
                // Proactively fetch the typing sender's profile picture so group typing bubbles show their real avatar.
                if activity != ChatActivityKind::Idle
                    && !sender.is_empty()
                    && self.lookup_avatar(&sender).is_none()
                    && self.avatars.len() < MAX_CACHED_AVATARS
                    && self.avatar_requested.insert(sender.clone())
                {
                    let _ = self.cmd_tx.try_send(WaCommand::FetchAvatar { jid: sender.clone() });
                }
                let now = now_unix_secs();
                let entry = self.presence_by_jid.entry(chat_jid).or_default();
                entry.activity = activity;
                if activity == ChatActivityKind::Idle {
                    entry.typing_senders.retain(|(j, n, _)| j != &sender && n != &resolved_name);
                    if entry.typing_senders.is_empty() {
                        entry.activity_sender = None;
                        entry.activity_updated_at = None;
                    } else {
                        entry.activity = ChatActivityKind::Typing;
                        entry.activity_sender = Some(entry.typing_senders[0].1.clone());
                    }
                } else {
                    entry.typing_senders.retain(|(j, n, ts)| {
                        j != &sender && n != &resolved_name && now.saturating_sub(*ts) < TYPING_EXPIRY_SECS
                    });
                    entry.typing_senders.push((sender, resolved_name.clone(), now));
                    entry.activity_sender = Some(resolved_name);
                    entry.activity_updated_at = Some(now);
                }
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
                if let Some(p) = pinned {
                    let _ = self.store.set_chat_pinned(&chat_jid, p);
                }
                if let Some(a) = archived {
                    let _ = self.store.set_chat_archived(&chat_jid, a);
                }
                if let Some(m) = muted_until {
                    let _ = self.store.set_chat_muted_until(&chat_jid, m);
                }
                if let Some(read) = mark_read {
                    let _ = self.store.set_chat_unread(&chat_jid, if read { 0 } else { 1 });
                }
                if cleared {
                    let _ = self.store.clear_chat_messages(&chat_jid);
                    if self.selected_jid.as_ref() == Some(&chat_jid) {
                        self.messages.clear();
                    }
                }
                if deleted {
                    let _ = self.store.delete_chat(&chat_jid);
                    if self.selected_jid.as_ref() == Some(&chat_jid) {
                        self.selected_jid = None;
                        self.messages.clear();
                    }
                }
                self.chats = self.store.list_chats().unwrap_or_default();
            }
            WaEvent::StarSynced {
                message_id,
                starred,
            } => {
                let _ = self.store.set_message_starred(&message_id, starred);
                if let Some(m) = self.messages.iter_mut().find(|m| m.id == message_id) {
                    m.starred = starred;
                }
                self.starred_messages = self.store.list_starred_messages().unwrap_or_default();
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
                    let _ = self.store.save_setting("profile_photo_visibility", v.as_str());
                }
                if let Some(v) = about {
                    self.settings.about_visibility = v;
                    let _ = self.store.save_setting("about_visibility", v.as_str());
                }
                if let Some(rr) = read_receipts {
                    self.settings.read_receipts = rr;
                    let _ = self.store.save_setting("read_receipts", if rr { "1" } else { "0" });
                }
                if let Some(v) = online_everyone {
                    self.settings.online_visibility_everyone = v;
                    let _ = self.store.save_setting("online_visibility_everyone", if v { "1" } else { "0" });
                }
                if let Some(v) = group_add {
                    self.settings.group_add_visibility = v;
                    let _ = self.store.save_setting("group_add_visibility", v.as_str());
                }
                if let Some(v) = call_add_known_only {
                    self.settings.call_add_known_only = v;
                    let _ = self.store.save_setting("call_add_known_only", if v { "1" } else { "0" });
                }
                if let Some(v) = messages_contacts_only {
                    self.settings.messages_contacts_only = v;
                    let _ = self.store.save_setting("messages_contacts_only", if v { "1" } else { "0" });
                }
                if let Some(v) = defense_mode {
                    self.settings.defense_mode_enabled = v;
                    let _ = self.store.save_setting("defense_mode_enabled", if v { "1" } else { "0" });
                }
            }
            WaEvent::LabelsLoaded {
                labels,
                memberships,
            } => {
                for l in &labels {
                    let _ = self.store.upsert_label(l);
                }
                for (cj, lid) in &memberships {
                    let _ = self.store.set_chat_label(cj, lid, true);
                }
                self.labels = self.store.list_labels();
                self.chat_labels = self.store.list_chat_labels();
            }
            WaEvent::LabelUpdated { label, deleted } => {
                if deleted {
                    let _ = self.store.delete_label(&label.id);
                } else {
                    let _ = self.store.upsert_label(&label);
                }
                self.labels = self.store.list_labels();
            }
            WaEvent::ChatLabelUpdated {
                chat_jid,
                label_id,
                attached,
            } => {
                let _ = self.store.set_chat_label(&chat_jid, &label_id, attached);
                self.chat_labels = self.store.list_chat_labels();
            }
            WaEvent::QuickReplySynced {
                id,
                shortcut,
                message,
                deleted,
            } => {
                if deleted {
                    let _ = self.store.delete_quick_reply(&shortcut);
                } else if !shortcut.is_empty() {
                    let _ = self.store.upsert_quick_reply(&id, &shortcut, &message);
                }
                self.quick_replies = self.store.list_quick_replies();
            }
            WaEvent::CatalogLoaded(prods) => {
                for p in &prods {
                    if let Some(path) = &p.image_path {
                        self.ensure_media_loaded(path);
                    }
                }
                self.catalog = prods;
            }
            WaEvent::GroupInfoLoaded(info) => {
                for p in &info.participants {
                    if !p.lid_user.is_empty() && !p.phone_digits.is_empty() {
                        let _ = self
                            .store
                            .upsert_contact_alias(&p.lid_user, &p.phone_digits, "");
                        let entry = self
                            .contact_directory
                            .entry(p.lid_user.clone())
                            .or_insert_with(|| (String::new(), String::new()));
                        entry.0 = p.phone_digits.clone();
                    }
                }
                if info.i_am_participant {
                    self.removed_groups.remove(&info.jid);
                } else {
                    self.removed_groups.insert(info.jid.clone());
                }
                self.group_info_cache.insert(info.jid.clone(), info);
                self.request_missing_sender_avatars();
            }
            WaEvent::ChannelsLoaded(list) => {
                self.channels_loading = false;
                self.channels_error = None;
                let _ = self.store.upsert_channels(&list);
                self.channels = self.store.list_channels();
            }
            WaEvent::ChannelsError(err) => {
                self.channels_loading = false;
                self.channels_error = Some(if self.channels.is_empty() {
                    format!("{err} (WhatsApp may have rotated the MEX Channels query ID; update whatsapp-rust or paste a channel invite link above)")
                } else {
                    format!("Showing cached channels ({err})")
                });
            }
            WaEvent::ChannelPostsLoaded {
                jid,
                posts,
                subscribers,
                is_admin,
            } => {
                self.channel_posts_loading = false;
                self.channel_posts_error = None;
                if let Some(ch) = self.channels.iter_mut().find(|c| c.jid == jid) {
                    if let Some(cnt) = subscribers {
                        ch.subscribers = cnt;
                    }
                    if let Some(adm) = is_admin {
                        ch.is_admin = adm;
                    }
                    let updated = ch.clone();
                    let _ = self.store.upsert_channels(&[updated]);
                }
                for p in &posts {
                    if let Some(tp) = &p.thumb_path {
                        self.ensure_media_loaded(tp);
                    }
                    if let Some(lp) = &p.local_path {
                        self.ensure_media_loaded(lp);
                    }
                }
                self.channel_posts.insert(jid, posts);
            }
            WaEvent::ChannelMediaDownloaded {
                channel_jid,
                server_id,
                local_path,
            } => {
                self.ensure_media_loaded(&local_path);
                let mut downloaded_kind = None;
                if let Some(posts) = self.channel_posts.get_mut(&channel_jid) {
                    if let Some(p) = posts.iter_mut().find(|p| p.server_id == server_id) {
                        p.local_path = Some(local_path.clone());
                        downloaded_kind = p.media_kind;
                    }
                }
                if downloaded_kind == Some(MediaKind::Video) {
                    let vid_id = format!("ch_{}_{}", channel_jid, server_id);
                    if let Ok(vp) = InlineVideoPlayer::open(vid_id, local_path, false, 960) {
                        self.active_video_player = Some(vp);
                    }
                }
            }
            WaEvent::ChannelPostsError { jid, error } => {
                if self.selected_channel_jid.as_deref() == Some(jid.as_str()) {
                    self.channel_posts_loading = false;
                    self.channel_posts_error = Some(error);
                }
            }
            WaEvent::CommunitiesLoaded(list) => {
                self.communities_loading = false;
                self.communities_error = None;
                self.communities = list;
            }
            WaEvent::CommunitiesError(err) => {
                self.communities_loading = false;
                self.communities_error = Some(err);
            }
            WaEvent::PhoneCheckResult {
                phone,
                registered,
                jid,
            } => {
                self.phone_check_status = Some((phone, registered, jid));
            }
            WaEvent::BlocklistLoaded(list) => self.blocklist = list,
            WaEvent::CallLogged(entry) => {
                let _ = self.store.upsert_call_log(&entry);
                self.call_logs = self.store.list_call_logs();
                // Also record a WhatsApp Web-style clickable Call Bubble inside the peer's chat timeline.
                let peer_user = formatting::strip_jid_user(&entry.peer_jid);
                let target_chat_jid = self
                    .chats
                    .iter()
                    .find(|c| {
                        c.jid.as_str() == entry.peer_jid
                            || formatting::strip_jid_user(c.jid.as_str()) == peer_user
                            || self
                                .contact_directory
                                .get(peer_user)
                                .is_some_and(|(pn, _)| !pn.is_empty() && formatting::strip_jid_user(c.jid.as_str()) == pn)
                    })
                    .map(|c| c.jid.clone())
                    .unwrap_or_else(|| Jid::new(entry.peer_jid.clone()));
                let call_msg = MessageRow {
                    id: MessageId::new(format!("call-{}", entry.call_id)),
                    chat_jid: target_chat_jid.clone(),
                    sender: if entry.from_me {
                        "You".to_string()
                    } else {
                        entry.peer_jid.clone()
                    },
                    direction: if entry.from_me {
                        MessageDirection::Outgoing
                    } else {
                        MessageDirection::Incoming
                    },
                    body: String::new(),
                    ts: entry.ts,
                    media: None,
                    starred: false,
                    status: MessageStatus::Delivered,
                    reply_to: None,
                    reactions: Vec::new(),
                    edited: false,
                    deleted: false,
                    forwarded: false,
                    rich: RichMessagePayload {
                        call_bubble: Some(CallBubbleData {
                            is_video: entry.is_video,
                            missed: entry.missed,
                            outgoing: entry.from_me,
                            duration_secs: entry.duration_secs,
                            peer_jid: entry.peer_jid.clone(),
                            outcome: if !entry.outcome.is_empty() {
                                entry.outcome.clone()
                            } else if entry.missed {
                                "Unanswered".to_string()
                            } else {
                                String::new()
                            },
                        }),
                        ..Default::default()
                    },
                };
                let _ = self.store.insert_message(&call_msg, false);
                let _ = self.store.update_message_rich(&call_msg.id, &call_msg.rich);
                if self.selected_jid.as_ref() == Some(&target_chat_jid) {
                    if let Some(existing) = self.messages.iter_mut().find(|m| m.id == call_msg.id) {
                        *existing = call_msg;
                    } else {
                        self.messages.push(call_msg);
                        self.total_chat_messages += 1;
                    }
                }
                self.chats = self.store.list_chats().unwrap_or_default();
                self.request_missing_lids();
                if !entry.from_me && entry.missed && self.settings.notify_calls {
                    os_integration::send_desktop_notification(
                        format!(
                            "Missed {}",
                            if entry.is_video { "video call" } else { "voice call" }
                        ),
                        self.resolve_display_name(&entry.peer_name, &entry.peer_jid),
                    );
                }
            }
            WaEvent::StatusUpdateReceived(item) => {
                if let Some(p) = item.media.as_ref().and_then(|a| a.preview_path()) {
                    let p_buf = p.to_path_buf();
                    self.ensure_media_loaded(&p_buf);
                }
                let _ = self.store.insert_status_update(&item);
                self.status_updates = self.store.list_status_updates();
            }
            WaEvent::SecurityIdentityChanged { user_jid } => {
                if self.settings.security_notifications {
                    let msg = format!(
                        "Security code changed for {}.",
                        self.resolve_display_name(&user_jid, &user_jid)
                    );
                    self.notice_banner = Some(msg.clone());
                    os_integration::send_desktop_notification("WhatsApp Security".to_string(), msg);
                }
            }
            WaEvent::ProfileUpdated { push_name } => {
                if let Some(name) = push_name {
                    self.push_name = name.clone();
                    self.profile_name_draft = name;
                }
            }
            WaEvent::ContactsDiscovered(entries) => {
                for (key, pn, name) in entries {
                    let _ = self.store.upsert_contact_alias(&key, &pn, &name);
                    let clean_key = key
                        .split('@')
                        .next()
                        .unwrap_or(&key)
                        .split(':')
                        .next()
                        .unwrap_or(&key)
                        .trim()
                        .to_string();
                    let clean_pn: String = pn
                        .split('@')
                        .next()
                        .unwrap_or(&pn)
                        .chars()
                        .filter(|c| c.is_ascii_digit())
                        .collect();
                    let clean_name = name.trim().to_string();
                    if !clean_key.is_empty() {
                        let entry = self
                            .contact_directory
                            .entry(clean_key)
                            .or_insert_with(|| (String::new(), String::new()));
                        if !clean_pn.is_empty() {
                            entry.0 = clean_pn.clone();
                        }
                        if !clean_name.is_empty() {
                            entry.1 = clean_name.clone();
                        }
                    }
                    if !clean_pn.is_empty() && !clean_name.is_empty() {
                        let entry = self
                            .contact_directory
                            .entry(clean_pn.clone())
                            .or_insert_with(|| (clean_pn.clone(), String::new()));
                        entry.1 = clean_name;
                    }
                }
            }
            WaEvent::MediaDownloaded {
                id,
                chat_jid,
                local_path,
                thumb_path,
                width,
                height,
            } => {
                let _ = self.store.update_message_media(
                    &id,
                    &local_path,
                    thumb_path.as_deref(),
                    width,
                    height,
                );
                if self.selected_jid.as_ref() == Some(&chat_jid) {
                    for m in &mut self.messages {
                        if m.id == id {
                            if let Some(att) = &mut m.media {
                                att.local_path = Some(local_path.clone());
                                if let Some(tp) = &thumb_path {
                                    att.thumb_path = Some(tp.clone());
                                }
                                if width.is_some() {
                                    att.width = width;
                                }
                                if height.is_some() {
                                    att.height = height;
                                }
                            }
                            break;
                        }
                    }
                    if let Some(tp) = thumb_path.as_deref() {
                        self.ensure_media_loaded(tp);
                    }
                    self.ensure_media_loaded(local_path.as_path());
                    if self.pending_open_view_once.as_ref() == Some(&id) {
                        self.pending_open_view_once = None;
                        return self.update(UiMsg::OpenViewOnce(id));
                    }
                }
            }
            WaEvent::PollCreatedMeta { message_id, creator_jid, message_secret } => {
                if let Some(m) = self.messages.iter_mut().find(|m| m.id == message_id) {
                    if let Some(ref mut poll) = m.rich.poll {
                        poll.creator_jid = creator_jid;
                        poll.message_secret = message_secret;
                        let _ = self.store.update_message_rich(&message_id, &m.rich);
                    }
                }
            }
            WaEvent::EventCreatedMeta { message_id, creator_jid, message_secret } => {
                if let Some(m) = self.messages.iter_mut().find(|m| m.id == message_id) {
                    if let Some(ref mut ev) = m.rich.event {
                        ev.creator_jid = creator_jid;
                        ev.message_secret = message_secret;
                        let _ = self.store.update_message_rich(&message_id, &m.rich);
                    }
                }
            }
            WaEvent::CollectionsLoaded(cols) => {
                self.collections = cols;
            }
            WaEvent::OrderLoaded(ord) => {
                self.loaded_order = Some(ord);
            }
            WaEvent::GroupInviteLinkLoaded { jid, link } => {
                self.group_invite_links.insert(jid, link);
            }
            WaEvent::GroupJoinRequestsLoaded { jid, requests } => {
                self.group_join_requests.insert(jid, requests);
            }
            WaEvent::IncomingCallRinging(offer) => {
                if self.settings.notify_calls {
                    os_integration::send_desktop_notification(
                        "Incoming WhatsApp Call".to_string(),
                        self.resolve_display_name("", &offer.from_jid),
                    );
                }
                if self.settings.incoming_sounds {
                    os_integration::play_call_ring_cue(&self.settings.audio_output_device);
                }
                self.incoming_call = Some(offer);
            }
            WaEvent::IncomingCallDismissed { call_id, missed } => {
                if self
                    .incoming_call
                    .as_ref()
                    .is_some_and(|inc| call_id.is_empty() || inc.call_id == call_id)
                {
                    self.incoming_call = None;
                }
                if missed {
                    let target_msg_id = MessageId::new(format!("call-{call_id}"));
                    if let Some(m) = self.messages.iter_mut().find(|m| m.id == target_msg_id) {
                        if let Some(ref mut cb) = m.rich.call_bubble {
                            cb.missed = true;
                            cb.outcome = "Unanswered".to_string();
                            let _ = self.store.update_message_rich(&target_msg_id, &m.rich);
                        }
                    }
                }
            }
            WaEvent::ActiveCallUpdated(call_state) => {
                self.incoming_call = None;
                if call_state.is_none() {
                    self.remote_call_video = None;
                    self.local_call_video = None;
                    self.call_hud_minimized = false;
                    self.dragging_call_pip = false;
                    os_integration::trim_working_set();
                }
                self.active_call = call_state;
            }
            WaEvent::CallLinkCreated(url) => {
                self.created_call_link = Some(url.clone());
                self.notice_banner = Some(format!("Call link ready: {url}"));
            }
            WaEvent::ChatLockedSynced { chat_jid, locked } => {
                let _ = self.store.set_chat_locked(&chat_jid, locked);
                self.chats = self.store.list_chats().unwrap_or_default();
            }
            WaEvent::ChatThemeSynced { chat_jid, theme_id } => {
                let _ = self.store.set_chat_theme(&chat_jid, &theme_id);
                self.chats = self.store.list_chats().unwrap_or_default();
            }
            WaEvent::FavoritesSynced(jids) => {
                let _ = self.store.apply_favorites_sync(&jids);
                self.chats = self.store.list_chats().unwrap_or_default();
            }
            WaEvent::LinkPreviewsDisabledSynced(disabled) => {
                self.settings.disable_link_previews = disabled;
                let _ = self.store.save_setting("disable_link_previews", if disabled { "1" } else { "0" });
            }
            WaEvent::ScheduledPublished { id, chat_jid, body, send_at, reveal_key_id } => {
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
                if let Some(id) = self
                    .scheduled_messages
                    .iter()
                    .find(|s| s.reveal_key_id == reveal_key_id)
                    .map(|s| s.id.clone())
                {
                    let _ = self.store.delete_scheduled_message(&id);
                    self.scheduled_messages = self.store.list_scheduled_messages();
                }
            }
            WaEvent::UsernameLookupResult { query, found_jid, display_name } => {
                if let Some(jid) = found_jid {
                    self.notice_banner = Some(format!(
                        "Found {} ({})",
                        display_name.unwrap_or(query),
                        jid
                    ));
                } else {
                    self.notice_banner = Some(format!("No WhatsApp account found for @{query}."));
                }
            }
            WaEvent::OwnUsernameLoaded(u) => {
                self.own_username = u;
            }
            WaEvent::BotsLoaded(b) => {
                self.bots = b;
            }
            WaEvent::Notice(msg) => self.notice_banner = Some(msg),
            WaEvent::Error(err) => {
                self.notice_banner = Some(format!("Connection error: {err}"));
                self.status = LinkStatus::Error(err);
            }
            WaEvent::PollVoteReceived {
                chat_jid,
                poll_msg_id,
                voter_jid,
                selected_options,
                ts,
            } => {
                if let Ok(Some(updated_rich)) =
                    self.store.apply_poll_vote(&poll_msg_id, &voter_jid, &selected_options, ts)
                {
                    if self.selected_jid.as_ref() == Some(&chat_jid) {
                        for m in &mut self.messages {
                            if m.id == poll_msg_id {
                                m.rich = updated_rich.clone();
                            }
                        }
                    }
                }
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
                } else if !chat_jid.is_empty() {
                    let _ = self.store.upsert_contact_note(&ContactNote {
                        id,
                        chat_jid,
                        content,
                        updated_at: ts,
                    });
                }
            }
            WaEvent::MessageLabelSynced {
                chat_jid,
                message_id,
                label_id,
                attached,
            } => {
                let _ = self.store.toggle_message_label(&message_id, &label_id, attached);
                if self.selected_jid.as_ref().is_some_and(|j| j.as_str() == chat_jid) {
                    for m in &mut self.messages {
                        if m.id.as_str() == message_id {
                            if attached {
                                if !m.rich.label_ids.iter().any(|l| l == &label_id) {
                                    m.rich.label_ids.push(label_id.clone());
                                }
                            } else {
                                m.rich.label_ids.retain(|l| l != &label_id);
                            }
                        }
                    }
                }
            }
            WaEvent::SecurityCodeLoaded { jid, code } => {
                self.security_codes.insert(jid, code);
            }
            WaEvent::ChannelFollowersLoaded { jid, followers } => {
                let count = followers.len();
                self.channel_followers.insert(jid, followers);
                self.notice_banner = Some(format!("Channel followers loaded: {count}"));
            }
            WaEvent::ChannelAdminInfoLoaded { jid, summary } => {
                self.notice_banner = Some(format!("Channel admins: {summary}"));
                self.channel_admin_info.insert(jid, summary);
            }
            WaEvent::FavoriteStickerSynced { filehash, is_favorite } => {
                if is_favorite {
                    self.synced_fav_stickers.insert(filehash);
                } else {
                    self.synced_fav_stickers.remove(&filehash);
                }
            }
            WaEvent::CallLinkPreviewLoaded(prev) => {
                self.notice_banner = Some(format!(
                    "Call Link preview ({}): creator {}, waiting room {}",
                    if prev.is_video { "Video" } else { "Voice" },
                    formatting::format_jid_human(&prev.creator_jid),
                    if prev.waiting_room_enabled { "ON" } else { "OFF" }
                ));
            }
            WaEvent::GroupInvitePreviewLoaded(prev) => {
                self.notice_banner = Some(format!(
                    "Group invite preview: {} ({} members)",
                    prev.subject, prev.participant_count
                ));
            }
            WaEvent::CommunitySubgroupsLoaded { community_jid, subgroups } => {
                let count = subgroups.len();
                self.community_subgroups.insert(community_jid, subgroups);
                self.notice_banner = Some(format!("Loaded {count} community subgroup(s)."));
            }
            WaEvent::DirectoryChannelsLoaded(items) => {
                let count = items.len();
                self.directory_channels = items;
                self.notice_banner = Some(format!("Found {count} public channel(s)."));
            }
            WaEvent::ChannelInsightsLoaded { jid, summary } => {
                self.channel_insights.insert(jid, summary);
            }
            WaEvent::GroupReportedMessagesLoaded { jid, reports } => {
                let count = reports.len();
                self.group_reported_messages.insert(jid, reports);
                self.notice_banner = Some(format!("Loaded {count} reported message(s)."));
            }
            WaEvent::StickerPackLoaded { name, paths } => {
                let count = paths.len();
                self.local_stickers = load_saved_stickers(&self.stickers_dir);
                self.notice_banner = Some(format!("Loaded {count} sticker(s) from '{name}'."));
            }
            WaEvent::CallVideoFrame { width, height, rgba } => {
                self.remote_call_video = Some(image::Handle::from_rgba(width, height, rgba));
            }
            WaEvent::LocalCallVideoFrame { width, height, rgba } => {
                self.local_call_video = Some(image::Handle::from_rgba(width, height, rgba));
            }
            WaEvent::IncomingVideoUpgradeRequest => {
                self.notice_banner = Some("Peer requested to switch to video call.".to_string());
            }
            WaEvent::UsernameAvailabilityResult { username, available, detail } => {
                self.username_status = Some(if available {
                    format!("@{username} is available ({detail})")
                } else {
                    format!("@{username} unavailable ({detail})")
                });
            }
            WaEvent::BusinessCategoriesLoaded(cats) => {
                self.biz_categories = cats;
            }
            WaEvent::BusinessShortLinksLoaded(links) => {
                let count = links.len();
                self.biz_short_links = links;
                self.notice_banner = Some(format!("Loaded {count} business short link(s)."));
            }
            WaEvent::DynamicAiModesLoaded(modes) => {
                if !modes.is_empty() {
                    let names: Vec<String> = modes.iter().take(4).map(|m| m.title.clone()).collect();
                    self.notice_banner = Some(format!("AI modes available: {}", names.join(", ")));
                }
            }
            WaEvent::ChannelPostReceived { channel_jid, post } => {
                let posts = self.channel_posts.entry(channel_jid.clone()).or_default();
                if !posts.iter().any(|p| p.message_id == post.message_id) {
                    posts.insert(0, post);
                    if posts.len() > 60 {
                        posts.truncate(60);
                    }
                }
                if !self.channels.iter().any(|c| c.jid == channel_jid) {
                    let _ = self.cmd_tx.try_send(WaCommand::FetchChannels);
                }
            }
            WaEvent::BusinessComplianceLoaded(summary) => {
                let short: String = summary.chars().take(120).collect();
                self.notice_banner = Some(format!("Merchant compliance: {short}"));
            }
            WaEvent::BusinessAddressSuggestionsLoaded(suggestions) => {
                if !suggestions.is_empty() {
                    self.notice_banner = Some(format!(
                        "Address matches: {}",
                        suggestions.join(" · ")
                    ));
                }
            }
            WaEvent::GroupMembershipChanged {
                jid,
                is_participant,
                is_announcement,
            } => {
                if is_participant {
                    self.removed_groups.remove(&jid);
                } else {
                    self.removed_groups.insert(jid.clone());
                }
                if let Some(info) = self.group_info_cache.get_mut(&jid) {
                    info.i_am_participant = is_participant;
                    if let Some(ann) = is_announcement {
                        info.is_announcement = ann;
                    }
                }
            }
            WaEvent::MessageSendFailed { local_id, chat_jid } => {
                let _ = self.store.delete_message_local(&local_id);
                if self.selected_jid.as_ref() == Some(&chat_jid) {
                    self.messages.retain(|m| m.id != local_id);
                }
                self.chats = self.store.list_chats().unwrap_or_default();
                if self
                    .selected_jid
                    .as_ref()
                    .is_some_and(|j| j.as_str().ends_with("@g.us"))
                {
                    self.request_missing_sender_avatars();
                }
            }
            WaEvent::SavedContactsDiscovered(entries) => {
                for (key, pn, name) in entries {
                    let _ = self.store.upsert_saved_contact(&key, &pn, &name);
                    let clean_key = formatting::strip_jid_user(&key).trim().to_string();
                    let clean_pn: String = formatting::strip_jid_user(&pn)
                        .chars()
                        .filter(|c| c.is_ascii_digit())
                        .collect();
                    let clean_name = name.trim().to_string();
                    if !clean_key.is_empty() && !clean_pn.is_empty() {
                        let entry = self
                            .contact_directory
                            .entry(clean_key.clone())
                            .or_insert_with(|| (String::new(), String::new()));
                        entry.0 = clean_pn.clone();
                    }
                    if !clean_name.is_empty() && !clean_name.contains('·') && !clean_name.contains('•') {
                        if !clean_key.is_empty() {
                            self.saved_contacts.insert(clean_key, clean_name.clone());
                        }
                        if !clean_pn.is_empty() {
                            self.saved_contacts.insert(clean_pn, clean_name);
                        }
                    }
                }
                self.chats = self.store.list_chats().unwrap_or_default();
                if self
                    .selected_jid
                    .as_ref()
                    .is_some_and(|j| j.as_str().ends_with("@g.us"))
                {
                    self.request_missing_sender_avatars();
                }
            }
            WaEvent::UserInfoLoaded {
                jid,
                verified_name,
                status_text,
                is_business,
            } => {
                let mut parts = Vec::new();
                if let Some(vn) = verified_name {
                    parts.push(format!("Verified: {vn}"));
                }
                if is_business {
                    parts.push("Business account".to_string());
                }
                if let Some(st) = status_text.filter(|s| !s.trim().is_empty()) {
                    parts.push(format!("About: {st}"));
                }
                self.notice_banner = Some(if parts.is_empty() {
                    format!("Contact usync refreshed for {}", formatting::format_jid_human(&jid))
                } else {
                    parts.join(" · ")
                });
            }
            WaEvent::CommunityLinkedStatsLoaded {
                community_jid,
                subgroup_counts,
                total_unique_members,
            } => {
                if let Some(subs) = self.community_subgroups.get_mut(&community_jid) {
                    for (sj, cnt) in &subgroup_counts {
                        if let Some(item) = subs.iter_mut().find(|s| &s.jid == sj) {
                            item.participant_count = Some(*cnt);
                        }
                    }
                }
                self.notice_banner = Some(format!(
                    "Community synced: {} linked subgroups · {total_unique_members} members",
                    subgroup_counts.len()
                ));
            }
            WaEvent::ChannelMyAddOnsLoaded {
                channel_jid,
                my_reactions,
                my_votes_count,
            } => {
                if let Some(posts) = self.channel_posts.get_mut(&channel_jid) {
                    for (sid, code) in &my_reactions {
                        if let Some(p) = posts.iter_mut().find(|post| post.server_id == *sid) {
                            if let Some((_, cnt)) = p.reactions.iter_mut().find(|(e, _)| e == code) {
                                *cnt = (*cnt).max(1);
                            } else {
                                p.reactions.push((code.clone(), 1));
                            }
                        }
                    }
                }
                self.notice_banner = Some(format!(
                    "Channel add-ons synced: {} reactions · {my_votes_count} poll votes",
                    my_reactions.len()
                ));
            }
            WaEvent::VoiceTranscriptReady {
                message_id,
                transcript,
            } => {
                let ts_now = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|d| d.as_secs() as i64)
                    .unwrap_or(0);
                let _ = self
                    .store
                    .save_message_transcript(message_id.as_str(), &transcript, ts_now);
                self.voice_transcripts
                    .insert(message_id.as_str().to_string(), transcript);
                self.notice_banner = Some("Voice note transcribed offline.".to_string());
            }
            WaEvent::CatalogProductMutated {
                product,
                deleted_id,
            } => {
                if let Some(del) = deleted_id {
                    self.catalog.retain(|p| p.id != del);
                }
                if let Some(prod) = product {
                    if let Some(slot) = self.catalog.iter_mut().find(|p| p.id == prod.id) {
                        *slot = prod;
                    } else {
                        self.catalog.insert(0, prod);
                    }
                }
            }
        }
        Task::none()
    }

    fn close_popovers(&mut self) {
        self.show_chat_menu = false;
        self.show_header_menu = false;
        self.show_attach_menu = false;
        let picker_was_open = self.show_picker;
        self.show_picker = false;
        self.show_privacy_blur_menu = false;
        self.show_account_switcher = false;
        if picker_was_open {
            emoji_sprites::trim_to_core();
            os_integration::trim_working_set();
        }
        self.last_frame = Some(Instant::now());
    }

    fn sync_tray_badge(&mut self) {
        let total_unread: i64 = self
            .chats
            .iter()
            .filter(|c| !c.archived)
            .map(|c| c.unread)
            .sum();
        self.tray.update_unread(total_unread);
    }

    fn start_voice_note_playback(&mut self, mid: MessageId, path: PathBuf) {
        match audio_engine::decode_audio_file(&path) {
            Ok(decoded) => {
                match ActiveAudioPlayer::start(
                    mid.as_str().to_string(),
                    decoded,
                    self.audio_speed_x10,
                    &self.settings.audio_output_device,
                ) {
                    Ok(player) => {
                        self.active_audio_player = Some(player);
                        self.last_frame = Some(Instant::now());
                    }
                    Err(e) => {
                        self.notice_banner = Some(format!("Audio playback failed: {e}"));
                    }
                }
            }
            Err(e) => {
                self.notice_banner = Some(format!("Could not decode audio: {e}"));
            }
        }
    }

    fn reapply_pending_image_edits(&mut self) {
        let Some(cur) = self.pending_attachments.get_mut(self.active_pending_idx) else {
            return;
        };
        let Ok(edited_rgba) = image_editor::render_edited_rgba(&cur.src_path, &cur.edit_ops) else {
            return;
        };
        let dyn_img = ::image::DynamicImage::ImageRgba8(edited_rgba);
        let max_edge = if cur.hd { 4096 } else { 1600 };
        let jpeg_q = if cur.hd { 95 } else { 90 };
        let Ok(jpg) = media_cache::encode_jpeg_with_quality(&dyn_img, max_edge, jpeg_q) else {
            return;
        };
        let out_path = self
            .media_dir
            .join(format!("edited_{}.jpg", now_unix_nanos()));
        if std::fs::write(&out_path, &jpg).is_ok() {
            cur.attachment.local_path = Some(out_path);
            cur.attachment.width = Some(dyn_img.width());
            cur.attachment.height = Some(dyn_img.height());
            cur.attachment.file_size = jpg.len() as u64;
            cur.attachment.mime_type = Some("image/jpeg".to_string());
        }
        if let Ok(crisp_prev) = media_cache::encode_crisp_preview(&dyn_img) {
            cur.preview_handle = Some(image::Handle::from_bytes(crisp_prev));
        }
        cur.wa_jpeg_thumb = media_cache::encode_jpeg_thumbnail(&dyn_img, 120).ok();
    }

    fn switch_to_account(&mut self, account_id: &str) {
        self.switch_to_account_inner(account_id, false);
    }

    fn switch_to_account_inner(&mut self, account_id: &str, logout_previous: bool) {
        if !self
            .account_registry
            .accounts
            .iter()
            .any(|a| a.id == account_id)
        {
            return;
        }
        self.save_current_draft();
        self.active_audio_player = None;
        if let Some((rec, _)) = self.voice_recorder.take() {
            rec.discard();
        }
        let _ = self.cmd_tx.try_send(if logout_previous {
            WaCommand::LogoutAndShutdown
        } else {
            WaCommand::Shutdown
        });

        self.account_registry.active_id = account_id.to_string();
        self.account_registry.save(&self.root_data_dir);
        let paths = self
            .account_registry
            .paths_for(&self.root_data_dir, account_id);
        let Ok(new_store) = LocalStore::open(&paths.messages_db) else {
            self.notice_banner = Some("Failed to open account database.".to_string());
            return;
        };
        let new_settings = new_store.load_settings();
        let poll_secrets = new_store.load_poll_secrets();
        let new_handle = crate::wa_bridge::spawn_whatsapp_worker(
            paths.session_db,
            paths.media_dir.clone(),
            new_settings.auto_download_config(),
            poll_secrets,
            new_settings.link_platform_mode,
        );
        let _ = new_handle.cmd_tx.try_send(WaCommand::UpdateAudioDevices {
            input: new_settings.audio_input_device.clone(),
            output: new_settings.audio_output_device.clone(),
        });

        self.store = new_store;
        self.data_dir = paths.data_dir;
        self.media_dir = paths.media_dir;
        self.stickers_dir = paths.stickers_dir;
        self.cmd_tx = new_handle.cmd_tx;
        self.event_rx = new_handle.event_rx;
        self.wa_worker_gen = self.wa_worker_gen.wrapping_add(1);

        self.settings = new_settings;
        self.chats = self.store.list_chats().unwrap_or_default();
        self.messages.clear();
        self.selected_jid = None;
        self.qr_data = None;
        self.pair_code = None;
        self.status = LinkStatus::Connecting;
        self.account_kind = AccountKind::Unknown;
        self.own_jid = None;
        self.push_name.clear();
        self.avatars.clear();
        self.blurred_avatars.clear();
        self.avatar_requested.clear();
        self.media_handles.clear();
        self.removed_groups.clear();
        self.group_info_cache.clear();
        self.blurred_media.clear();
        self.media_lru.clear();
        self.anim_cache.clear();
        self.local_stickers = load_saved_stickers(&self.stickers_dir);
        self.quick_replies = self.store.list_quick_replies();
        self.labels = self.store.list_labels();
        self.chat_labels = self.store.list_chat_labels();
        self.call_logs = self.store.list_call_logs();
        self.status_updates = self.store.list_status_updates();
        self.channels = self.store.list_channels();
        self.scheduled_messages = self.store.list_scheduled_messages();
        self.custom_lists = self.store.list_custom_lists();
        self.active_custom_list = None;
        self.commenting_on_msg = None;
        self.contact_note_draft.clear();
        self.pinned_by_chat = self.store.load_pinned_messages();
        self.chat_drafts = self.store.load_drafts();
        self.contact_directory = self.store.load_contact_directory();
        self.security_codes.clear();
        self.selecting_msg = None;
        self.chat_unread_divider = None;
        self.active_tab = SidebarTab::Chats;
        self.sync_tray_badge();
        self.notice_banner = Some(format!(
            "Switched to account: {}",
            self.account_registry.active().label
        ));
    }

    fn toggle_favorite_sticker_path(&mut self, path: &Path) {
        let Ok(bytes) = std::fs::read(path) else {
            self.notice_banner = Some("Sticker file is not cached on disk yet.".to_string());
            return;
        };
        let sha = sha256_hex(&bytes);
        if let Some(pos) = self.local_stickers.iter().position(|s| s.sha256 == sha) {
            let removed = self.local_stickers.remove(pos);
            let _ = std::fs::remove_file(&removed.path);
            let _ = self.cmd_tx.try_send(WaCommand::SyncFavoriteSticker {
                filehash: sha,
                is_favorite: false,
            });
            self.notice_banner = Some("Removed sticker from Favorites.".to_string());
        } else {
            let _ = std::fs::create_dir_all(&self.stickers_dir);
            let short_hash: String = sha.chars().take(16).collect();
            let dest = self.stickers_dir.join(format!("fav_{short_hash}.webp"));
            if std::fs::write(&dest, &bytes).is_ok() {
                let handle = image::Handle::from_bytes(bytes);
                self.local_stickers.insert(
                    0,
                    LocalSticker {
                        path: dest,
                        sha256: sha.clone(),
                        handle,
                    },
                );
                let _ = self.cmd_tx.try_send(WaCommand::SyncFavoriteSticker {
                    filehash: sha,
                    is_favorite: true,
                });
                self.notice_banner = Some("Added sticker to Favorites.".to_string());
            }
        }
    }

    fn record_recent_emoji(&mut self, emoji: &str) {
        if emoji.is_empty() {
            return;
        }
        self.settings.recent_emojis.retain(|e| e != emoji);
        self.settings.recent_emojis.insert(0, emoji.to_string());
        self.settings.recent_emojis.truncate(30);
        if let Ok(json) = serde_json::to_string(&self.settings.recent_emojis) {
            let _ = self.store.save_setting("recent_emojis", &json);
        }
    }

    fn stage_outgoing_attachment(&mut self, src: &Path, kind: MediaKind) {
        match media_cache::prepare_outgoing_media(&self.media_dir, src, kind) {
            Ok(prepared) => {
                let preview_handle = prepared.preview_bytes.map(image::Handle::from_bytes);
                self.pending_attachments.push(PendingAttachment {
                    src_path: src.to_path_buf(),
                    attachment: prepared.attachment,
                    wa_jpeg_thumb: prepared.wa_jpeg_thumb,
                    preview_handle,
                    caption: String::new(),
                    hd: false,
                    view_once: false,
                    ptv: false,
                    edit_ops: Vec::new(),
                });
                self.active_pending_idx = self.pending_attachments.len().saturating_sub(1);
                self.notice_banner = None;
            }
            Err(e) => {
                self.notice_banner = Some(format!("Failed to prepare attachment: {e}"));
            }
        }
    }

    fn record_local_outgoing(
        &mut self,
        chat_jid: &Jid,
        body: String,
        media: Option<MediaAttachment>,
        reply_to: Option<ReplyQuote>,
        forwarded: bool,
        rich: RichMessagePayload,
    ) -> MessageId {
        let ts = now_unix_secs();
        let id = MessageId::new(format!("local-{}-{}", now_unix_nanos(), self.messages.len()));
        let row = MessageRow {
            id: id.clone(),
            chat_jid: chat_jid.clone(),
            sender: "You".to_string(),
            direction: MessageDirection::Outgoing,
            body,
            ts,
            media,
            starred: false,
            status: MessageStatus::Pending,
            reply_to,
            reactions: Vec::new(),
            edited: false,
            deleted: false,
            forwarded,
            rich,
        };
        if self.store.insert_message(&row, false).is_ok() {
            if self.selected_jid.as_ref() == Some(chat_jid) {
                if let Some(att) = &row.media {
                    if let Some(tp) = &att.thumb_path {
                        self.ensure_media_loaded(tp);
                    }
                    if let Some(lp) = &att.local_path {
                        self.ensure_media_loaded(lp);
                    }
                }
                self.hovered_msg = None;
                if !self.settings.reduced_motion {
                    self.msg_entrance_anims.insert(row.id.clone(), 0.0);
                }
                self.messages.push(row);
                self.total_chat_messages += 1;
            }
            self.chats = self.store.list_chats().unwrap_or_default();
        }
        id
    }

    fn lightbox_media_list(&self) -> Vec<LightboxGalleryItem> {
        self.messages
            .iter()
            .filter_map(|m| {
                let a = m.media.as_ref()?;
                let is_img = a.kind == MediaKind::Image
                    || (a.kind == MediaKind::Document
                        && a.local_path
                            .as_deref()
                            .is_some_and(crate::types::is_image_extension));
                let is_vid = (a.kind == MediaKind::Video && a.local_path.is_some())
                    || (a.kind == MediaKind::Document
                        && a.local_path
                            .as_deref()
                            .is_some_and(crate::file_preview::is_video_extension));
                if !is_img && !is_vid {
                    return None;
                }
                let source_path = a.local_path.clone().or_else(|| a.thumb_path.clone())?;
                let thumb_path = a.thumb_path.clone().or_else(|| {
                    if is_img {
                        a.local_path.clone()
                    } else {
                        None
                    }
                });
                let name = a.file_name.clone().unwrap_or_else(|| {
                    if is_vid {
                        "Video.mp4".to_string()
                    } else {
                        "Photo.jpg".to_string()
                    }
                });
                let meta = format_file_size(a.file_size);
                let vid_badge = if is_vid {
                    let secs = m.rich.video_duration_secs;
                    Some(if secs > 0 {
                        format!("{}:{:02}", secs / 60, secs % 60)
                    } else {
                        "VID".to_string()
                    })
                } else {
                    None
                };
                Some(LightboxGalleryItem {
                    message_id: m.id.clone(),
                    source_path,
                    thumb_path,
                    file_name: name,
                    meta,
                    open_path: a.local_path.clone(),
                    is_video: is_vid,
                    vid_badge,
                })
            })
            .collect()
    }

    fn open_lightbox_gallery_item(&mut self, item: LightboxGalleryItem) -> Task<UiMsg> {
        if item.is_video {
            if let Some(vp) = item.open_path {
                return self.update(UiMsg::OpenVideoLightbox(
                    item.message_id,
                    vp,
                    item.file_name,
                    item.meta,
                ));
            }
        }
        // Leaving a video for a photo: pause/drop lightbox video unless detached to PiP.
        if self.lightbox.as_ref().is_some_and(|l| l.is_video) && !self.video_pip_detached {
            self.active_video_player = None;
        }
        self.update(UiMsg::OpenLightbox(
            item.source_path,
            item.file_name,
            item.meta,
            item.open_path,
        ))
    }

    fn avatar_widget(&self, key: &str, fallback_initial: &str, size: f32) -> Element<'static, UiMsg> {
        self.avatar_widget_blurred(key, fallback_initial, size, false)
    }

    fn lookup_blurred_avatar(&self, key: &str) -> Option<&image::Handle> {
        if let Some(h) = self.blurred_avatars.get(key) {
            return Some(h);
        }
        let user = formatting::strip_jid_user(key);
        if !user.is_empty() {
            if let Some(h) = self.blurred_avatars.get(user) {
                return Some(h);
            }
        }
        None
    }

    fn avatar_widget_blurred(
        &self,
        key: &str,
        fallback_initial: &str,
        size: f32,
        blurred: bool,
    ) -> Element<'static, UiMsg> {
        if blurred {
            if let Some(handle) = self.lookup_blurred_avatar(key) {
                return container(
                    image(handle.clone())
                        .content_fit(ContentFit::Contain)
                        .width(Length::Fixed(size))
                        .height(Length::Fixed(size)),
                )
                .width(Length::Fixed(size))
                .height(Length::Fixed(size))
                .into();
            }
            let (bg_tint, fg_tint) = tinted_avatar_palette(key);
            return canvas_fx::blurred_initial_avatar(bg_tint, fg_tint, size);
        }
        if let Some(handle) = self.lookup_avatar(key) {
            container(
                image(handle.clone())
                    .content_fit(ContentFit::Contain)
                    .width(Length::Fixed(size))
                    .height(Length::Fixed(size)),
            )
            .width(Length::Fixed(size))
            .height(Length::Fixed(size))
            .into()
        } else {
            let (bg_tint, fg_tint) = tinted_avatar_palette(key);
            let is_group = key.ends_with("@g.us");
            let inner: Element<'static, UiMsg> = if fallback_initial
                .chars()
                .all(|c| c.is_ascii_digit())
                || is_group
                || key == "me"
            {
                icons::icon(
                    if is_group { icons::COMMUNITIES } else { icons::CONTACT },
                    (size * 0.48).max(15.0),
                    fg_tint,
                )
                .into()
            } else {
                text(fallback_initial.to_string())
                    .size((size * 0.36).max(11.0))
                    .color(fg_tint)
                    .into()
            };
            container(inner)
                .center_x(Length::Fixed(size))
                .center_y(Length::Fixed(size))
                .style(move |_| container::Style {
                    background: Some(Background::Color(bg_tint)),
                    border: Border {
                        radius: (size / 2.0).into(),
                        ..Default::default()
                    },
                    ..Default::default()
                })
                .into()
        }
    }

    pub fn view(&self) -> Element<'_, UiMsg> {
        let pal = self.palette();

        // Password-protected App Lock screen
        if self.locked {
            let has_passcode = !self.settings.app_lock_hash.is_empty();
            let mut lock_col = column![
                icons::icon(icons::LOCK, 38.0, pal.accent),
                text("WhatsApp is locked").size(22).color(pal.text_primary),
                text(if has_passcode {
                    "Enter your App Lock passcode to return to your encrypted chats."
                } else {
                    "Set a passcode in Settings > Privacy to require authentication on unlock."
                })
                .size(13)
                .color(pal.text_muted),
            ]
            .align_x(Alignment::Center)
            .spacing(12);

            if has_passcode {
                lock_col = lock_col.push(
                    text_input("Enter passcode", &self.unlock_input)
                        .secure(true)
                        .on_input(UiMsg::UnlockInputChanged)
                        .on_submit(UiMsg::AttemptUnlock)
                        .padding(10)
                        .width(Length::Fixed(280.0))
                        .style(move |t, s| wa_input_style(pal, t, s)),
                );
            }
            if let Some(err) = &self.unlock_error {
                lock_col = lock_col.push(text(err).size(12).color(pal.danger));
            }
            lock_col = lock_col.push(
                button(text("Unlock").size(14).color(pal.on_accent))
                    .padding([10, 26])
                    .style(move |t, s| wa_primary_button(pal, t, s))
                    .on_press(UiMsg::AttemptUnlock),
            );

            return container(lock_col.padding(32))
                .center_x(Length::Fill)
                .center_y(Length::Fill)
                .width(Length::Fill)
                .height(Length::Fill)
                .style(move |_| solid_panel(pal.bg_app, Color::TRANSPARENT, 0.0))
                .into();
        }

        // QR & Phone-Number Pair Code Link Screen
        if let Some(qr) = &self.qr_data {
            let qr_card = container(qr_code(qr).cell_size(6))
                .padding(16)
                .style(|_| container::Style {
                    background: Some(Background::Color(Color::WHITE)),
                    border: Border {
                        radius: 12.0.into(),
                        ..Default::default()
                    },
                    ..Default::default()
                });

            let steps_col = column![
                text("Log into WhatsApp Web (Native Rust)").size(24).color(pal.text_primary),
                text("Message privately with zero WebView, sub-25 MB RAM, and zero telemetry.")
                    .size(13)
                    .color(pal.text_muted),
                column![
                    text("1. Open WhatsApp on your phone").size(14).color(pal.text_primary),
                    text("2. Tap Menu (Android) or Settings (iPhone) -> Linked Devices").size(14).color(pal.text_primary),
                    text("3. Tap Link a Device and point your phone at this QR code").size(14).color(pal.text_primary),
                ]
                .spacing(10)
                .padding([8, 0]),
                text(match &self.pair_code {
                    Some((code, secs)) => format!("Pair code ({secs}s): {code}"),
                    None => "Waiting for phone scan...".to_string(),
                })
                .size(14)
                .color(pal.accent),
                button(
                    text(if self.show_phone_pairing {
                        "Hide phone number pairing"
                    } else {
                        "Log in with phone number instead ->"
                    })
                    .size(13)
                    .color(pal.accent),
                )
                .padding([6, 12])
                .style(move |t, s| wa_ghost_button(pal, t, s))
                .on_press(UiMsg::TogglePhonePairing),
            ]
            .spacing(12)
            .max_width(420.0);

            let mut col = column![
                container(
                    row![steps_col, qr_card]
                        .align_y(Alignment::Center)
                        .spacing(36),
                )
                .padding(32)
                .style(move |_| solid_panel(pal.bg_list, pal.border_subtle, 1.0)),
            ]
            .align_x(Alignment::Center)
            .spacing(16)
            .padding(32);

            if self.show_phone_pairing {
                col = col.push(
                    row![
                        text_input("Country code + number (e.g. 62812...)", &self.pair_phone_input)
                            .on_input(UiMsg::PairPhoneChanged)
                            .on_submit(UiMsg::SubmitPhonePairing)
                            .padding(9)
                            .width(Length::Fixed(280.0))
                            .style(move |t, s| wa_input_style(pal, t, s)),
                        button(text("Get code").size(13).color(pal.on_accent))
                            .padding([9, 16])
                            .style(move |t, s| wa_primary_button(pal, t, s))
                            .on_press(UiMsg::SubmitPhonePairing),
                    ]
                    .spacing(8),
                );
            }

            if self.account_registry.accounts.len() > 1 {
                let other_accounts: Vec<(String, String)> = self
                    .account_registry
                    .accounts
                    .iter()
                    .filter(|a| a.id != self.account_registry.active_id)
                    .map(|a| {
                        let lbl = if a.phone_hint.is_empty() {
                            a.label.clone()
                        } else {
                            format!("{} ({})", a.label, a.phone_hint)
                        };
                        (a.id.clone(), lbl)
                    })
                    .collect();
                let mut nav_row = row![
                    button(
                        row![
                            icons::icon(icons::ARROW_LEFT, 14.0, pal.text_primary),
                            text("Cancel & go back (Esc)").size(13).color(pal.text_primary),
                        ]
                        .align_y(Alignment::Center)
                        .spacing(6),
                    )
                    .padding([8, 14])
                    .style(move |t, s| wa_ghost_button(pal, t, s))
                    .on_press(UiMsg::CancelAddAccount),
                ]
                .align_y(Alignment::Center)
                .spacing(10);
                for (oid, olbl) in other_accounts {
                    let oid_del = oid.clone();
                    nav_row = nav_row.push(
                        row![
                            button(text(format!("Switch: {olbl}")).size(12).color(pal.accent))
                                .padding([6, 10])
                                .style(move |t, s| wa_ghost_button(pal, t, s))
                                .on_press(UiMsg::SwitchAccount(oid)),
                            button(icons::icon(icons::TRASH, 13.0, pal.danger))
                                .padding(5)
                                .style(move |t, s| wa_ghost_button(pal, t, s))
                                .on_press(UiMsg::RemoveAccount(oid_del)),
                        ]
                        .align_y(Alignment::Center)
                        .spacing(2),
                    );
                }
                col = col.push(nav_row.wrap());
            }

            return container(col)
                .center_x(Length::Fill)
                .center_y(Length::Fill)
                .width(Length::Fill)
                .height(Length::Fill)
                .style(move |_| solid_panel(pal.bg_app, Color::TRANSPARENT, 0.0))
                .into();
        }

        // Main 3-to-4 column WhatsApp Web shell
        let total_unread_chats = self.chats.iter().filter(|c| !c.archived && c.unread > 0).count();
        let status_label = match &self.status {
            LinkStatus::Connecting => "Connecting...".to_string(),
            LinkStatus::WaitingForQr(secs) => format!("Waiting for QR ({secs}s)"),
            LinkStatus::Connected => match &self.account_kind {
                AccountKind::Business(_) => "Connected · Business".to_string(),
                AccountKind::Personal => "Connected · Personal".to_string(),
                AccountKind::Unknown => "Connected".to_string(),
            },
            LinkStatus::LoggedOut => "Unlinked. Waiting for QR...".to_string(),
            LinkStatus::Error(e) => format!("Reconnect: {e}"),
        };

        let mut top_rail = column![
            rail_icon_btn(
                pal,
                icons::CHATS,
                icons::CHATS_FILLED,
                SidebarTab::Chats,
                self.active_tab,
                total_unread_chats,
            ),
            rail_icon_btn(pal, icons::CALLS, icons::CALLS_FILLED, SidebarTab::Calls, self.active_tab, 0),
            rail_icon_btn(pal, icons::STATUS, icons::STATUS_FILLED, SidebarTab::Status, self.active_tab, 0),
            rail_icon_btn(pal, icons::CHANNELS, icons::CHANNELS_FILLED, SidebarTab::Channels, self.active_tab, 0),
            rail_icon_btn(
                pal,
                icons::COMMUNITIES,
                icons::COMMUNITIES_FILLED,
                SidebarTab::Communities,
                self.active_tab,
                0,
            ),
            button(
                container(icons::icon(
                    icons::META_AI_RING,
                    20.0,
                    Color::from_rgb(0.24, 0.62, 0.98),
                ))
                .center_x(Length::Fixed(40.0))
                .center_y(Length::Fixed(40.0)),
            )
            .padding(0)
            .style(move |t, s| wa_ghost_button(pal, t, s))
            .on_press(UiMsg::OpenMetaAiQuick),
        ]
        .align_x(Alignment::Center)
        .spacing(8);

        if self.account_kind.is_business() {
            top_rail = top_rail
                .push(
                    container(text(""))
                        .width(28)
                        .height(1)
                        .style(move |_| solid_panel(pal.border_subtle, Color::TRANSPARENT, 0.0)),
                )
                .push(rail_icon_btn(
                    pal,
                    icons::STOREFRONT,
                    icons::STOREFRONT_FILLED,
                    SidebarTab::BusinessTools,
                    self.active_tab,
                    0,
                ))
                .push(rail_icon_btn(pal, icons::ADVERTISE, icons::ADVERTISE, SidebarTab::Advertise, self.active_tab, 0))
                .push(rail_icon_btn(pal, icons::BROADCAST, icons::BROADCAST, SidebarTab::Broadcast, self.active_tab, 0));
        }

        let my_initial = self
            .push_name
            .chars()
            .find(|c| c.is_alphanumeric())
            .map(|c| c.to_ascii_uppercase().to_string())
            .unwrap_or_else(|| if self.account_kind.is_business() { "WB".into() } else { "ME".into() });

        let profile_active = self.active_tab == SidebarTab::Profile;
        let profile_btn = button(self.avatar_widget("me", &my_initial, 34.0))
            .padding(0)
            .style(move |_theme, _status| button::Style {
                background: None,
                border: Border {
                    color: if profile_active { pal.accent } else { Color::TRANSPARENT },
                    width: 2.0,
                    radius: 19.0.into(),
                },
                ..Default::default()
            })
            .on_press(UiMsg::SelectTab(SidebarTab::Profile));

        let blur_active = self.privacy_blur.enabled;
        let blur_menu_open = self.show_privacy_blur_menu;
        let privacy_blur_btn = button(
            container(icons::icon(
                if blur_active { icons::EYE_OFF } else { icons::EYE },
                20.0,
                if blur_active || blur_menu_open {
                    pal.accent
                } else {
                    pal.text_muted
                },
            ))
            .center_x(Length::Fixed(40.0))
            .center_y(Length::Fixed(40.0)),
        )
        .padding(0)
        .style(move |_theme, status| {
            let bg = if blur_active || blur_menu_open {
                pal.accent_dim
            } else if matches!(status, button::Status::Hovered) {
                pal.bg_hover
            } else {
                Color::TRANSPARENT
            };
            button::Style {
                background: Some(Background::Color(bg)),
                border: Border {
                    color: if blur_active { pal.accent } else { Color::TRANSPARENT },
                    width: if blur_active { 1.0 } else { 0.0 },
                    radius: 20.0.into(),
                },
                ..Default::default()
            }
        })
        .on_press(UiMsg::TogglePrivacyBlurMenu);

        let account_count = self.account_registry.accounts.len();
        let acct_switcher_btn = button(
            container(
                column![
                    icons::icon(
                        icons::USER_PLUS,
                        16.0,
                        if self.show_account_switcher { pal.accent } else { pal.text_muted }
                    ),
                    text(format!("{account_count}")).size(9).color(pal.accent),
                ]
                .align_x(Alignment::Center)
                .spacing(1),
            )
            .center_x(Length::Fixed(40.0))
            .center_y(Length::Fixed(40.0)),
        )
        .padding(0)
        .style(move |t, s| wa_ghost_button(pal, t, s))
        .on_press(UiMsg::ToggleAccountSwitcher);

        let nav_rail = container(
            column![
                top_rail,
                vertical_space(),
                privacy_blur_btn,
                acct_switcher_btn,
                rail_icon_btn(pal, icons::SETTINGS, icons::SETTINGS_FILLED, SidebarTab::Settings, self.active_tab, 0),
                profile_btn,
            ]
            .align_x(Alignment::Center)
            .spacing(10)
            .padding([12, 0]),
        )
        .width(Length::Fixed(62.0))
        .height(Length::Fill)
        .style(move |_| solid_panel(pal.bg_chrome, pal.border_subtle, 1.0));

        let left_panel: Element<'_, UiMsg> = match self.active_tab {
            SidebarTab::Profile => self.view_profile_sidebar(pal, my_initial.clone()),
            SidebarTab::Channels => ecosystem_views::view_channels_sidebar(
                pal,
                &self.channels,
                &self.avatars,
                self.selected_channel_jid.as_deref(),
                &self.channel_invite_draft,
                &self.new_channel_name_draft,
                &self.channel_directory_query,
                &self.directory_channels,
                self.channels_loading,
                self.channels_error.as_deref(),
            ),
            SidebarTab::Communities => ecosystem_views::view_communities_sidebar(
                pal,
                &self.communities,
                &self.avatars,
                &self.chats,
                self.selected_community_jid.as_deref(),
                self.communities_loading,
                self.communities_error.as_deref(),
            ),
            SidebarTab::Status => {
                let resolved_status_names: HashMap<String, String> = self
                    .status_updates
                    .iter()
                    .map(|st| {
                        (
                            st.sender_jid.clone(),
                            self.resolve_display_name(&st.sender_name, &st.sender_jid),
                        )
                    })
                    .collect();
                let own_av = self.avatars.get("me").cloned();
                ecosystem_views::view_status_sidebar(
                    pal,
                    &self.status_updates,
                    self.selected_status_id.as_deref(),
                    &self.avatars,
                    &self.media_handles,
                    &resolved_status_names,
                    &self.viewed_status_ids,
                    own_av,
                )
            }
            SidebarTab::Calls => {
                let resolved_call_names: HashMap<String, String> = self
                    .call_logs
                    .iter()
                    .map(|c| {
                        (
                            c.peer_jid.clone(),
                            self.resolve_display_name(&c.peer_name, &c.peer_jid),
                        )
                    })
                    .collect();
                let fav_chats: Vec<(String, String)> = self
                    .chats
                    .iter()
                    .filter(|c| c.favorite && !c.archived)
                    .map(|c| {
                        (
                            c.jid.as_str().to_string(),
                            self.resolve_display_name(&c.name, c.jid.as_str()),
                        )
                    })
                    .collect();
                ecosystem_views::view_calls_sidebar(
                    pal,
                    &self.call_logs,
                    &resolved_call_names,
                    &self.avatars,
                    &fav_chats,
                    &self.calls_search,
                    self.selected_call_id.as_deref(),
                    self.calls_missed_only,
                )
            }
            SidebarTab::Settings => {
                let display_name = if self.push_name.is_empty() {
                    self.own_jid
                        .as_deref()
                        .map(format_phone_jid)
                        .unwrap_or_else(|| "WhatsApp User".to_string())
                } else {
                    self.push_name.clone()
                };
                let about_line = self
                    .account_kind
                    .business_info()
                    .and_then(|b| b.description.clone())
                    .unwrap_or_else(|| match &self.account_kind {
                        AccountKind::Business(_) => "WhatsApp Business".to_string(),
                        AccountKind::Personal => "Hey there! I am using WhatsApp.".to_string(),
                        AccountKind::Unknown => "Not linked yet".to_string(),
                    });
                settings_view::view_settings_sidebar(
                    pal,
                    &self.account_kind,
                    display_name,
                    about_line,
                    self.avatar_widget("me", &my_initial, 54.0),
                    &self.settings_search,
                    self.active_settings_section,
                )
            }
            _ if self.show_new_chat => self.view_new_chat_sidebar(pal),
            _ => self.view_chats_sidebar(pal, status_label),
        };

        let main_pane: Element<'_, UiMsg> = match self.active_tab {
            SidebarTab::Chats => self.view_chat_pane(pal),
            SidebarTab::Profile => {
                if self.selected_jid.is_some() {
                    self.view_chat_pane(pal)
                } else {
                    let phone_fmt = self
                        .own_jid
                        .as_deref()
                        .map(formatting::format_jid_human)
                        .unwrap_or_else(|| "Not linked yet".to_string());
                    let acc_label = match &self.account_kind {
                        AccountKind::Business(_) => "WhatsApp Business",
                        AccountKind::Personal => "WhatsApp Personal",
                        AccountKind::Unknown => "Unlinked Session",
                    };
                    let about_preview = if self.profile_about_draft.trim().is_empty() {
                        "Hey there! I am using WhatsApp."
                    } else {
                        self.profile_about_draft.as_str()
                    };
                    container(
                        column![
                            vertical_space(),
                            self.avatar_widget("me", &my_initial, 96.0),
                            text(if self.push_name.is_empty() {
                                "Your Profile"
                            } else {
                                self.push_name.as_str()
                            })
                            .size(22)
                            .font(iced::Font {
                                weight: iced::font::Weight::Medium,
                                ..iced::Font::DEFAULT
                            })
                            .shaping(text::Shaping::Advanced)
                            .color(pal.text_primary),
                            text(format!("{phone_fmt} · {acc_label}"))
                                .size(13)
                                .color(pal.accent),
                            text(about_preview)
                                .size(13)
                                .shaping(text::Shaping::Advanced)
                                .color(pal.text_muted),
                            row![
                                button(text("Open Settings").size(12).color(pal.text_primary))
                                    .padding([8, 16])
                                    .style(move |t, s| wa_ghost_button(pal, t, s))
                                    .on_press(UiMsg::SelectTab(SidebarTab::Settings)),
                                button(text("Back to Chats").size(12).color(pal.on_accent))
                                    .padding([8, 16])
                                    .style(move |t, s| wa_primary_button(pal, t, s))
                                    .on_press(UiMsg::SelectTab(SidebarTab::Chats)),
                            ]
                            .spacing(10),
                            vertical_space(),
                            row![
                                icons::icon(icons::LOCK, 12.0, pal.text_muted),
                                text("Your profile changes sync directly with WhatsApp servers")
                                    .size(11)
                                    .color(pal.text_muted),
                            ]
                            .align_y(Alignment::Center)
                            .spacing(6),
                        ]
                        .align_x(Alignment::Center)
                        .spacing(12)
                        .padding(32),
                    )
                    .center_x(Length::Fill)
                    .center_y(Length::Fill)
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .style(move |_| solid_panel(pal.bg_app, Color::TRANSPARENT, 0.0))
                    .into()
                }
            }
            SidebarTab::Settings => settings_view::view_settings_detail(
                pal,
                self.active_settings_section,
                &self.settings,
                &self.account_kind,
                self.own_jid.as_deref(),
                &self.push_name,
                &self.data_dir,
                &self.quick_replies,
                &self.qr_shortcut_draft,
                &self.qr_message_draft,
                &self.app_lock_draft,
                &self.gif_api_key_draft,
                &self.blocklist,
                self.confirm_clear_all,
                &self.custom_bg_hex_draft,
                &self.input_devices,
                &self.output_devices,
                self.own_username.as_deref(),
                &self.own_username_draft,
                self.username_status.as_deref(),
                &self.privacy_disallow_draft,
            ),
            SidebarTab::Starred => self.view_starred_pane(pal),
            SidebarTab::Calls => {
                let resolved_call_names: HashMap<String, String> = self
                    .call_logs
                    .iter()
                    .map(|c| {
                        (
                            c.peer_jid.clone(),
                            self.resolve_display_name(&c.peer_name, &c.peer_jid),
                        )
                    })
                    .collect();
                ecosystem_views::view_calls_detail(
                    pal,
                    &self.call_logs,
                    &resolved_call_names,
                    &self.avatars,
                    self.selected_call_id.as_deref(),
                    &self.chats,
                    self.created_call_link.as_deref(),
                    &self.call_link_input,
                )
            }
            SidebarTab::Status => {
                let selected_st = self
                    .selected_status_id
                    .as_deref()
                    .and_then(|id| self.status_updates.iter().find(|s| s.id == id));
                let resolved_sender = selected_st
                    .map(|s| self.resolve_display_name(&s.sender_name, &s.sender_jid))
                    .unwrap_or_default();
                let is_own_status = selected_st
                    .is_some_and(|s| self.is_own_jid(&s.sender_jid));
                let viewers: Vec<(String, i64)> = if is_own_status {
                    selected_st
                        .map(|s| {
                            self.store
                                .list_status_viewers(&s.id)
                                .into_iter()
                                .filter(|v| !self.is_own_jid(&v.viewer_jid))
                                .map(|v| (self.resolve_display_name(&v.viewer_jid, &v.viewer_jid), v.ts))
                                .collect()
                        })
                        .unwrap_or_default()
                } else {
                    Vec::new()
                };
                let expected_vid_id = self
                    .selected_status_id
                    .as_deref()
                    .map(|id| format!("status_{id}"));
                let active_status_vp = self.active_video_player.as_ref().filter(|vp| {
                    expected_vid_id.as_deref() == Some(vp.id.as_str())
                });
                ecosystem_views::view_status_detail(
                    pal,
                    &self.status_updates,
                    self.selected_status_id.as_deref(),
                    resolved_sender,
                    is_own_status,
                    &self.status_draft,
                    &self.status_reply_draft,
                    self.status_bg_argb,
                    self.status_audience,
                    self.status_font,
                    self.pending_status_media.as_ref(),
                    &self.media_handles,
                    active_status_vp.and_then(|vp| vp.current_handle()),
                    active_status_vp.is_some_and(|vp| vp.playing),
                    active_status_vp.is_some_and(|vp| vp.muted),
                    viewers,
                )
            }
            SidebarTab::Channels => {
                let selected_ch = self
                    .selected_channel_jid
                    .as_deref()
                    .and_then(|jid| self.channels.iter().find(|c| c.jid == jid));
                let posts: &[ChannelPost] = self
                    .selected_channel_jid
                    .as_deref()
                    .and_then(|jid| self.channel_posts.get(jid))
                    .map(Vec::as_slice)
                    .unwrap_or(&[]);
                let ch_followers = self
                    .selected_channel_jid
                    .as_deref()
                    .and_then(|j| self.channel_followers.get(j))
                    .map(Vec::as_slice)
                    .unwrap_or(&[]);
                let ch_admin = self
                    .selected_channel_jid
                    .as_deref()
                    .and_then(|j| self.channel_admin_info.get(j))
                    .map(String::as_str);
                let ch_insights = self
                    .selected_channel_jid
                    .as_deref()
                    .and_then(|j| self.channel_insights.get(j))
                    .map(String::as_str);
                let ch_video_state = message_view::VideoBubbleState {
                    active_msg_id: self.active_video_player.as_ref().map(|v| v.id.as_str()),
                    frame: self.active_video_player.as_ref().and_then(|v| v.current_handle()),
                    playing: self.active_video_player.as_ref().is_some_and(|v| v.playing),
                    muted: self.active_video_player.as_ref().is_none_or(|v| v.muted),
                    volume_pct: self.active_video_player.as_ref().map(|v| v.volume_pct).unwrap_or(100),
                    progress: self.active_video_player.as_ref().map(|v| v.progress()).unwrap_or(0.0),
                    position_secs: self.active_video_player.as_ref().map(|v| v.position_secs()).unwrap_or(0),
                    duration_secs: self.active_video_player.as_ref().map(|v| v.duration_secs()).unwrap_or(0),
                };
                ecosystem_views::view_channel_detail(
                    pal,
                    selected_ch,
                    &self.avatars,
                    posts,
                    self.channel_posts_loading,
                    self.channel_posts_error.as_deref(),
                    self.show_channel_info,
                    self.expanded_channel_react_post,
                    &self.media_handles,
                    &ch_video_state,
                    self.settings.show_doodles,
                    &self.doodle_cache,
                    &self.channel_post_draft,
                    &self.channel_edit_name_draft,
                    &self.channel_edit_desc_draft,
                    ch_followers,
                    ch_admin,
                    ch_insights,
                    &self.channel_admin_invite_draft,
                )
            }
            SidebarTab::Communities => {
                let selected_comm = self
                    .selected_community_jid
                    .as_deref()
                    .and_then(|jid| self.communities.iter().find(|c| c.jid == jid));
                let fetched_subs: &[CommunitySubgroupItem] = self
                    .selected_community_jid
                    .as_deref()
                    .and_then(|j| self.community_subgroups.get(j))
                    .map(Vec::as_slice)
                    .unwrap_or(&[]);
                ecosystem_views::view_community_detail(
                    pal,
                    selected_comm,
                    fetched_subs,
                    &self.new_community_name,
                    &self.subgroup_name_draft,
                    &self.link_group_jid_draft,
                )
            }
            SidebarTab::BusinessTools => ecosystem_views::view_business_suite(
                pal,
                &self.account_kind,
                &self.labels,
                &self.chat_labels,
                &self.label_name_draft,
                self.label_color_draft,
                &self.quick_replies,
                &self.qr_shortcut_draft,
                &self.qr_message_draft,
                &self.catalog,
                &self.collections,
                &self.order_id_draft,
                &self.order_token_draft,
                self.loaded_order.as_ref(),
                &self.media_handles,
                &self.biz_desc_draft,
                &self.biz_addr_draft,
                &self.biz_email_draft,
                &self.biz_web_draft,
                &self.biz_cover_id_draft,
                &self.biz_cover_token_draft,
                &self.biz_cart,
                &self.biz_categories,
                &self.biz_cat_query_draft,
                &self.biz_short_links,
                self.biz_ai_autoreply_enabled,
                ecosystem_views::BusinessSuiteExtras {
                    away_enabled: self.settings.away_message_enabled,
                    away_text: &self.settings.away_message_text,
                    greeting_enabled: self.settings.greeting_message_enabled,
                    greeting_text: &self.settings.greeting_message_text,
                    schedule_days: self.biz_schedule_days,
                    schedule_open_draft: &self.biz_schedule_open_draft,
                    schedule_close_draft: &self.biz_schedule_close_draft,
                    schedule_24h: self.biz_schedule_24h,
                    schedule_note_draft: &self.biz_schedule_note_draft,
                    prod_name_draft: &self.biz_prod_name_draft,
                    prod_price_draft: &self.biz_prod_price_draft,
                    prod_currency_draft: &self.biz_prod_currency_draft,
                    prod_desc_draft: &self.biz_prod_desc_draft,
                    prod_url_draft: &self.biz_prod_url_draft,
                },
            ),
            SidebarTab::Advertise => ecosystem_views::view_advertise_pane(pal),
            SidebarTab::Broadcast => ecosystem_views::view_broadcast_pane(
                pal,
                &self.chats,
                &self.labels,
                &self.broadcast_targets,
                &self.broadcast_draft,
            ),
        };

        let is_compact = self.is_compact_viewport();
        let sidebar_w = self.sidebar_width_px();
        // Smoothly slide the right drawer inline from 0 -> 356px on wide screens (matching web.whatsapp.com).
        let drawer_inline = !is_compact && self.win_w >= 1220.0;
        let mut overlay_drawer: Option<Element<'_, UiMsg>> = None;
        // Smooth tab/settings crossfade-slide settle offset (`0..8px` -> `0px`).
        let active_slide = if self.active_tab == SidebarTab::Settings {
            ((1.0 - ease_out_cubic(self.settings_section_anim)) * 8.0).max(0.0)
        } else {
            ((1.0 - ease_out_cubic(self.tab_transition_anim)) * 8.0).max(0.0)
        };
        let main_pane: Element<'_, UiMsg> = if active_slide > 0.25 {
            container(main_pane)
                .width(Length::Fill)
                .height(Length::Fill)
                .padding(iced::Padding {
                    top: active_slide,
                    right: 0.0,
                    bottom: 0.0,
                    left: 0.0,
                })
                .into()
        } else {
            main_pane
        };

        let mut shell_row: Element<'_, UiMsg> = if is_compact {
            // Compact / Portrait / Rotated single-pane adaptive layout
            let show_detail = self.mobile_show_detail
                || matches!(
                    self.active_tab,
                    SidebarTab::BusinessTools
                        | SidebarTab::Advertise
                        | SidebarTab::Broadcast
                        | SidebarTab::Starred
                );
            if show_detail {
                let detail_top = if self.active_tab != SidebarTab::Chats {
                    Some(
                        container(
                            row![
                                button(
                                    row![
                                        icons::icon(icons::ARROW_LEFT, 16.0, pal.accent),
                                        text("Back").size(13).color(pal.accent),
                                    ]
                                    .align_y(Alignment::Center)
                                    .spacing(6),
                                )
                                .padding([6, 10])
                                .style(move |t, s| wa_ghost_button(pal, t, s))
                                .on_press(UiMsg::MobileBackToList),
                                horizontal_space(),
                                button(icons::icon(
                                    if self.privacy_blur.enabled { icons::EYE_OFF } else { icons::EYE },
                                    17.0,
                                    if self.privacy_blur.enabled { pal.accent } else { pal.text_muted },
                                ))
                                .padding(7)
                                .style(move |t, s| wa_ghost_button(pal, t, s))
                                .on_press(UiMsg::TogglePrivacyBlurMenu),
                            ]
                            .align_y(Alignment::Center),
                        )
                        .width(Length::Fill)
                        .padding([6, 10])
                        .style(move |_| solid_panel(pal.bg_chrome, pal.border_subtle, 1.0)),
                    )
                } else {
                    None
                };
                let mut det_col = column![].width(Length::Fill).height(Length::Fill);
                if let Some(tb) = detail_top {
                    det_col = det_col.push(tb);
                }
                det_col = det_col.push(main_pane);
                det_col.into()
            } else {
                let bottom_nav = container(
                    row![
                        rail_icon_btn(pal, icons::CHATS, icons::CHATS_FILLED, SidebarTab::Chats, self.active_tab, total_unread_chats),
                        rail_icon_btn(pal, icons::CALLS, icons::CALLS_FILLED, SidebarTab::Calls, self.active_tab, 0),
                        rail_icon_btn(pal, icons::STATUS, icons::STATUS_FILLED, SidebarTab::Status, self.active_tab, 0),
                        rail_icon_btn(pal, icons::CHANNELS, icons::CHANNELS_FILLED, SidebarTab::Channels, self.active_tab, 0),
                        rail_icon_btn(pal, icons::COMMUNITIES, icons::COMMUNITIES_FILLED, SidebarTab::Communities, self.active_tab, 0),
                        button(
                            container(icons::icon(
                                if self.privacy_blur.enabled { icons::EYE_OFF } else { icons::EYE },
                                19.0,
                                if self.privacy_blur.enabled { pal.accent } else { pal.text_muted },
                            ))
                            .center_x(Length::Fixed(38.0))
                            .center_y(Length::Fixed(38.0)),
                        )
                        .padding(0)
                        .style(move |t, s| wa_ghost_button(pal, t, s))
                        .on_press(UiMsg::TogglePrivacyBlurMenu),
                        rail_icon_btn(pal, icons::SETTINGS, icons::SETTINGS_FILLED, SidebarTab::Settings, self.active_tab, 0),
                    ]
                    .align_y(Alignment::Center)
                    .spacing(6),
                )
                .center_x(Length::Fill)
                .width(Length::Fill)
                .padding([6, 8])
                .style(move |_| solid_panel(pal.bg_chrome, pal.border_subtle, 1.0));

                column![
                    container(left_panel).width(Length::Fill).height(Length::Fill),
                    bottom_nav,
                ]
                .width(Length::Fill)
                .height(Length::Fill)
                .into()
            }
        } else {
            let resize_handle = mouse_area(
                container(text(""))
                    .width(Length::Fixed(4.0))
                    .height(Length::Fill)
                    .style(move |_| container::Style {
                        background: Some(Background::Color(if self.resizing_sidebar {
                            pal.accent
                        } else {
                            pal.border_subtle
                        })),
                        ..Default::default()
                    }),
            )
            .on_press(UiMsg::StartSidebarResize)
            .interaction(mouse::Interaction::ResizingHorizontally);

            row![
                nav_rail,
                container(left_panel)
                    .width(Length::Fixed(sidebar_w))
                    .height(Length::Fill),
                resize_handle,
                main_pane,
            ]
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
        };

        if self.right_drawer_anim > 0.02 && self.active_tab == SidebarTab::Chats {
            let target_dw = if is_compact {
                (self.win_w - 16.0).clamp(260.0, 420.0)
            } else {
                356.0
            };
            let drawer_w = (target_dw * ease_out_cubic(self.right_drawer_anim)).max(1.0);
            let active_chat = self
                .selected_jid
                .as_ref()
                .and_then(|j| self.chats.iter().find(|c| &c.jid == j));
            let chat_title = active_chat
                .map(|c| self.resolve_display_name(&c.name, c.jid.as_str()))
                .unwrap_or_else(|| "Chat".to_string());
            let initial = chat_title
                .chars()
                .find(|c| c.is_alphanumeric())
                .unwrap_or('#')
                .to_ascii_uppercase()
                .to_string();
            let key = active_chat.map(|c| c.jid.as_str()).unwrap_or("");
            let group_info = self.group_info_cache.get(key);
            let is_blocked = self.blocklist.iter().any(|b| b == key);
            let chat_lbls: &[String] = self
                .chat_labels
                .get(key)
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            let inspected = self
                .inspected_msg_id
                .as_ref()
                .and_then(|id| self.messages.iter().find(|m| &m.id == id));
            let contact_subtitle = if key.ends_with("@g.us") {
                String::new()
            } else {
                let sub = self.resolve_phone_subtitle(key);
                if sub.is_empty() || sub == chat_title {
                    "WhatsApp Contact".to_string()
                } else {
                    sub
                }
            };
            let own_user = self
                .own_jid
                .as_deref()
                .map(formatting::strip_jid_user)
                .unwrap_or("");
            let participant_rows: Vec<(String, String, String, bool, Element<'static, UiMsg>)> =
                group_info
                    .map(|info| {
                        info.participants
                            .iter()
                            .take(60)
                            .map(|member| {
                                let m_user = if !member.phone_digits.is_empty() {
                                    member.phone_digits.as_str()
                                } else {
                                    formatting::strip_jid_user(&member.jid)
                                };
                                let is_me = !own_user.is_empty() && m_user == own_user;
                                let resolved_name = if is_me {
                                    "You".to_string()
                                } else {
                                    let by_jid = self.resolve_display_name("", &member.jid);
                                    if !by_jid.is_empty() && !by_jid.starts_with('+') {
                                        by_jid
                                    } else if !member.lid_user.is_empty() {
                                        self.resolve_display_name("", &member.lid_user)
                                    } else {
                                        by_jid
                                    }
                                };
                                let phone_fmt = if !member.phone_digits.is_empty() {
                                    formatting::format_e164_digits(&member.phone_digits)
                                } else {
                                    self.resolve_phone_subtitle(&member.jid)
                                };
                                let phone_sub = if phone_fmt == resolved_name {
                                    String::new()
                                } else {
                                    phone_fmt
                                };
                                let m_init = resolved_name
                                    .chars()
                                    .find(|c| c.is_alphanumeric())
                                    .unwrap_or('#')
                                    .to_ascii_uppercase()
                                    .to_string();
                                let av_key = if is_me { "me" } else { member.jid.as_str() };
                                let av = self.avatar_widget(av_key, &m_init, 36.0);
                                (
                                    member.jid.clone(),
                                    resolved_name,
                                    phone_sub,
                                    member.is_admin || member.is_super_admin,
                                    av,
                                )
                            })
                            .collect()
                    })
                    .unwrap_or_default();
            let resolved_reaction_names: Vec<(String, String)> = inspected
                .map(|m| {
                    m.reactions
                        .iter()
                        .map(|r| {
                            let who = if r.sender_jid == "me" {
                                "You".to_string()
                            } else {
                                self.resolve_display_name(&r.sender_jid, &r.sender_jid)
                            };
                            (r.emoji.clone(), who)
                        })
                        .collect()
                })
                .unwrap_or_default();

            let invite_link = self.group_invite_links.get(key).map(String::as_str);
            let join_reqs: &[GroupJoinRequest] = self
                .group_join_requests
                .get(key)
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            let inspected_receipts: Vec<MessageReceiptEntry> = inspected
                .map(|m| self.store.list_message_receipts(m.id.as_str()))
                .unwrap_or_default();
            let resolved_receipts: Vec<right_drawer::ResolvedReceiptRow> = inspected_receipts
                .into_iter()
                .map(|r| {
                    let user = formatting::strip_jid_user(&r.participant_jid);
                    let display_name = self.resolve_display_name("", &r.participant_jid);
                    let av_key = if let Some((pn, _)) = self.contact_directory.get(user) {
                        if !pn.is_empty() {
                            format!("{pn}@s.whatsapp.net")
                        } else {
                            r.participant_jid.clone()
                        }
                    } else {
                        r.participant_jid.clone()
                    };
                    let init = display_name
                        .chars()
                        .find(|c| c.is_alphanumeric())
                        .unwrap_or('?')
                        .to_ascii_uppercase()
                        .to_string();
                    let avatar = self.avatar_widget(&av_key, &init, 40.0);
                    right_drawer::ResolvedReceiptRow {
                        display_name,
                        avatar,
                        status: r.status,
                        ts: r.ts,
                    }
                })
                .collect();
            let inspected_group_other_count = group_info
                .map(|g| g.participants.len().saturating_sub(1))
                .unwrap_or(0);
            let inspected_fallback_peer = (!key.ends_with("@g.us") && !key.is_empty()).then(|| {
                let av = self.avatar_widget(key, &initial, 40.0);
                (chat_title.clone(), av)
            });
            let contact_notes: Vec<ContactNote> = self.store.list_contact_notes(key);
            let sec_code = self.security_codes.get(key).map(String::as_str);
            let rep_msgs: &[ReportedGroupMessageItem] = self
                .group_reported_messages
                .get(key)
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            let drawer_raw = right_drawer::view_right_drawer(
                pal,
                target_dw,
                self.right_drawer,
                active_chat,
                chat_title,
                contact_subtitle,
                self.avatar_widget(key, &initial, 88.0),
                group_info,
                participant_rows,
                &self.participant_search,
                is_blocked,
                self.account_kind.is_business(),
                &self.labels,
                chat_lbls,
                self.media_gallery_tab,
                &self.gallery_messages,
                &self.media_handles,
                &self.chat_search_query,
                &self.messages,
                inspected,
                resolved_receipts,
                inspected_group_other_count,
                inspected_fallback_peer,
                resolved_reaction_names,
                invite_link,
                join_reqs,
                sec_code,
                contact_notes,
                &self.contact_note_draft,
                &self.member_label_draft,
                &self.group_subject_draft,
                &self.group_desc_draft,
                &self.group_add_phone_draft,
                rep_msgs,
                self.share_history_on_add,
                self.removed_groups.contains(key),
                self.motion_phase,
            );
            let blur_drawer = self.privacy_blur.enabled
                && !self.hovered_right_drawer
                && (self.privacy_blur.blur_contacts || self.privacy_blur.blur_messages);
            let drawer_el: Element<'_, UiMsg> = if blur_drawer {
                let veil = canvas_fx::soft_frosted_surface(pal.bg_list, pal.accent);
                stack![drawer_raw, veil]
                    .width(Length::Fixed(target_dw))
                    .height(Length::Fill)
                    .into()
            } else {
                drawer_raw
            };
            // Clip smoothly to `drawer_w` while keeping inner layout fixed at `target_dw` (zero text reflow!).
            let drawer_clipped = container(drawer_el)
                .width(Length::Fixed(drawer_w))
                .height(Length::Fill)
                .clip(true);
            let drawer_interactive: Element<'_, UiMsg> = mouse_area(drawer_clipped)
                .on_enter(UiMsg::HoverRightDrawer(true))
                .on_exit(UiMsg::HoverRightDrawer(false))
                .into();
            if drawer_inline {
                shell_row = row![shell_row, drawer_interactive]
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .into();
            } else {
                overlay_drawer = Some(drawer_interactive);
            }
        }

        // Floating overlay stack
        let mut layers: Vec<Element<'_, UiMsg>> = vec![shell_row];

        if let Some(od) = overlay_drawer {
            layers.push(overlays::backdrop_layer(
                pal.bg_scrim,
                UiMsg::SetRightDrawer(RightDrawerMode::Closed),
            ));
            layers.push(
                row![horizontal_space(), od]
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .into(),
            );
        }

        if let Some(call_hud) = overlays::view_call_hud_overlay(
            pal,
            self.incoming_call.as_ref(),
            self.active_call.as_ref(),
            self.remote_call_video.as_ref(),
            self.local_call_video.as_ref(),
            self.call_hud_minimized,
            self.call_pip_pos,
            now_unix_secs(),
            self.motion_phase,
        ) {
            layers.push(call_hud);
        }
        if self.video_pip_detached {
            if let Some(ref vp) = self.active_video_player {
                layers.push(overlays::view_video_pip_overlay(pal, vp));
            }
        }
        if self.show_privacy_blur_menu {
            layers.push(overlays::backdrop_layer(Color::TRANSPARENT, UiMsg::DismissOverlays));
            layers.push(overlays::view_privacy_blur_popover(pal, self.privacy_blur));
        }

        if self.menu_anim > 0.02 {
            layers.push(overlays::backdrop_layer(Color::TRANSPARENT, UiMsg::DismissOverlays));
            layers.push(overlays::view_chat_list_menu_overlay(
                pal,
                &self.account_kind,
                self.menu_anim,
            ));
        }
        if self.header_menu_anim > 0.02 {
            let active_chat = self
                .selected_jid
                .as_ref()
                .and_then(|j| self.chats.iter().find(|c| &c.jid == j));
            layers.push(overlays::backdrop_layer(Color::TRANSPARENT, UiMsg::DismissOverlays));
            layers.push(overlays::view_header_menu_overlay(
                pal,
                active_chat,
                self.header_menu_anim,
            ));
        }
        let composer_anchor_left = if is_compact {
            12.0
        } else {
            (62.0 + sidebar_w + 12.0).min((self.win_w - 360.0).max(12.0))
        };
        if self.attach_anim > 0.02 {
            layers.push(overlays::backdrop_layer(Color::TRANSPARENT, UiMsg::DismissOverlays));
            layers.push(
                container(overlays::view_attach_menu_overlay(
                    pal,
                    &self.account_kind,
                    self.attach_anim,
                ))
                .padding(iced::Padding {
                    top: 0.0,
                    right: 0.0,
                    bottom: 62.0,
                    left: composer_anchor_left,
                })
                .into(),
            );
        }
        if self.picker_anim > 0.02 {
            layers.push(overlays::backdrop_layer(Color::TRANSPARENT, UiMsg::DismissOverlays));
            layers.push(
                container(overlays::view_picker_overlay(
                    pal,
                    self.picker_mode,
                    &self.picker_search,
                    self.emoji_category,
                    self.emoji_skin_tone,
                    &self.settings.recent_emojis,
                    self.reacting_to_msg.as_ref(),
                    self.gifs_loading,
                    self.settings.tenor_gifs_enabled,
                    &self.gif_results,
                    self.gif_error.as_deref(),
                    &self.local_stickers,
                    &self.sticker_pack_draft,
                    self.picker_anim,
                ))
                .padding(iced::Padding {
                    top: 0.0,
                    right: 0.0,
                    bottom: 62.0,
                    left: composer_anchor_left,
                })
                .into(),
            );
        }
        let (win_w, win_h) = last_window_size();
        if let Some((cjid, ax, ay)) = &self.chat_context_menu_jid {
            if let Some(chat_row) = self.chats.iter().find(|c| &c.jid == cjid) {
                layers.push(overlays::backdrop_layer(Color::TRANSPARENT, UiMsg::DismissOverlays));
                layers.push(overlays::view_chat_context_menu_overlay(
                    pal, chat_row, *ax, *ay, win_w, win_h,
                ));
            }
        }
        if let Some((ax, ay)) = self.chat_area_context_pos {
            layers.push(overlays::backdrop_layer(Color::TRANSPARENT, UiMsg::DismissOverlays));
            layers.push(overlays::view_chat_area_context_menu_overlay(
                pal, ax, ay, win_w, win_h,
            ));
        }
        if let Some((mid, ax, ay)) = &self.action_menu_msg {
            if let Some(msg_row) = self.messages.iter().find(|m| &m.id == mid) {
                let sticker_is_fav = msg_row
                    .media
                    .as_ref()
                    .filter(|a| a.kind == MediaKind::Sticker)
                    .and_then(|a| a.local_path.as_deref().or(a.thumb_path.as_deref()))
                    .and_then(|p| std::fs::read(p).ok())
                    .map(|b| sha256_hex(&b))
                    .is_some_and(|sha| self.local_stickers.iter().any(|s| s.sha256 == sha));
                layers.push(overlays::backdrop_layer(Color::TRANSPARENT, UiMsg::DismissOverlays));
                layers.push(overlays::view_message_actions_overlay(
                    pal,
                    msg_row,
                    sticker_is_fav,
                    self.account_kind.is_business(),
                    &self.labels,
                    *ax,
                    *ay,
                    win_w,
                    win_h,
                ));
            }
        }
        if self.inline_modal != InlineModal::None {
            let schedule_preview = self.composer.text().trim().to_string();
            let scheduled_for_chat: Vec<ScheduledMessage> = self
                .selected_jid
                .as_ref()
                .map(|j| {
                    self.scheduled_messages
                        .iter()
                        .filter(|s| s.chat_jid == j.as_str())
                        .cloned()
                        .collect()
                })
                .unwrap_or_default();
            layers.push(overlays::backdrop_layer(pal.bg_scrim, UiMsg::DismissOverlays));
            layers.push(overlays::view_modal_overlay(
                pal,
                self.inline_modal,
                &self.chats,
                &self.poll_question,
                &self.poll_options,
                self.poll_multi,
                &self.event_title,
                &self.event_desc,
                &self.event_loc,
                &self.event_time,
                &self.contact_name_draft,
                &self.contact_phone_draft,
                &self.loc_name_draft,
                &self.loc_addr_draft,
                &self.loc_lat_draft,
                &self.loc_lng_draft,
                &self.new_group_subject,
                &self.new_group_phones,
                &self.schedule_mins_draft,
                schedule_preview,
                scheduled_for_chat,
            ));
        }
        if !self.pending_attachments.is_empty() {
            layers.push(overlays::view_media_composer_overlay(
                pal,
                &self.pending_attachments,
                self.active_pending_idx,
                self.active_edit_tool,
            ));
        }
        if self.file_drag_hovering {
            layers.push(overlays::view_file_dropzone_overlay(
                pal,
                self.pending_attachments.len(),
            ));
        }
        if self.show_account_switcher {
            layers.push(overlays::backdrop_layer(Color::TRANSPARENT, UiMsg::ToggleAccountSwitcher));
            layers.push(overlays::view_account_switcher_overlay(
                pal,
                &self.account_registry,
                &self.new_account_draft,
            ));
        }
        if let Some(story_idx) = self.story_viewer_idx {
            layers.push(overlays::view_status_story_overlay(
                pal,
                &self.status_updates,
                story_idx,
                self.story_progress,
                self.story_paused,
                &self.status_reply_draft,
                &self.media_handles,
                self.story_video_player.as_ref().and_then(|v| v.current_handle()),
            ));
        }
        if let Some(st) = &self.sticker_preview {
            let is_fav = self.local_stickers.iter().any(|s| s.sha256 == st.sha256)
                || self.synced_fav_stickers.contains(&st.sha256);
            layers.push(overlays::backdrop_layer(pal.bg_scrim, UiMsg::CloseStickerPreview));
            layers.push(overlays::view_sticker_preview_overlay(pal, st, is_fav));
        }
        if let Some(lb) = &self.lightbox {
            let gallery = self.lightbox_media_list();
            let pos = gallery.iter().position(|g| g.source_path == lb.source_path);
            let has_prev = pos.is_some_and(|i| i > 0);
            let has_next = pos.is_some_and(|i| i + 1 < gallery.len());
            let sender_init = lb
                .sender_name
                .chars()
                .find(|c| c.is_alphanumeric())
                .unwrap_or('#')
                .to_ascii_uppercase()
                .to_string();
            let sender_av = self.avatar_widget(&lb.sender_key, &sender_init, 36.0);
            let gallery_thumbs: Vec<(usize, Option<image::Handle>, bool, Option<String>)> = gallery
                .iter()
                .enumerate()
                .map(|(i, item)| {
                    let h = item
                        .thumb_path
                        .as_ref()
                        .and_then(|tp| self.media_handles.get(tp).cloned());
                    (i, h, pos == Some(i), item.vid_badge.clone())
                })
                .collect();
            layers.push(overlays::view_lightbox_overlay(
                pal,
                lb,
                sender_av,
                gallery_thumbs,
                self.active_video_player.as_ref(),
                has_prev,
                has_next,
                self.lightbox_anim,
            ));
        }
        if let Some(fp) = &self.file_preview {
            let sender_init = fp
                .sender_name
                .chars()
                .find(|c| c.is_alphanumeric())
                .unwrap_or('#')
                .to_ascii_uppercase()
                .to_string();
            let sender_av = self.avatar_widget(&fp.sender_key, &sender_init, 34.0);
            layers.push(overlays::view_file_preview_overlay(
                pal,
                fp,
                sender_av,
                self.motion_phase,
            ));
        }

        stack(layers)
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    }

    fn view_chats_sidebar(&self, pal: Palette, status_label: String) -> Element<'_, UiMsg> {
        let q_lower = self.search_query.to_lowercase();
        let unread_chat_count = self.chats.iter().filter(|c| !c.archived && c.unread > 0).count();
        let archived_count = self.chats.iter().filter(|c| c.archived).count();

        let list_body: Element<'_, UiMsg> = if self.global_search_mode {
            let filter_bar = row![
                gsearch_pill(pal, "All", SearchMediaFilter::All, self.global_search_filter),
                gsearch_pill(pal, "Photos", SearchMediaFilter::Photos, self.global_search_filter),
                gsearch_pill(pal, "Videos", SearchMediaFilter::Videos, self.global_search_filter),
                gsearch_pill(pal, "Links", SearchMediaFilter::Links, self.global_search_filter),
                gsearch_pill(pal, "Docs", SearchMediaFilter::Documents, self.global_search_filter),
                gsearch_pill(pal, "Audio", SearchMediaFilter::Audio, self.global_search_filter),
                gsearch_pill(pal, "Polls", SearchMediaFilter::Polls, self.global_search_filter),
            ]
            .spacing(4)
            .wrap();
            let mut col = column![container(filter_bar).padding([2, 8])].spacing(6);
            if self.global_search_results.is_empty() {
                col = col.push(
                    container(text("No messages matched your global search.").size(12).color(pal.text_muted))
                        .padding(14),
                );
            } else {
                for m in &self.global_search_results {
                    let jid = m.chat_jid.clone();
                    let prev = if m.body.is_empty() {
                        m.media
                            .as_ref()
                            .map(|a| a.sidebar_preview(""))
                            .unwrap_or_else(|| "Media".to_string())
                    } else {
                        truncate_single_line(&m.body, 42)
                    };
                    col = col.push(
                        button(
                            column![
                                row![
                                    text(clean_display_name(&m.sender, m.chat_jid.as_str()))
                                        .size(12)
                                        .color(pal.accent),
                                    horizontal_space(),
                                    text(formatting::format_chat_list_time(m.ts))
                                        .size(10)
                                        .color(pal.text_muted),
                                ],
                                text(prev).size(12).color(pal.text_primary),
                            ]
                            .spacing(3),
                        )
                        .width(Length::Fill)
                        .padding([8, 10])
                        .style(move |t, s| wa_ghost_button(pal, t, s))
                        .on_press(UiMsg::SelectChat(jid)),
                    );
                }
            }
            col.padding(6).into()
        } else {
            let visible_chats: Vec<&ChatRow> = self
                .chats
                .iter()
                .filter(|c| c.archived == self.show_archived_chats)
                .filter(|c| match self.chat_filter {
                    ChatFilter::All => true,
                    ChatFilter::Unread => c.unread > 0,
                    ChatFilter::Favorites => c.favorite,
                    ChatFilter::Groups => c.jid.as_str().ends_with("@g.us"),
                })
                .filter(|c| {
                    if let Some(lid) = &self.active_label_filter {
                        self.chat_labels
                            .get(c.jid.as_str())
                            .is_some_and(|v| v.iter().any(|x| x == lid))
                    } else {
                        true
                    }
                })
                .filter(|c| {
                    if let Some(cid) = &self.active_custom_list {
                        self.custom_lists
                            .iter()
                            .find(|l| &l.id == cid)
                            .is_some_and(|l| l.chat_jids.iter().any(|j| j == c.jid.as_str()))
                    } else {
                        true
                    }
                })
                .filter(|c| {
                    q_lower.is_empty()
                        || c.name.to_lowercase().contains(&q_lower)
                        || c.jid.as_str().to_lowercase().contains(&q_lower)
                        || c.last_preview.to_lowercase().contains(&q_lower)
                })
                .collect();

            let mut col = column![].spacing(2).padding(6);

            if archived_count > 0 {
                col = col.push(
                    button(
                        row![
                            icons::icon(icons::ARCHIVE, 16.0, pal.accent),
                            text(if self.show_archived_chats {
                                "Back to active chats".to_string()
                            } else {
                                format!("Archived ({archived_count})")
                            })
                            .size(13)
                            .color(pal.text_primary),
                        ]
                        .align_y(Alignment::Center)
                        .spacing(12),
                    )
                    .width(Length::Fill)
                    .padding([9, 12])
                    .style(move |t, s| wa_ghost_button(pal, t, s))
                    .on_press(UiMsg::ToggleArchivedView),
                );
            }

            if visible_chats.is_empty() {
                col = col.push(
                    container(
                        column![
                            text("No chats found").size(14).color(pal.text_primary),
                            text("Click '+' to start a chat by phone number.")
                                .size(12)
                                .color(pal.text_muted),
                        ]
                        .spacing(6),
                    )
                    .padding(20),
                );
            } else {
                // Windowed virtualization for large chat lists (>60 rows): render only visible viewport + overscan
                const CHAT_ROW_EST_H: f32 = 66.0;
                let total_chats = visible_chats.len();
                let (chat_start, chat_end) = if total_chats > 60 {
                    let first = ((self.chat_list_scroll_y / CHAT_ROW_EST_H).floor() as usize)
                        .saturating_sub(10);
                    let vis_rows = ((self.chat_list_viewport_h / CHAT_ROW_EST_H).ceil() as usize) + 22;
                    let end = (first + vis_rows).min(total_chats);
                    (first.min(end), end)
                } else {
                    (0, total_chats)
                };
                if chat_start > 0 {
                    col = col.push(
                        container(text(""))
                            .width(Length::Fill)
                            .height(Length::Fixed(chat_start as f32 * CHAT_ROW_EST_H)),
                    );
                }
                for c in &visible_chats[chat_start..chat_end] {
                    let jid = c.jid.clone();
                    let is_selected = self.selected_jid.as_ref() == Some(&c.jid);
                    let display = self.resolve_display_name(&c.name, c.jid.as_str());
                    let initial = display
                        .chars()
                        .find(|ch| ch.is_alphanumeric())
                        .unwrap_or('#')
                        .to_ascii_uppercase()
                        .to_string();
                    let avatar = self.avatar_widget(c.jid.as_str(), &initial, 44.0);

                    let ts_str = formatting::format_chat_list_time(c.last_ts);
                    let title_row = row![
                        text(truncate_single_line(&display, 22))
                            .size(14)
                            .font(iced::Font {
                                weight: iced::font::Weight::Medium,
                                ..iced::Font::DEFAULT
                            })
                            .shaping(text::Shaping::Advanced)
                            .color(pal.text_primary),
                        horizontal_space(),
                        text(ts_str)
                            .size(11)
                            .color(if c.unread > 0 { pal.accent } else { pal.text_muted }),
                    ]
                    .align_y(Alignment::Center)
                    .spacing(6);

                    // Live typing / draft / outgoing tick + preview line
                    let now_ts = now_unix_secs();
                    let presence = self.presence_by_jid.get(c.jid.as_str());
                    let mut sub_row = row![].align_y(Alignment::Center).spacing(5);
                    if let Some(p) = presence.filter(|p| {
                        p.activity != ChatActivityKind::Idle
                            && p.activity_updated_at
                                .is_some_and(|ts| now_ts.saturating_sub(ts) < TYPING_EXPIRY_SECS)
                    }) {
                        let txt = if c.jid.as_str().ends_with("@g.us") {
                            let who = p.activity_sender.as_deref().unwrap_or("Someone");
                            match p.activity {
                                ChatActivityKind::Typing => format!("{who} is typing..."),
                                ChatActivityKind::RecordingAudio => {
                                    format!("{who} is recording audio...")
                                }
                                ChatActivityKind::Idle => String::new(),
                            }
                        } else {
                            match p.activity {
                                ChatActivityKind::Typing => "typing...".to_string(),
                                ChatActivityKind::RecordingAudio => "recording audio...".to_string(),
                                ChatActivityKind::Idle => String::new(),
                            }
                        };
                        sub_row = sub_row.push(text(txt).size(12).color(pal.accent));
                    } else if let Some(draft) = self.chat_drafts.get(c.jid.as_str()) {
                        sub_row = sub_row
                            .push(text("Draft:").size(12).color(pal.accent))
                            .push(
                                text(truncate_single_line(draft, 26))
                                    .size(12)
                                    .color(pal.text_muted),
                            );
                    } else {
                        if c.last_from_me {
                            sub_row = sub_row.push(message_view::render_status_tick(
                                pal,
                                c.last_status,
                                13.0,
                            ));
                        }
                        let preview_resolved = if c.last_preview.trim().is_empty() {
                            if c.jid.as_str().ends_with("@g.us") {
                                "Group chat".to_string()
                            } else {
                                "No messages yet".to_string()
                            }
                        } else {
                            formatting::strip_mention_markers(
                                &self.resolve_message_body(&c.last_preview),
                            )
                        };
                        sub_row = sub_row.push(
                            text(truncate_single_line(&preview_resolved, 28))
                                .size(12)
                                .shaping(text::Shaping::Advanced)
                                .color(pal.text_muted),
                        );
                    }

                    sub_row = sub_row.push(horizontal_space());
                    if let Some(lids) = self.chat_labels.get(c.jid.as_str()) {
                        for lid in lids.iter().take(2) {
                            if let Some(lbl) = self.labels.iter().find(|l| &l.id == lid) {
                                sub_row = sub_row.push(icons::icon(
                                    icons::LABEL_TAG,
                                    11.0,
                                    label_color(lbl.color),
                                ));
                            }
                        }
                    }
                    if c.muted_until > 0 {
                        sub_row = sub_row.push(icons::icon(icons::MUTE, 12.0, pal.text_muted));
                    }
                    if c.pinned {
                        sub_row = sub_row.push(icons::icon(icons::PIN, 12.0, pal.text_muted));
                    }
                    if c.unread > 0 {
                        sub_row = sub_row.push(
                            container(text(c.unread.to_string()).size(11).color(pal.on_accent))
                                .padding([1, 6])
                                .style(move |_| container::Style {
                                    background: Some(Background::Color(pal.accent)),
                                    border: Border {
                                        radius: 10.0.into(),
                                        ..Default::default()
                                    },
                                    ..Default::default()
                                }),
                        );
                    }

                    let jid_ctx = jid.clone();
                    let jid_enter = jid.clone();
                    let jid_exit = jid.clone();
                    let is_row_hovered = self.hovered_chat_row.as_ref() == Some(&jid);
                    let blur_row_contact = self.privacy_blur.enabled
                        && self.privacy_blur.blur_contacts
                        && !is_row_hovered;
                    let blur_row_preview = self.privacy_blur.enabled
                        && self.privacy_blur.blur_previews
                        && !is_row_hovered;
                    let blur_sigma = self.privacy_blur.strength.sigma_px();
                    let avatar_slot: Element<'_, UiMsg> = if blur_row_contact {
                        self.avatar_widget_blurred(c.jid.as_str(), &initial, 44.0, true)
                    } else {
                        avatar
                    };
                    let title_slot: Element<'_, UiMsg> = if blur_row_contact {
                        row![
                            canvas_fx::gaussian_blurred_line(
                                &truncate_single_line(&display, 22),
                                pal.text_primary,
                                14.0,
                                blur_sigma,
                            ),
                            text(formatting::format_chat_list_time(c.last_ts))
                                .size(11)
                                .color(if c.unread > 0 { pal.accent } else { pal.text_muted }),
                        ]
                        .align_y(Alignment::Center)
                        .spacing(6)
                        .width(Length::Fill)
                        .into()
                    } else {
                        title_row.into()
                    };
                    let sub_slot: Element<'_, UiMsg> = if blur_row_preview {
                        let blur_preview_src = if c.last_preview.trim().is_empty() {
                            "Message preview".to_string()
                        } else {
                            truncate_single_line(&c.last_preview, 28)
                        };
                        let mut blurred_sub = row![
                            canvas_fx::gaussian_blurred_line(
                                &blur_preview_src,
                                pal.text_muted,
                                12.0,
                                blur_sigma,
                            ),
                        ]
                        .align_y(Alignment::Center)
                        .spacing(5)
                        .width(Length::Fill);
                        if c.unread > 0 {
                            blurred_sub = blurred_sub.push(
                                container(text(c.unread.to_string()).size(11).color(pal.on_accent))
                                    .padding([1, 6])
                                    .style(move |_| container::Style {
                                        background: Some(Background::Color(pal.accent)),
                                        border: Border {
                                            radius: 10.0.into(),
                                            ..Default::default()
                                        },
                                        ..Default::default()
                                    }),
                            );
                        }
                        blurred_sub.into()
                    } else {
                        sub_row.into()
                    };
                    let row_btn = button(
                        row![
                            avatar_slot,
                            column![title_slot, sub_slot].spacing(4).width(Length::Fill),
                        ]
                        .align_y(Alignment::Center)
                        .spacing(12),
                    )
                    .width(Length::Fill)
                    .padding([9, 10])
                    .style(move |_theme, status| {
                        let bg = if is_selected {
                            pal.bg_hover
                        } else if matches!(status, button::Status::Hovered) {
                            pal.bg_chrome
                        } else {
                            pal.bg_list
                        };
                        button::Style {
                            background: Some(Background::Color(bg)),
                            text_color: pal.text_primary,
                            border: Border {
                                radius: 10.0.into(),
                                ..Default::default()
                            },
                            ..Default::default()
                        }
                    })
                    .on_press(UiMsg::SelectChat(jid));
                    col = col.push(
                        mouse_area(row_btn)
                            .on_enter(UiMsg::HoverChatRow(jid_enter))
                            .on_exit(UiMsg::LeaveChatRow(jid_exit))
                            .on_right_press(UiMsg::OpenChatContextMenu(jid_ctx)),
                    );
                }
                let tail_chats = total_chats.saturating_sub(chat_end);
                if tail_chats > 0 {
                    col = col.push(
                        container(text(""))
                            .width(Length::Fill)
                            .height(Length::Fixed(tail_chats as f32 * CHAT_ROW_EST_H)),
                    );
                }
            }
            col.into()
        };

        let mut filter_row = row![
            filter_pill(pal, "All", ChatFilter::All, self.chat_filter),
            filter_pill(
                pal,
                if unread_chat_count > 0 {
                    format!("Unread {unread_chat_count}")
                } else {
                    "Unread".to_string()
                },
                ChatFilter::Unread,
                self.chat_filter
            ),
            filter_pill(pal, "Favorites", ChatFilter::Favorites, self.chat_filter),
            filter_pill(pal, "Groups", ChatFilter::Groups, self.chat_filter),
        ]
        .spacing(5);

        for cl in self.custom_lists.iter().take(4) {
            let cid = cl.id.clone();
            let active = self.active_custom_list.as_deref() == Some(cl.id.as_str());
            filter_row = filter_row.push(
                button(
                    text(&cl.name)
                        .size(11)
                        .color(if active { pal.on_accent } else { pal.text_muted }),
                )
                .padding([4, 10])
                .style(move |_t, s| button::Style {
                    background: Some(Background::Color(if active {
                        pal.accent
                    } else if matches!(s, button::Status::Hovered) {
                        pal.bg_hover
                    } else {
                        pal.bg_chrome
                    })),
                    text_color: if active { pal.on_accent } else { pal.text_muted },
                    border: Border { radius: 14.0.into(), ..Default::default() },
                    ..Default::default()
                })
                .on_press(UiMsg::SelectCustomList(if active { None } else { Some(cid) })),
            );
        }
        filter_row = filter_row.push(
            button(icons::icon(icons::PLUS, 12.0, pal.text_muted))
                .padding([4, 7])
                .style(move |t, s| wa_ghost_button(pal, t, s))
                .on_press(UiMsg::ToggleNewCustomListInput),
        );
        if let Some(active_cid) = self.active_custom_list.clone() {
            filter_row = filter_row.push(
                button(text("Del list").size(10).color(pal.danger))
                    .padding([4, 7])
                    .style(move |t, s| wa_ghost_button(pal, t, s))
                    .on_press(UiMsg::DeleteCustomList(active_cid)),
            );
        }
        if self.custom_lists.len() > 1 {
            filter_row = filter_row.push(
                button(text("Order").size(10).color(pal.text_muted))
                    .padding([4, 7])
                    .style(move |t, s| wa_ghost_button(pal, t, s))
                    .on_press(UiMsg::ReorderCustomLists),
            );
        }

        if let Some(lid) = &self.active_label_filter {
            if let Some(lbl) = self.labels.iter().find(|l| &l.id == lid) {
                filter_row = filter_row.push(
                    button(text(format!("{} x", lbl.name)).size(11).color(pal.on_accent))
                        .padding([4, 9])
                        .style(move |t, s| wa_primary_button(pal, t, s))
                        .on_press(UiMsg::FilterByLabel(None)),
                );
            }
        }

        let mut sidebar_col = column![
            container(
                row![
                    column![
                        text("Chats").size(20).color(pal.text_primary),
                        text(status_label).size(11).color(pal.accent),
                    ]
                    .spacing(2),
                    horizontal_space(),
                    button(icons::icon(
                        icons::SEARCH,
                        16.0,
                        if self.global_search_mode { pal.accent } else { pal.text_muted },
                    ))
                    .padding(8)
                    .style(move |t, s| wa_ghost_button(pal, t, s))
                    .on_press(UiMsg::ToggleGlobalSearch),
                    button(icons::icon(icons::MORE_VERT, 18.0, pal.text_primary))
                        .padding(8)
                        .style(move |t, s| wa_ghost_button(pal, t, s))
                        .on_press(UiMsg::ToggleChatMenu),
                    button(
                        container(icons::icon(icons::NEW_CHAT, 16.0, pal.on_accent))
                            .center_x(32)
                            .center_y(32),
                    )
                    .padding(0)
                    .style(move |_theme, status| button::Style {
                        background: Some(Background::Color(
                            if matches!(status, button::Status::Hovered) {
                                pal.accent
                            } else {
                                pal.text_primary
                            },
                        )),
                        text_color: pal.on_accent,
                        border: Border {
                            radius: 16.0.into(),
                            ..Default::default()
                        },
                        ..Default::default()
                    })
                    .on_press(UiMsg::ToggleNewChat),
                ]
                .spacing(4)
                .align_y(Alignment::Center),
            )
            .padding([12, 14]),
            container(
                container(
                    row![
                        icons::icon(icons::SEARCH, 15.0, pal.text_muted),
                        text_input(
                            if self.global_search_mode {
                                "Search all messages..."
                            } else {
                                "Search or start a new chat"
                            },
                            &self.search_query
                        )
                        .on_input(UiMsg::SearchChanged)
                        .padding(8)
                        .style(move |t, s| wa_pill_input_style(pal, t, s)),
                    ]
                    .align_y(Alignment::Center)
                    .spacing(6)
                    .padding([0, 10]),
                )
                .style(move |_| container::Style {
                    background: Some(Background::Color(pal.bg_chrome)),
                    border: Border {
                        color: pal.border_subtle,
                        width: 1.0,
                        radius: 20.0.into(),
                    },
                    ..Default::default()
                }),
            )
            .padding([0, 12]),
            container(filter_row.wrap()).padding([0, 12]),
        ]
        .spacing(8);

        if self.show_new_custom_list {
            sidebar_col = sidebar_col.push(
                container(
                    row![
                        text_input("New list name (e.g. VIP, Work)...", &self.new_custom_list_draft)
                            .on_input(UiMsg::NewCustomListDraftChanged)
                            .on_submit(UiMsg::CreateCustomList)
                            .padding(6)
                            .size(12)
                            .style(move |t, s| wa_input_style(pal, t, s)),
                        button(text("Add").size(11).color(pal.on_accent))
                            .padding([6, 10])
                            .style(move |t, s| wa_primary_button(pal, t, s))
                            .on_press(UiMsg::CreateCustomList),
                    ]
                    .align_y(Alignment::Center)
                    .spacing(6),
                )
                .padding([0, 12]),
            );
        }

        sidebar_col = sidebar_col.push(
            scrollable(list_body)
                .on_scroll(UiMsg::ChatListScrolled)
                .height(Length::Fill),
        );

        container(sidebar_col)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |_| solid_panel(pal.bg_list, pal.border_subtle, 1.0))
            .into()
    }

    /// Dedicated WhatsApp-style "New chat" left drawer with contact directory, New Group,
    /// Message Yourself, and phone lookup via `is_on_whatsapp`.
    fn view_new_chat_sidebar(&self, pal: Palette) -> Element<'_, UiMsg> {
        let q_raw = self.new_chat_search.trim();
        let q_lower = q_raw.to_lowercase();
        let digits: String = q_raw.chars().filter(|c| c.is_ascii_digit()).collect();

        let header = container(
            row![
                button(icons::icon(icons::ARROW_LEFT, 18.0, pal.text_primary))
                    .padding(6)
                    .style(move |t, s| wa_ghost_button(pal, t, s))
                    .on_press(UiMsg::ToggleNewChat),
                text("New chat").size(19).color(pal.text_primary),
            ]
            .align_y(Alignment::Center)
            .spacing(12),
        )
        .padding([14, 14]);

        let search_bar = container(
            container(
                row![
                    icons::icon(icons::SEARCH, 15.0, pal.text_muted),
                    text_input("Search name or phone number", &self.new_chat_search)
                        .on_input(UiMsg::NewChatSearchChanged)
                        .on_submit(UiMsg::StartNewChat)
                        .padding(8)
                        .style(move |t, s| wa_pill_input_style(pal, t, s)),
                ]
                .align_y(Alignment::Center)
                .spacing(6)
                .padding([0, 10]),
            )
            .style(move |_| container::Style {
                background: Some(Background::Color(pal.bg_chrome)),
                border: Border {
                    color: pal.border_subtle,
                    width: 1.0,
                    radius: 20.0.into(),
                },
                ..Default::default()
            }),
        )
        .padding([0, 12]);

        let mut list = column![].spacing(4).padding([4, 10]);

        // Action rows matching WhatsApp Web
        list = list.push(
            button(
                row![
                    container(icons::icon(icons::COMMUNITIES, 18.0, pal.on_accent))
                        .center_x(Length::Fixed(40.0))
                        .center_y(Length::Fixed(40.0))
                        .style(move |_| container::Style {
                            background: Some(Background::Color(pal.accent)),
                            border: Border {
                                radius: 20.0.into(),
                                ..Default::default()
                            },
                            ..Default::default()
                        }),
                    text("New group").size(14).color(pal.text_primary),
                ]
                .align_y(Alignment::Center)
                .spacing(12),
            )
            .width(Length::Fill)
            .padding([8, 10])
            .style(move |t, s| wa_ghost_button(pal, t, s))
            .on_press(UiMsg::OpenInlineModal(InlineModal::NewGroup)),
        );

        list = list.push(
            button(
                row![
                    container(icons::icon(icons::CHANNELS, 18.0, pal.on_accent))
                        .center_x(Length::Fixed(40.0))
                        .center_y(Length::Fixed(40.0))
                        .style(move |_| container::Style {
                            background: Some(Background::Color(pal.accent)),
                            border: Border {
                                radius: 20.0.into(),
                                ..Default::default()
                            },
                            ..Default::default()
                        }),
                    text("New community").size(14).color(pal.text_primary),
                ]
                .align_y(Alignment::Center)
                .spacing(12),
            )
            .width(Length::Fill)
            .padding([8, 10])
            .style(move |t, s| wa_ghost_button(pal, t, s))
            .on_press(UiMsg::SelectTab(SidebarTab::Communities)),
        );

        if let Some(own) = &self.own_jid {
            let own_bare = format!(
                "{}@s.whatsapp.net",
                own.split('@').next().unwrap_or(own).split(':').next().unwrap_or(own)
            );
            let my_label = if self.push_name.is_empty() {
                "Message yourself (You)".to_string()
            } else {
                format!("{} (You)", self.push_name)
            };
            list = list.push(
                button(
                    row![
                        self.avatar_widget("me", "ME", 40.0),
                        column![
                            text(my_label)
                                .size(14)
                                .shaping(text::Shaping::Advanced)
                                .color(pal.text_primary),
                            text("Message yourself").size(12).color(pal.text_muted),
                        ]
                        .spacing(2),
                    ]
                    .align_y(Alignment::Center)
                    .spacing(12),
                )
                .width(Length::Fill)
                .padding([8, 10])
                .style(move |t, s| wa_ghost_button(pal, t, s))
                .on_press(UiMsg::SelectChat(Jid::new(own_bare))),
            );
        }

        // Direct phone number open + live WhatsApp registration verification
        list = list.push(
            container(
                column![
                    row![
                        text_input("Join group by invite link/code...", &self.join_group_invite_draft)
                            .on_input(UiMsg::JoinGroupInviteDraftChanged)
                            .on_submit(UiMsg::SubmitJoinGroupInvite)
                            .padding(6)
                            .size(12),
                        button(text("Join").size(11).color(pal.on_accent))
                            .padding([6, 10])
                            .style(move |t, s| wa_primary_button(pal, t, s))
                            .on_press(UiMsg::SubmitJoinGroupInvite),
                        button(text("Preview").size(11).color(pal.accent))
                            .padding([6, 9])
                            .style(move |t, s| wa_ghost_button(pal, t, s))
                            .on_press(UiMsg::PreviewGroupInvite),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                    row![
                        text_input("Lookup @username...", &self.username_lookup_draft)
                            .on_input(UiMsg::UsernameLookupDraftChanged)
                            .on_submit(UiMsg::SubmitUsernameLookup)
                            .padding(6)
                            .size(12),
                        button(text("Find").size(11).color(pal.accent))
                            .padding([6, 10])
                            .style(move |t, s| wa_ghost_button(pal, t, s))
                            .on_press(UiMsg::SubmitUsernameLookup),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                    button(
                        row![
                            icons::icon(icons::BOT_AI, 16.0, pal.accent),
                            text(if self.bots.is_empty() {
                                "Load Meta AI & Official Bots".to_string()
                            } else {
                                format!("Official Bots ({})", self.bots.len())
                            })
                            .size(12)
                            .color(pal.text_primary),
                        ]
                        .align_y(Alignment::Center)
                        .spacing(8),
                    )
                    .width(Length::Fill)
                    .padding([6, 8])
                    .style(move |t, s| wa_ghost_button(pal, t, s))
                    .on_press(UiMsg::LoadBotsDirectory),
                ]
                .spacing(6),
            )
            .padding([6, 6]),
        );
        for bot in self.bots.iter().take(6) {
            let bjid = Jid::new(bot.jid.clone());
            list = list.push(
                button(
                    row![
                        icons::icon(icons::BOT_AI, 16.0, pal.accent),
                        text(&bot.name).size(13).color(pal.text_primary),
                    ]
                    .align_y(Alignment::Center)
                    .spacing(10),
                )
                .width(Length::Fill)
                .padding([6, 10])
                .style(move |t, s| wa_ghost_button(pal, t, s))
                .on_press(UiMsg::SelectChat(bjid)),
            );
        }

        if digits.len() >= 7 {
            let formatted = format_e164_digits(&digits);
            let check_badge = match &self.phone_check_status {
                Some((p, true, _)) if p == &digits => Some(("Registered on WhatsApp", pal.accent)),
                Some((p, false, _)) if p == &digits => Some(("Not found on WhatsApp", pal.danger)),
                _ => None,
            };
            let mut phone_col = column![
                row![
                    text(format!("Start chat with {formatted}"))
                        .size(13)
                        .color(pal.text_primary),
                    horizontal_space(),
                    button(text("Verify").size(11).color(pal.accent))
                        .padding([4, 8])
                        .style(move |t, s| wa_ghost_button(pal, t, s))
                        .on_press(UiMsg::CheckNewChatPhone),
                    button(text("Chat").size(11).color(pal.on_accent))
                        .padding([5, 11])
                        .style(move |t, s| wa_primary_button(pal, t, s))
                        .on_press(UiMsg::StartNewChat),
                ]
                .align_y(Alignment::Center)
                .spacing(6),
            ]
            .spacing(4);
            if let Some((msg, col)) = check_badge {
                phone_col = phone_col.push(text(msg).size(11).color(col));
            }
            list = list.push(
                container(phone_col)
                    .width(Length::Fill)
                    .padding([10, 12])
                    .style(move |_| container::Style {
                        background: Some(Background::Color(pal.bg_chrome)),
                        border: Border {
                            color: pal.border_subtle,
                            width: 1.0,
                            radius: 10.0.into(),
                        },
                        ..Default::default()
                    }),
            );
        }

        // Deduplicated alphabetical Contacts on WhatsApp built from contact_directory + chats
        let mut contacts: HashMap<String, (String, String)> = HashMap::new();
        for c in &self.chats {
            if !c.jid.as_str().ends_with("@g.us") && !c.jid.as_str().ends_with("@newsletter") {
                let name = self.resolve_display_name(&c.name, c.jid.as_str());
                let sub = self.resolve_phone_subtitle(c.jid.as_str());
                contacts.insert(c.jid.as_str().to_string(), (name, sub));
            }
        }
        for (key, (pn, dir_name)) in &self.contact_directory {
            let target_digits = if !pn.is_empty() { pn } else { key };
            if target_digits.chars().all(|c| c.is_ascii_digit()) && target_digits.len() >= 8 && target_digits.len() <= 15 {
                let jid_str = format!("{target_digits}@s.whatsapp.net");
                let name = if !dir_name.is_empty() {
                    dir_name.clone()
                } else {
                    format_e164_digits(target_digits)
                };
                let sub = format_e164_digits(target_digits);
                contacts.entry(jid_str).or_insert((name, sub));
            }
        }

        let mut contact_list: Vec<(String, String, String)> = contacts
            .into_iter()
            .map(|(j, (n, s))| (j, n, s))
            .filter(|(j, n, s)| {
                q_lower.is_empty()
                    || n.to_lowercase().contains(&q_lower)
                    || s.to_lowercase().contains(&q_lower)
                    || j.to_lowercase().contains(&q_lower)
            })
            .collect();
        contact_list.sort_by(|a, b| a.1.to_lowercase().cmp(&b.1.to_lowercase()));

        list = list.push(
            container(
                text(format!("CONTACTS ON WHATSAPP ({})", contact_list.len()))
                    .size(11)
                    .color(pal.accent),
            )
            .padding([10, 10]),
        );

        if contact_list.is_empty() {
            list = list.push(
                container(
                    text("No synced contacts matched. Enter a phone number with country code above to start a chat.")
                        .size(12)
                        .color(pal.text_muted),
                )
                .padding([8, 10]),
            );
        } else {
            let mut last_section: Option<char> = None;
            for (jid_str, name, sub) in contact_list.into_iter().take(120) {
                let sec_char = name
                    .chars()
                    .find(|c| c.is_alphanumeric())
                    .map(|c| {
                        if c.is_ascii_alphabetic() {
                            c.to_ascii_uppercase()
                        } else {
                            '#'
                        }
                    })
                    .unwrap_or('#');
                if last_section != Some(sec_char) {
                    last_section = Some(sec_char);
                    list = list.push(
                        container(text(sec_char.to_string()).size(12).color(pal.accent))
                            .padding([6, 12]),
                    );
                }
                let initial = name
                    .chars()
                    .find(|c| c.is_alphanumeric())
                    .unwrap_or('#')
                    .to_ascii_uppercase()
                    .to_string();
                let avatar = self.avatar_widget(&jid_str, &initial, 40.0);
                list = list.push(
                    button(
                        row![
                            avatar,
                            column![
                                text(name)
                                    .size(14)
                                    .shaping(text::Shaping::Advanced)
                                    .color(pal.text_primary),
                                text(sub).size(12).color(pal.text_muted),
                            ]
                            .spacing(2)
                            .width(Length::Fill),
                        ]
                        .align_y(Alignment::Center)
                        .spacing(12),
                    )
                    .width(Length::Fill)
                    .padding([8, 10])
                    .style(move |t, s| wa_ghost_button(pal, t, s))
                    .on_press(UiMsg::SelectChat(Jid::new(jid_str))),
                );
            }
        }

        container(
            column![header, search_bar, scrollable(list).height(Length::Fill)].spacing(8),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| solid_panel(pal.bg_list, pal.border_subtle, 1.0))
        .into()
    }

    fn view_profile_sidebar(&self, pal: Palette, my_initial: String) -> Element<'_, UiMsg> {
        let phone_fmt = self
            .own_jid
            .as_deref()
            .map(format_phone_jid)
            .unwrap_or_else(|| "Not connected".to_string());

        container(
            scrollable(
                column![
                    container(text("Profile").size(20).color(pal.text_primary)).padding([16, 18]),
                    container(
                        column![
                            self.avatar_widget("me", &my_initial, 120.0),
                            button(text("Change photo").size(12).color(pal.accent))
                                .padding([5, 12])
                                .style(move |t, s| wa_ghost_button(pal, t, s))
                                .on_press(UiMsg::UploadOwnAvatar),
                        ]
                        .align_x(Alignment::Center)
                        .spacing(8),
                    )
                    .center_x(Length::Fill)
                    .padding([8, 0]),
                    container(
                        column![
                            text("Your name").size(12).color(pal.accent),
                            text_input("Display name", &self.profile_name_draft)
                                .on_input(UiMsg::ProfileNameChanged)
                                .padding(8)
                                .style(move |t, s| wa_input_style(pal, t, s)),
                        ]
                        .spacing(6),
                    )
                    .padding([8, 18]),
                    container(
                        column![
                            text("About").size(12).color(pal.accent),
                            text_input("Hey there! I am using WhatsApp.", &self.profile_about_draft)
                                .on_input(UiMsg::ProfileAboutChanged)
                                .padding(8)
                                .style(move |t, s| wa_input_style(pal, t, s)),
                            row![
                                text("Timed:").size(11).color(pal.text_muted),
                                button(text("24h").size(10).color(pal.accent))
                                    .padding([3, 7])
                                    .style(move |t, s| wa_ghost_button(pal, t, s))
                                    .on_press(UiMsg::SetTimedAbout(Some(86_400))),
                                button(text("3d").size(10).color(pal.accent))
                                    .padding([3, 7])
                                    .style(move |t, s| wa_ghost_button(pal, t, s))
                                    .on_press(UiMsg::SetTimedAbout(Some(259_200))),
                                button(text("7d").size(10).color(pal.accent))
                                    .padding([3, 7])
                                    .style(move |t, s| wa_ghost_button(pal, t, s))
                                    .on_press(UiMsg::SetTimedAbout(Some(604_800))),
                                button(text("Always").size(10).color(pal.text_muted))
                                    .padding([3, 7])
                                    .style(move |t, s| wa_ghost_button(pal, t, s))
                                    .on_press(UiMsg::SetTimedAbout(None)),
                            ]
                            .align_y(Alignment::Center)
                            .spacing(4),
                        ]
                        .spacing(6),
                    )
                    .padding([8, 18]),
                    container(
                        row![
                            button(text("Save profile").size(13).color(pal.on_accent))
                                .width(Length::Fill)
                                .padding([9, 14])
                                .style(move |t, s| wa_primary_button(pal, t, s))
                                .on_press(UiMsg::SaveOwnProfile),
                            button(text("Remove photo").size(11).color(pal.danger))
                                .padding([9, 10])
                                .style(move |t, s| wa_ghost_button(pal, t, s))
                                .on_press(UiMsg::RemoveOwnProfilePicture),
                        ]
                        .spacing(8),
                    )
                    .padding([8, 18]),
                    container(
                        column![
                            text("Phone").size(12).color(pal.accent),
                            text(phone_fmt).size(14).color(pal.text_primary),
                        ]
                        .spacing(4),
                    )
                    .padding([12, 18]),
                ]
                .spacing(4),
            )
            .height(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| solid_panel(pal.bg_list, pal.border_subtle, 1.0))
        .into()
    }

    fn view_chat_pane(&self, pal: Palette) -> Element<'_, UiMsg> {
        // Authentic WhatsApp Web empty-state welcome screen when no chat is selected
        let Some(selected_jid) = &self.selected_jid else {
            let feature_pill = |icon_b: &'static [u8], title_s: &'static str, desc_s: &'static str| {
                container(
                    column![
                        icons::icon(icon_b, 18.0, pal.accent),
                        text(title_s)
                            .size(12)
                            .font(iced::Font {
                                weight: iced::font::Weight::Medium,
                                ..iced::Font::DEFAULT
                            })
                            .color(pal.text_primary),
                        text(desc_s).size(11).color(pal.text_muted),
                    ]
                    .spacing(4),
                )
                .width(Length::Fixed(172.0))
                .padding([12, 14])
                .style(move |_| container::Style {
                    background: Some(Background::Color(pal.bg_list)),
                    border: Border {
                        color: pal.border_subtle,
                        width: 1.0,
                        radius: 12.0.into(),
                    },
                    ..Default::default()
                })
            };

            let welcome_fg = container(
                column![
                    vertical_space(),
                    container(icons::icon(icons::CHATS_FILLED, 36.0, pal.accent))
                        .center_x(Length::Fixed(78.0))
                        .center_y(Length::Fixed(78.0))
                        .style(move |_| container::Style {
                            background: Some(Background::Color(pal.accent_dim)),
                            border: Border {
                                color: pal.border_subtle,
                                width: 1.0,
                                radius: 39.0.into(),
                            },
                            ..Default::default()
                        }),
                    text("WhatsApp for Desktop")
                        .size(28)
                        .font(iced::Font {
                            weight: iced::font::Weight::Medium,
                            ..iced::Font::DEFAULT
                        })
                        .color(pal.text_primary),
                    text("Select a conversation from the left sidebar or start a new encrypted chat.")
                        .size(13)
                        .color(pal.text_muted),
                    row![
                        feature_pill(icons::LAPTOP, "Native Rust GPU", "Zero WebView · Low RAM"),
                        feature_pill(icons::LOCK, "End-to-End", "Signal Double Ratchet"),
                        feature_pill(icons::CALLS, "Pure-Rust VoIP", "1:1 & Group MLOW Calls"),
                    ]
                    .spacing(10),
                    row![
                        button(
                            row![
                                icons::icon(icons::NEW_CHAT, 15.0, pal.on_accent),
                                text("Start a new chat").size(13).color(pal.on_accent),
                            ]
                            .align_y(Alignment::Center)
                            .spacing(8),
                        )
                        .padding([10, 20])
                        .style(move |t, s| wa_primary_button(pal, t, s))
                        .on_press(UiMsg::ToggleNewChat),
                        button(
                            row![
                                icons::icon(icons::CALLS, 15.0, pal.accent),
                                text("Voice Call / Link").size(13).color(pal.text_primary),
                            ]
                            .align_y(Alignment::Center)
                            .spacing(8),
                        )
                        .padding([10, 18])
                        .style(move |t, s| wa_ghost_button(pal, t, s))
                        .on_press(UiMsg::SelectTab(SidebarTab::Calls)),
                        button(
                            row![
                                icons::icon(icons::COMMUNITIES, 15.0, pal.accent),
                                text("New group").size(13).color(pal.text_primary),
                            ]
                            .align_y(Alignment::Center)
                            .spacing(8),
                        )
                        .padding([10, 18])
                        .style(move |t, s| wa_ghost_button(pal, t, s))
                        .on_press(UiMsg::OpenInlineModal(InlineModal::NewGroup)),
                    ]
                    .spacing(10),
                    text(format!(
                        "{} synced chats · Ctrl+N New chat · Ctrl+K Search · Ctrl+, Settings",
                        self.chats.len()
                    ))
                    .size(11)
                    .color(pal.text_muted),
                    vertical_space(),
                    row![
                        icons::icon(icons::LOCK, 13.0, pal.text_muted),
                        text("Your personal messages are end-to-end encrypted · Zero telemetry")
                            .size(12)
                            .color(pal.text_muted),
                    ]
                    .align_y(Alignment::Center)
                    .spacing(6),
                ]
                .align_x(Alignment::Center)
                .spacing(14)
                .padding(28),
            )
            .center_x(Length::Fill)
            .center_y(Length::Fill)
            .width(Length::Fill)
            .height(Length::Fill);

            let mut bg_layers: Vec<Element<'_, UiMsg>> = Vec::new();
            self.push_background_layers(pal, &mut bg_layers);
            bg_layers.push(welcome_fg.into());
            let inner: Element<'_, UiMsg> = stack(bg_layers)
                .width(Length::Fill)
                .height(Length::Fill)
                .into();
            return container(inner)
                .width(Length::Fill)
                .height(Length::Fill)
                .style(move |_| solid_panel(pal.bg_app, Color::TRANSPARENT, 0.0))
                .into();
        };

        // Apply per-chat shared WhatsApp color theme if set for this conversation.
        let pal = self
            .chats
            .iter()
            .find(|c| &c.jid == selected_jid)
            .map(|c| {
                pal.with_chat_theme(
                    ChatColorTheme::parse(&c.theme_id),
                    self.settings.theme == AppTheme::Dark,
                )
            })
            .unwrap_or(pal);

        let active_chat_title = self
            .chats
            .iter()
            .find(|c| &c.jid == selected_jid)
            .map(|c| self.resolve_display_name(&c.name, c.jid.as_str()))
            .unwrap_or_else(|| self.resolve_display_name(selected_jid.as_str(), selected_jid.as_str()));
        let initial = active_chat_title
            .chars()
            .find(|c| c.is_alphanumeric())
            .unwrap_or('#')
            .to_ascii_uppercase()
            .to_string();
        let is_group = selected_jid.as_str().ends_with("@g.us");
        let presence = self.presence_by_jid.get(selected_jid.as_str());
        let now_ts = now_unix_secs();

        let subtitle_widget: Element<'_, UiMsg> = if let Some(p) =
            presence.filter(|p| {
                p.activity != ChatActivityKind::Idle
                    && p.activity_updated_at
                        .is_some_and(|ts| now_ts.saturating_sub(ts) < TYPING_EXPIRY_SECS)
            })
        {
            let label = if is_group {
                let names: Vec<&str> = p
                    .typing_senders
                    .iter()
                    .filter(|(_, _, ts)| now_ts.saturating_sub(*ts) < TYPING_EXPIRY_SECS)
                    .map(|(_, n, _)| n.as_str())
                    .collect();
                let verb = match p.activity {
                    ChatActivityKind::Typing => "typing",
                    ChatActivityKind::RecordingAudio => "recording audio",
                    ChatActivityKind::Idle => "",
                };
                if names.len() >= 2 {
                    format!("{}, {} are {verb}", names[0], names[1])
                } else if let Some(first) = names.first().copied().or(p.activity_sender.as_deref()) {
                    format!("{first} is {verb}")
                } else {
                    verb.to_string()
                }
            } else {
                match p.activity {
                    ChatActivityKind::Typing => "typing".to_string(),
                    ChatActivityKind::RecordingAudio => "recording audio".to_string(),
                    ChatActivityKind::Idle => String::new(),
                }
            };
            row![
                text(label).size(11).color(pal.accent),
                canvas_fx::typing_dots(pal.accent, self.motion_phase),
            ]
            .align_y(Alignment::Center)
            .spacing(4)
            .into()
        } else if is_group {
            // Groups NEVER show "online": show comma-separated resolved member names (WhatsApp Web parity).
            let own_u = self
                .own_jid
                .as_deref()
                .map(formatting::strip_jid_user)
                .unwrap_or("");
            let summary = self
                .group_info_cache
                .get(selected_jid.as_str())
                .map(|g| {
                    let names: Vec<String> = g
                        .participants
                        .iter()
                        .take(8)
                        .map(|m| {
                            let u = if !m.phone_digits.is_empty() {
                                m.phone_digits.as_str()
                            } else {
                                formatting::strip_jid_user(&m.jid)
                            };
                            if !own_u.is_empty() && u == own_u {
                                "You".to_string()
                            } else {
                                self.resolve_display_name("", &m.jid)
                            }
                        })
                        .collect();
                    if names.is_empty() {
                        format!("Group · {} members", g.participants.len())
                    } else {
                        truncate_single_line(&names.join(", "), 58)
                    }
                })
                .unwrap_or_else(|| "Click here for group info".to_string());
            text(summary).size(11).color(pal.text_muted).into()
        } else if let Some(p) = presence.filter(|p| p.online) {
            let _ = p;
            text("online").size(11).color(pal.accent).into()
        } else if let Some(ls) = presence.and_then(|p| p.last_seen) {
            text(formatting::format_last_seen(ls))
                .size(11)
                .color(pal.text_muted)
                .into()
        } else {
            let phone_sub = self.resolve_phone_subtitle(selected_jid.as_str());
            let sub_text = if phone_sub == active_chat_title {
                "Click here for contact info".to_string()
            } else {
                phone_sub
            };
            text(sub_text)
                .size(11)
                .color(pal.text_muted)
                .into()
        };

        let blur_header = self.privacy_blur.enabled
            && self.privacy_blur.blur_contacts
            && !self.hovered_chat_header;
        let header_avatar: Element<'_, UiMsg> =
            self.avatar_widget_blurred(selected_jid.as_str(), &initial, 38.0, blur_header);
        let header_text_col = column![
            text(active_chat_title.clone()).size(15).color(pal.text_primary),
            subtitle_widget,
        ]
        .spacing(2);
        let header_text_slot: Element<'_, UiMsg> = if blur_header {
            column![
                canvas_fx::gaussian_blurred_text(
                    &active_chat_title,
                    pal.text_primary,
                    15.0,
                    self.privacy_blur.strength.sigma_px(),
                    220.0,
                    1,
                ),
                canvas_fx::gaussian_blurred_text(
                    "online / contact details",
                    pal.text_muted,
                    11.0,
                    self.privacy_blur.strength.sigma_px(),
                    160.0,
                    1,
                ),
            ]
            .spacing(1)
            .into()
        } else {
            header_text_col.into()
        };
        let title_btn = button(
            row![
                header_avatar,
                header_text_slot,
            ]
            .align_y(Alignment::Center)
            .spacing(12),
        )
        .padding([2, 6])
        .style(move |t, s| wa_ghost_button(pal, t, s))
        .on_press(UiMsg::SetRightDrawer(RightDrawerMode::ContactInfo));

        let mut header_row = row![].align_y(Alignment::Center).spacing(4);
        if self.is_compact_viewport() {
            header_row = header_row.push(
                button(icons::icon(icons::ARROW_LEFT, 18.0, pal.text_primary))
                    .padding(7)
                    .style(move |t, s| wa_ghost_button(pal, t, s))
                    .on_press(UiMsg::MobileBackToList),
            );
        }
        header_row = header_row.push(title_btn).push(horizontal_space());
        header_row = header_row.push(
            button(icons::icon(icons::VIDEO, 18.0, pal.accent))
                .padding(8)
                .style(move |t, s| wa_ghost_button(pal, t, s))
                .on_press(UiMsg::StartVideoCall(
                    selected_jid.as_str().to_string(),
                    active_chat_title.clone(),
                    is_group,
                )),
        );
        header_row = header_row.push(
            button(icons::icon(icons::CALLS, 17.0, pal.accent))
                .padding(8)
                .style(move |t, s| wa_ghost_button(pal, t, s))
                .on_press(UiMsg::StartVoiceCall(
                    selected_jid.as_str().to_string(),
                    active_chat_title.clone(),
                    is_group,
                )),
        );
        header_row = header_row
            .push(
                button(icons::icon(
                    icons::SEARCH,
                    17.0,
                    if self.right_drawer == RightDrawerMode::InChatSearch {
                        pal.accent
                    } else {
                        pal.text_muted
                    },
                ))
                .padding(8)
                .style(move |t, s| wa_ghost_button(pal, t, s))
                .on_press(UiMsg::SetRightDrawer(RightDrawerMode::InChatSearch)),
            )
            .push(
                button(icons::icon(
                    icons::MORE_VERT,
                    18.0,
                    if self.show_header_menu { pal.accent } else { pal.text_muted },
                ))
                .padding(8)
                .style(move |t, s| wa_ghost_button(pal, t, s))
                .on_press(UiMsg::ToggleHeaderMenu),
            );

        let chat_header = mouse_area(
            container(header_row)
                .width(Length::Fill)
                .padding([8, 16])
                .style(move |_| solid_panel(pal.bg_chrome, pal.border_subtle, 1.0)),
        )
        .on_enter(UiMsg::HoverChatHeader(true))
        .on_exit(UiMsg::HoverChatHeader(false));

        // Build clustered message timeline with local date divider pills
        let top_pad = if self.messages.len() <= 6 { 54.0 } else { 14.0 };
        let mut timeline_col = column![].padding(iced::Padding {
            top: top_pad,
            right: 22.0,
            bottom: 14.0,
            left: 22.0,
        });
        if self.total_chat_messages > self.messages.len() {
            timeline_col = timeline_col.push(
                container(
                    button(
                        text(format!(
                            "Load older messages ({} more in SQLite)",
                            self.total_chat_messages - self.messages.len()
                        ))
                        .size(12)
                        .color(pal.accent),
                    )
                    .padding([6, 14])
                    .style(move |t, s| wa_ghost_button(pal, t, s))
                    .on_press(UiMsg::LoadOlderMessages),
                )
                .center_x(Length::Fill)
                .padding([0, 0]),
            );
        } else {
            // Authentic WhatsApp Web start-of-chat E2EE security notice + centered Contact/Group intro card
            let e2ee_pill = container(
                container(
                    row![
                        icons::icon(icons::LOCK, 12.0, pal.text_muted),
                        text("Messages and calls are end-to-end encrypted. Only people in this chat can read, listen to, or share them.")
                            .size(11)
                            .color(pal.text_muted),
                    ]
                    .align_y(Alignment::Center)
                    .spacing(6),
                )
                .max_width(470.0)
                .padding([7, 14])
                .style(move |_| container::Style {
                    background: Some(Background::Color(pal.bg_date_pill)),
                    border: Border {
                        color: pal.border_subtle,
                        width: 1.0,
                        radius: 10.0.into(),
                    },
                    ..Default::default()
                }),
            )
            .center_x(Length::Fill)
            .padding([0, 0]);
            timeline_col = timeline_col.push(e2ee_pill);

            let jid_str = selected_jid.as_str().to_string();
            let is_blocked = self.blocklist.iter().any(|b| b == &jid_str);
            let mut intro_inner = column![
                self.avatar_widget(&jid_str, &initial, 78.0),
                text(active_chat_title.clone())
                    .size(18)
                    .font(iced::Font {
                        weight: iced::font::Weight::Medium,
                        ..iced::Font::DEFAULT
                    })
                    .shaping(text::Shaping::Advanced)
                    .color(pal.text_primary),
            ]
            .align_x(Alignment::Center)
            .spacing(6);

            if is_group {
                let member_line = self
                    .group_info_cache
                    .get(selected_jid.as_str())
                    .map(|g| {
                        if g.description.trim().is_empty() {
                            format!("Group · {} members", g.participants.len())
                        } else {
                            format!(
                                "Group · {} members · {}",
                                g.participants.len(),
                                truncate_single_line(&g.description, 46)
                            )
                        }
                    })
                    .unwrap_or_else(|| "Group conversation".to_string());
                intro_inner = intro_inner.push(text(member_line).size(12).color(pal.text_muted));
            } else {
                let phone_sub = self.resolve_phone_subtitle(&jid_str);
                if !phone_sub.is_empty() && phone_sub != active_chat_title {
                    intro_inner = intro_inner.push(text(phone_sub.clone()).size(13).color(pal.text_muted));
                }
                let mut ctx_parts: Vec<String> = Vec::new();
                let raw_digits = formatting::strip_jid_user(&jid_str);
                let pn_digits = self
                    .contact_directory
                    .get(raw_digits)
                    .map(|(pn, _)| pn.as_str())
                    .filter(|s| !s.is_empty())
                    .unwrap_or(raw_digits);
                if let Some(country) = country_from_e164(pn_digits) {
                    ctx_parts.push(format!("Phone number from {country}"));
                }
                let shared_groups: Vec<&str> = self
                    .group_info_cache
                    .values()
                    .filter(|g| {
                        g.participants.iter().any(|p| {
                            p.phone_digits == pn_digits
                                || formatting::strip_jid_user(&p.jid) == pn_digits
                                || (!p.lid_user.is_empty() && p.lid_user == raw_digits)
                        })
                    })
                    .map(|g| g.subject.as_str())
                    .filter(|s| !s.is_empty())
                    .take(2)
                    .collect();
                if !shared_groups.is_empty() {
                    ctx_parts.push(format!("You're both in {}", shared_groups.join(", ")));
                }
                if !ctx_parts.is_empty() {
                    intro_inner = intro_inner.push(
                        text(ctx_parts.join(" · "))
                            .size(12)
                            .color(pal.text_muted),
                    );
                }
                let action_pills = row![
                    button(
                        row![
                            icons::icon(icons::BLOCK, 14.0, pal.danger),
                            text(if is_blocked { "Unblock" } else { "Block" })
                                .size(12)
                                .color(pal.danger),
                        ]
                        .align_y(Alignment::Center)
                        .spacing(6),
                    )
                    .padding([7, 16])
                    .style(move |_t, s| button::Style {
                        background: Some(Background::Color(if matches!(s, button::Status::Hovered) {
                            pal.bg_hover
                        } else {
                            pal.bg_chrome
                        })),
                        text_color: pal.danger,
                        border: Border {
                            color: pal.border_subtle,
                            width: 1.0,
                            radius: 18.0.into(),
                        },
                        ..Default::default()
                    })
                    .on_press(UiMsg::SetBlockedContact(jid_str.clone(), !is_blocked)),
                    button(
                        row![
                            icons::icon(icons::CONTACT, 14.0, pal.accent),
                            text("Contact info").size(12).color(pal.accent),
                        ]
                        .align_y(Alignment::Center)
                        .spacing(6),
                    )
                    .padding([7, 16])
                    .style(move |_t, s| button::Style {
                        background: Some(Background::Color(if matches!(s, button::Status::Hovered) {
                            pal.bg_hover
                        } else {
                            pal.bg_chrome
                        })),
                        text_color: pal.accent,
                        border: Border {
                            color: pal.border_subtle,
                            width: 1.0,
                            radius: 18.0.into(),
                        },
                        ..Default::default()
                    })
                    .on_press(UiMsg::SetRightDrawer(RightDrawerMode::ContactInfo)),
                ]
                .spacing(10);
                intro_inner = intro_inner.push(container(action_pills).padding([6, 0]));
            }

            let intro_card = container(
                container(intro_inner.width(Length::Fill))
                    .center_x(Length::Fixed(348.0))
                    .padding([20, 18])
                    .style(move |_| container::Style {
                        background: Some(Background::Color(pal.bg_list)),
                        border: Border {
                            color: pal.border_subtle,
                            width: 1.0,
                            radius: 14.0.into(),
                        },
                        ..Default::default()
                    }),
            )
            .center_x(Length::Fill)
            .padding([12, 0]);
            timeline_col = timeline_col.push(intro_card);
        }

        let mut last_day: Option<(i16, i8, i8)> = None;
        let mut prev_sender_key: Option<(bool, String)> = None;
        let is_dark = self.settings.theme == AppTheme::Dark;
        let audio_state = message_view::AudioBubbleState {
            active_msg_id: self.active_audio_player.as_ref().map(|p| p.msg_id.as_str()),
            is_playing: self.active_audio_player.as_ref().is_some_and(|p| p.is_playing()),
            progress: self.active_audio_player.as_ref().map(|p| p.progress()).unwrap_or(0.0),
            elapsed_secs: self.active_audio_player.as_ref().map(|p| p.elapsed_secs()).unwrap_or(0.0),
            duration_secs: self.active_audio_player.as_ref().map(|p| p.duration_secs).unwrap_or(0.0),
            active_peaks: self.active_audio_player.as_ref().map(|p| p.peaks.as_slice()),
            speed_x10: self.audio_speed_x10,
            transcripts: &self.voice_transcripts,
        };
        let anim_ms = self.anim_epoch.elapsed().as_millis() as u64;
        let unread_insert_idx = self
            .chat_unread_divider
            .filter(|&n| n > 0 && n <= self.messages.len())
            .map(|n| self.messages.len() - n);

        // Windowed message list virtualization for large chats (>80 messages): keep 60fps smooth scrolling
        const MSG_ROW_EST_H: f32 = 64.0;
        let total_msgs = self.messages.len();
        let (msg_win_start, msg_win_end) = if total_msgs > 80 {
            let anchor = (self.timeline_scroll_rel_y * (total_msgs.saturating_sub(1)) as f32).round() as usize;
            let start = anchor.saturating_sub(42);
            let end = (anchor + 48).min(total_msgs);
            (start.min(end), end)
        } else {
            (0, total_msgs)
        };
        if msg_win_start > 0 {
            timeline_col = timeline_col.push(
                container(text(""))
                    .width(Length::Fill)
                    .height(Length::Fixed(msg_win_start as f32 * MSG_ROW_EST_H)),
            );
        }
        let mut msg_idx = msg_win_start;
        while msg_idx < msg_win_end {
            if unread_insert_idx == Some(msg_idx) {
                if let Some(u_cnt) = self.chat_unread_divider {
                    timeline_col = timeline_col.push(message_view::render_unread_divider(pal, u_cnt));
                }
            }
            let m = &self.messages[msg_idx];
            let cur_day = formatting::local_day_key(m.ts);
            if cur_day != last_day && cur_day.is_some() {
                last_day = cur_day;
                prev_sender_key = None;
                let div_label = formatting::format_date_divider(m.ts);
                if !div_label.is_empty() {
                    timeline_col = timeline_col.push(message_view::render_date_divider(pal, div_label));
                }
            }
            let sender_key = (matches!(m.direction, MessageDirection::Outgoing), m.sender.clone());
            let is_cluster_first = prev_sender_key.as_ref() != Some(&sender_key);
            prev_sender_key = Some(sender_key);
            let gap = if is_cluster_first { 9.0 } else { 3.0 };

            // 2x2 Stacked Photo Album Grouping: group 2+ consecutive captionless photos from same sender within 120s
            let is_album_candidate = |row: &MessageRow| -> bool {
                !row.deleted
                    && !row.rich.view_once
                    && row.body.trim().is_empty()
                    && row.reply_to.is_none()
                    && row.reactions.is_empty()
                    && row.media.as_ref().is_some_and(|a| a.kind == MediaKind::Image)
            };
            if !self.multi_select_mode && is_album_candidate(m) {
                let mut end = msg_idx + 1;
                while end < self.messages.len() {
                    let next = &self.messages[end];
                    if is_album_candidate(next)
                        && next.direction == m.direction
                        && next.sender == m.sender
                        && (next.ts - m.ts).abs() <= 120
                        && formatting::local_day_key(next.ts) == cur_day
                    {
                        end += 1;
                    } else {
                        break;
                    }
                }
                if end - msg_idx >= 2 {
                    let group_slice: &[MessageRow] = &self.messages[msg_idx..end];
                    let (resolved_sender, sender_phone) = if is_group
                        && !matches!(m.direction, MessageDirection::Outgoing)
                    {
                        self.resolve_group_sender_header(&m.sender)
                    } else {
                        (self.resolve_display_name(&m.sender, &m.sender), None)
                    };
                    let sender_av = if is_group
                        && !matches!(m.direction, MessageDirection::Outgoing)
                        && is_cluster_first
                    {
                        let s_init = resolved_sender
                            .trim_start_matches('~')
                            .chars()
                            .find(|c| c.is_alphanumeric())
                            .unwrap_or('#')
                            .to_ascii_uppercase()
                            .to_string();
                        let blur_av = self.privacy_blur.enabled && self.privacy_blur.blur_contacts;
                        Some(self.avatar_widget_blurred(&m.sender, &s_init, 28.0, blur_av))
                    } else {
                        None
                    };
                    let blur_album_media = self.privacy_blur.enabled && self.privacy_blur.blur_media;
                    timeline_col = timeline_col.push(
                        container(message_view::render_photo_album_row(
                            pal,
                            is_dark,
                            group_slice,
                            is_group,
                            is_cluster_first,
                            &self.media_handles,
                            &self.blurred_media,
                            blur_album_media,
                            resolved_sender,
                            sender_phone,
                            sender_av,
                        ))
                        .padding(iced::Padding {
                            top: gap,
                            right: 0.0,
                            bottom: 0.0,
                            left: 0.0,
                        }),
                    );
                    msg_idx = end;
                    continue;
                }
            }

            let hl_alpha = self
                .highlighted_msg
                .as_ref()
                .and_then(|(id, rem)| (id == &m.id).then_some((*rem / 0.45).clamp(0.0, 1.0)))
                .unwrap_or(0.0);
            let is_hov = self.hovered_msg.as_ref() == Some(&m.id);
            let is_sel = self.selected_msg_ids.contains(&m.id);
            let (resolved_sender, sender_phone) = if is_group
                && !matches!(m.direction, MessageDirection::Outgoing)
            {
                self.resolve_group_sender_header(&m.sender)
            } else {
                (self.resolve_display_name(&m.sender, &m.sender), None)
            };
            let sender_av = if is_group
                && !matches!(m.direction, MessageDirection::Outgoing)
                && is_cluster_first
            {
                let s_init = resolved_sender
                    .trim_start_matches('~')
                    .chars()
                    .find(|c| c.is_alphanumeric())
                    .unwrap_or('#')
                    .to_ascii_uppercase()
                    .to_string();
                let blur_av = self.privacy_blur.enabled
                    && self.privacy_blur.blur_contacts
                    && !is_hov;
                Some(self.avatar_widget_blurred(&m.sender, &s_init, 28.0, blur_av))
            } else {
                None
            };
            let chat_pane_w = if self.is_compact_viewport() {
                self.win_w
            } else {
                (self.win_w - 62.0 - self.sidebar_width_px()).max(320.0)
            };
            let bubble_max_w = (chat_pane_w * 0.72).clamp(210.0, 420.0);
            let video_state = message_view::VideoBubbleState {
                active_msg_id: self.active_video_player.as_ref().map(|v| v.id.as_str()),
                frame: self.active_video_player.as_ref().and_then(|v| v.current_handle()),
                playing: self.active_video_player.as_ref().is_some_and(|v| v.playing),
                muted: self.active_video_player.as_ref().is_none_or(|v| v.muted),
                volume_pct: self.active_video_player.as_ref().map(|v| v.volume_pct).unwrap_or(100),
                progress: self.active_video_player.as_ref().map(|v| v.progress()).unwrap_or(0.0),
                position_secs: self.active_video_player.as_ref().map(|v| v.position_secs()).unwrap_or(0),
                duration_secs: self.active_video_player.as_ref().map(|v| v.duration_secs()).unwrap_or(0),
            };
            let bubble_anim = message_view::BubbleAnimState {
                entrance: self.msg_entrance_anims.get(&m.id).copied().unwrap_or(1.0),
                hover_anim: if is_hov { self.hover_bar_anim } else { 1.0 },
                tick_read_anim: self.tick_read_anims.get(&m.id).copied().unwrap_or(1.0),
                reaction_burst: self
                    .reaction_anims
                    .get(&m.id)
                    .map(|(em, t)| (em.as_str(), *t)),
                is_expanded: self.expanded_messages.contains(&m.id),
                quote_sender: m.reply_to.as_ref().map(|q| {
                    if is_group {
                        self.resolve_group_sender_header(&q.sender)
                    } else if q.sender == "You" {
                        ("You".to_string(), None)
                    } else {
                        (self.resolve_display_name(&q.sender, &q.sender), None)
                    }
                }),
                quote_preview: m
                    .reply_to
                    .as_ref()
                    .map(|q| self.resolve_message_body(&q.preview)),
            };
            let sel_editor = self
                .selecting_msg
                .as_ref()
                .and_then(|(id, content)| (id == &m.id).then_some(content));
            timeline_col = timeline_col.push(
                container(message_view::render_message_row(
                    pal,
                    is_dark,
                    m,
                    is_group,
                    is_cluster_first,
                    hl_alpha,
                    is_hov,
                    self.multi_select_mode,
                    is_sel,
                    &audio_state,
                    &video_state,
                    &self.media_handles,
                    &self.blurred_media,
                    &self.anim_cache,
                    anim_ms,
                    sel_editor,
                    resolved_sender,
                    sender_phone,
                    self.resolve_message_body(&m.body),
                    sender_av,
                    self.privacy_blur,
                    bubble_max_w,
                    bubble_anim,
                ))
                .padding(iced::Padding {
                    top: gap,
                    right: 0.0,
                    bottom: 0.0,
                    left: 0.0,
                }),
            );
            msg_idx += 1;
        }
        let tail_msgs = total_msgs.saturating_sub(msg_win_end);
        if tail_msgs > 0 {
            timeline_col = timeline_col.push(
                container(text(""))
                    .width(Length::Fill)
                    .height(Length::Fixed(tail_msgs as f32 * MSG_ROW_EST_H)),
            );
        }

        // Animated in-chat typing / recording bubble at the bottom of the timeline:
        // - Group: circular profile picture(s) of typing member(s) + compact `• • •` bubble.
        // - Contact (1:1): compact `• • •` bubble only.
        if self.typing_bubble_anim > 0.02_f32 || self.active_chat_has_typing() {
            let active_p = self.presence_by_jid.get(selected_jid.as_str()).filter(|p| {
                p.activity != ChatActivityKind::Idle
                    && p.activity_updated_at
                        .is_some_and(|ts| now_ts.saturating_sub(ts) < TYPING_EXPIRY_SECS)
            });
            if let Some(p) = active_p {
                let is_rec = p.activity == ChatActivityKind::RecordingAudio;
                let blur_av = self.privacy_blur.enabled && self.privacy_blur.blur_contacts;
                let sender_avatars: Vec<Element<'static, UiMsg>> = if is_group {
                    p.typing_senders
                        .iter()
                        .filter(|(_, _, ts)| now_ts.saturating_sub(*ts) < TYPING_EXPIRY_SECS)
                        .take(3)
                        .map(|(sjid, sname, _)| {
                            let resolved = self.resolve_display_name(sname, sjid);
                            let init = resolved
                                .trim_start_matches('~')
                                .chars()
                                .find(|c| c.is_alphanumeric())
                                .unwrap_or('#')
                                .to_ascii_uppercase()
                                .to_string();
                            self.avatar_widget_blurred(sjid, &init, 28.0, blur_av)
                        })
                        .collect()
                } else {
                    Vec::new()
                };
                let eff_anim = if self.typing_bubble_anim > 0.02_f32 {
                    self.typing_bubble_anim
                } else {
                    1.0_f32
                };
                timeline_col = timeline_col.push(message_view::render_typing_bubble_row(
                    pal,
                    is_dark,
                    is_group,
                    is_rec,
                    sender_avatars,
                    self.motion_phase,
                    eff_anim,
                ));
            }
        }

        let timeline_scroll = scrollable(timeline_col)
            .id(self.timeline_scroll_id.clone())
            .on_scroll(UiMsg::TimelineScrolled)
            .height(Length::Fill);

        let timeline_interactive: Element<'_, UiMsg> = mouse_area(timeline_scroll)
            .on_right_press(UiMsg::OpenChatAreaContextMenu)
            .into();

        let mut canvas_layers: Vec<Element<'_, UiMsg>> = Vec::new();
        self.push_background_layers(pal, &mut canvas_layers);
        canvas_layers.push(timeline_interactive);

        // Sticky floating WhatsApp Web date pill pinned at top while scrolling, fades out when idle
        if self.sticky_date_anim > 0.02 {
            if let Some(ref s_lbl) = self.sticky_date_label {
                let sa = ease_out_cubic(self.sticky_date_anim);
                let pill_bg = Color {
                    a: (0.92 * sa).clamp(0.05, 0.94),
                    ..pal.bg_date_pill
                };
                let pill_txt = Color {
                    a: (pal.text_muted.a * sa).clamp(0.05, 1.0),
                    ..pal.text_muted
                };
                let pill_bdr = Color {
                    a: (pal.border_subtle.a * sa).clamp(0.04, 1.0),
                    ..pal.border_subtle
                };
                let sticky_pill = container(text(s_lbl).size(11).color(pill_txt))
                    .padding([4, 12])
                    .style(move |_| container::Style {
                        background: Some(Background::Color(pill_bg)),
                        border: Border {
                            color: pill_bdr,
                            width: 1.0,
                            radius: 8.0.into(),
                        },
                        shadow: Shadow {
                            color: Color::from_rgba(0.0, 0.0, 0.0, 0.22 * sa),
                            offset: Vector::new(0.0, 2.0),
                            blur_radius: 6.0,
                        },
                        ..Default::default()
                    });
                canvas_layers.push(
                    container(column![
                        container(sticky_pill).center_x(Length::Fill),
                        vertical_space(),
                    ])
                    .padding([10, 0])
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .into(),
                );
            }
        }

        if self.fab_anim > 0.02 {
            let fab_eased = ease_out_cubic(self.fab_anim);
            let fab_bg = Color {
                a: (0.95 * fab_eased).clamp(0.05, 0.98),
                ..pal.bg_popover
            };
            let fab_inner: Element<'_, UiMsg> = if let Some(u_cnt) = self.chat_unread_divider.filter(|&n| n > 0) {
                column![
                    container(text(format!("{u_cnt}")).size(10).color(pal.on_accent))
                        .padding([1, 6])
                        .style(move |_| container::Style {
                            background: Some(Background::Color(pal.accent)),
                            border: Border { radius: 8.0.into(), ..Default::default() },
                            ..Default::default()
                        }),
                    icons::icon(icons::CHEVRON_DOWN, 18.0, pal.text_primary),
                ]
                .align_x(Alignment::Center)
                .spacing(1)
                .into()
            } else {
                container(icons::icon(icons::CHEVRON_DOWN, 20.0, pal.text_primary))
                    .center_x(Length::Fixed(38.0))
                    .center_y(Length::Fixed(38.0))
                    .into()
            };
            let fab = button(fab_inner)
            .padding(0)
            .style(move |_t, _s| button::Style {
                background: Some(Background::Color(fab_bg)),
                text_color: pal.text_primary,
                border: Border {
                    color: pal.border_subtle,
                    width: 1.0,
                    radius: 19.0.into(),
                },
                shadow: Shadow {
                    color: Color::from_rgba(0.0, 0.0, 0.0, 0.35),
                    offset: Vector::new(0.0, 4.0),
                    blur_radius: 12.0,
                },
            })
            .on_press(UiMsg::ScrollToBottom);
            canvas_layers.push(
                container(column![vertical_space(), row![horizontal_space(), fab]].padding(16))
                    .width(Length::Fill)
                    .height(Length::Fill)
                    .into(),
            );
        }

        // Explicit `.clip(true)` prevents scrolled images/videos from bleeding over the bottom composer bar.
        let timeline_area = container(
            stack(canvas_layers)
                .width(Length::Fill)
                .height(Length::Fill),
        )
            .width(Length::Fill)
            .height(Length::Fill)
            .clip(true);

        let mut chat_col = column![chat_header];

        if let Some((pin_id, pinned_text)) = self.pinned_by_chat.get(selected_jid.as_str()) {
            let blur_pin = self.privacy_blur.enabled
                && self.privacy_blur.blur_messages
                && !self.hovered_pinned_banner;
            let pin_label: Element<'_, UiMsg> = if blur_pin {
                button(canvas_fx::gaussian_blurred_line(
                    pinned_text,
                    pal.text_primary,
                    13.0,
                    self.privacy_blur.strength.sigma_px(),
                ))
                .padding(0)
                .width(Length::Fill)
                .style(|_t, _s| button::Style::default())
                .on_press(UiMsg::JumpToMessage(MessageId::new(pin_id.clone())))
                .into()
            } else {
                button(text(pinned_text).size(13).color(pal.text_primary))
                    .padding(0)
                    .style(|_t, _s| button::Style::default())
                    .on_press(UiMsg::JumpToMessage(MessageId::new(pin_id.clone())))
                    .into()
            };
            chat_col = chat_col.push(
                mouse_area(
                    container(
                        row![
                            icons::icon(icons::PIN, 15.0, pal.accent),
                            pin_label,
                            horizontal_space(),
                            button(text("Unpin").size(11).color(pal.text_muted))
                                .padding([4, 8])
                                .style(move |t, s| wa_ghost_button(pal, t, s))
                                .on_press(UiMsg::UnpinCurrentChat),
                        ]
                        .align_y(Alignment::Center)
                        .spacing(10),
                    )
                    .width(Length::Fill)
                    .padding([8, 18])
                    .style(move |_| solid_panel(pal.bg_list, pal.border_subtle, 1.0)),
                )
                .on_enter(UiMsg::HoverPinnedBanner(true))
                .on_exit(UiMsg::HoverPinnedBanner(false)),
            );
        }

        chat_col = chat_col.push(timeline_area);

        // Reply / Edit context bar
        if let Some(q) = &self.replying_to {
            chat_col = chat_col.push(
                container(
                    row![
                        icons::icon(icons::REPLY, 15.0, pal.accent),
                        column![
                            text(format!("Replying to {}", q.sender)).size(11).color(pal.accent),
                            text(truncate_single_line(&q.preview, 70))
                                .size(12)
                                .color(pal.text_muted),
                        ]
                        .spacing(2)
                        .width(Length::Fill),
                        button(icons::icon(icons::CLOSE, 15.0, pal.text_muted))
                            .padding(6)
                            .style(move |t, s| wa_ghost_button(pal, t, s))
                            .on_press(UiMsg::CancelReplyOrEdit),
                    ]
                    .align_y(Alignment::Center)
                    .spacing(10),
                )
                .width(Length::Fill)
                .padding([8, 18])
                .style(move |_| solid_panel(pal.bg_chrome, pal.border_subtle, 1.0)),
            );
        } else if self.editing_msg.is_some() {
            chat_col = chat_col.push(
                container(
                    row![
                        icons::icon(icons::EDIT, 15.0, pal.accent),
                        text("Editing message").size(12).color(pal.accent),
                        horizontal_space(),
                        button(text("Cancel").size(12).color(pal.text_muted))
                            .padding([4, 8])
                            .style(move |t, s| wa_ghost_button(pal, t, s))
                            .on_press(UiMsg::CancelReplyOrEdit),
                    ]
                    .align_y(Alignment::Center)
                    .spacing(10),
                )
                .width(Length::Fill)
                .padding([8, 18])
                .style(move |_| solid_panel(pal.bg_chrome, pal.border_subtle, 1.0)),
            );
        }

        // Live Business `/` Quick Reply autocomplete bar
        let draft_text = self.composer.text();
        let trimmed_draft = draft_text.trim();
        let pending_sched_count = self
            .scheduled_messages
            .iter()
            .filter(|s| s.chat_jid == selected_jid.as_str())
            .count();
        if pending_sched_count > 0 {
            chat_col = chat_col.push(
                container(
                    row![
                        icons::icon(icons::CLOCK, 14.0, pal.accent),
                        text(format!("{pending_sched_count} scheduled message(s) queued for this chat"))
                            .size(12)
                            .color(pal.text_primary),
                        horizontal_space(),
                        button(text("Manage").size(11).color(pal.accent))
                            .padding([3, 10])
                            .style(move |t, s| wa_ghost_button(pal, t, s))
                            .on_press(UiMsg::OpenInlineModal(InlineModal::Schedule)),
                    ]
                    .align_y(Alignment::Center)
                    .spacing(8),
                )
                .width(Length::Fill)
                .padding([6, 18])
                .style(move |_| solid_panel(pal.bg_chrome, pal.border_subtle, 1.0)),
            );
        }
        if let Some((_, _, _, ref parent_preview)) = self.commenting_on_msg {
            chat_col = chat_col.push(
                container(
                    row![
                        icons::icon(icons::COMMENT, 14.0, pal.accent),
                        text(format!("Commenting on: {parent_preview}"))
                            .size(12)
                            .color(pal.text_primary)
                            .width(Length::Fill),
                        button(icons::icon(icons::CLOSE, 14.0, pal.text_muted))
                            .padding(4)
                            .style(move |t, s| wa_ghost_button(pal, t, s))
                            .on_press(UiMsg::CancelComment),
                    ]
                    .align_y(Alignment::Center)
                    .spacing(8),
                )
                .width(Length::Fill)
                .padding([6, 18])
                .style(move |_| solid_panel(pal.bg_chrome, pal.border_subtle, 1.0)),
            );
        }
        if !self.settings.disable_link_previews {
            if let Some(url) = formatting::extract_urls(trimmed_draft).into_iter().next() {
                let dom = url
                    .strip_prefix("https://")
                    .or_else(|| url.strip_prefix("http://"))
                    .unwrap_or(&url)
                    .split('/')
                    .next()
                    .unwrap_or(&url)
                    .to_string();
                chat_col = chat_col.push(
                    container(
                        row![
                            icons::icon(icons::LINK_CHAIN, 14.0, pal.tick_read),
                            column![
                                text(dom).size(11).color(pal.tick_read),
                                text(truncate_single_line(&url, 68)).size(11).color(pal.text_muted),
                            ]
                            .spacing(1),
                        ]
                        .align_y(Alignment::Center)
                        .spacing(8),
                    )
                    .width(Length::Fill)
                    .padding([5, 18])
                    .style(move |_| solid_panel(pal.bg_chrome, pal.border_subtle, 1.0)),
                );
            }
        }
        if trimmed_draft.starts_with('/') && !self.quick_replies.is_empty() {
            let q = trimmed_draft.trim_start_matches('/').to_lowercase();
            let matches: Vec<&QuickReply> = self
                .quick_replies
                .iter()
                .filter(|qr| q.is_empty() || qr.shortcut.to_lowercase().contains(&q))
                .take(5)
                .collect();
            if !matches.is_empty() {
                let mut qr_bar = column![].spacing(4);
                for qr in matches {
                    let msg_val = qr.message.clone();
                    qr_bar = qr_bar.push(
                        button(
                            row![
                                text(format!("/{}", qr.shortcut)).size(12).color(pal.accent),
                                text(truncate_single_line(&qr.message, 60))
                                    .size(12)
                                    .color(pal.text_primary),
                            ]
                            .spacing(10),
                        )
                        .width(Length::Fill)
                        .padding([6, 10])
                        .style(move |t, s| wa_ghost_button(pal, t, s))
                        .on_press(UiMsg::InsertQuickReply(msg_val)),
                    );
                }
                chat_col = chat_col.push(
                    container(qr_bar)
                        .width(Length::Fill)
                        .padding([6, 16])
                        .style(move |_| solid_panel(pal.bg_popover, pal.border_subtle, 1.0)),
                );
            }
        } else if is_group && trimmed_draft.contains('@') {
            // Live `@` Group mention autocomplete bar
            if let Some(ginfo) = self.group_info_cache.get(selected_jid.as_str()) {
                let after_at = trimmed_draft.rsplit('@').next().unwrap_or("").to_lowercase();
                if !after_at.contains(' ') {
                    let picks: Vec<(String, String)> = ginfo
                        .participants
                        .iter()
                        .map(|p| (self.resolve_display_name("", &p.jid), p.jid.clone()))
                        .filter(|(name, _)| after_at.is_empty() || name.to_lowercase().contains(&after_at))
                        .take(5)
                        .collect();
                    if !picks.is_empty() {
                        let m_row = row(picks.into_iter().map(|(n, pjid)| {
                            let insert_val = n.clone();
                            button(text(format!("@{n}")).size(12).color(pal.accent))
                                .padding([5, 10])
                                .style(move |t, s| wa_ghost_button(pal, t, s))
                                .on_press(UiMsg::InsertMention(insert_val, pjid))
                                .into()
                        }))
                        .spacing(6);
                        chat_col = chat_col.push(
                            container(m_row)
                                .width(Length::Fill)
                                .padding([6, 16])
                                .style(move |_| solid_panel(pal.bg_popover, pal.border_subtle, 1.0)),
                        );
                    }
                }
            }
        } else if let Some(after_colon) = trimmed_draft.rsplit(':').next() {
            if trimmed_draft.contains(':') && !after_colon.contains(' ') && after_colon.len() >= 2 {
                let emoji_hits = formatting::search_emoji_shortcodes(after_colon, 7);
                if !emoji_hits.is_empty() {
                    let e_row = row(emoji_hits.into_iter().map(|(em, sc)| {
                        let em_s = em.to_string();
                        button(
                            row![
                                text(em).size(15).shaping(text::Shaping::Advanced),
                                text(format!(":{sc}:")).size(11).color(pal.text_muted),
                            ]
                            .align_y(Alignment::Center)
                            .spacing(4),
                        )
                        .padding([4, 8])
                        .style(move |t, s| wa_ghost_button(pal, t, s))
                        .on_press(UiMsg::InsertEmojiShortcode(em_s))
                        .into()
                    }))
                    .spacing(4);
                    chat_col = chat_col.push(
                        container(e_row)
                            .width(Length::Fill)
                            .padding([6, 16])
                            .style(move |_| solid_panel(pal.bg_popover, pal.border_subtle, 1.0)),
                    );
                }
            }
        }

        // Pre-send live URL Link Preview strip right above composer (matching web.whatsapp.com)
        if !self.settings.disable_link_previews && self.voice_recorder.is_none() && !trimmed_draft.is_empty() {
            if let Some(first_url) = formatting::extract_urls(&draft_text).into_iter().next() {
                if self.dismissed_composer_preview_url.as_deref() != Some(first_url.as_str()) {
                    let without_scheme = first_url
                        .strip_prefix("https://")
                        .or_else(|| first_url.strip_prefix("http://"))
                        .unwrap_or(&first_url);
                    let domain = without_scheme
                        .split('/')
                        .next()
                        .unwrap_or(without_scheme)
                        .trim_start_matches("www.")
                        .to_string();
                    let dismiss_url = first_url.clone();
                    chat_col = chat_col.push(
                        container(
                            row![
                                container(text(""))
                                    .width(Length::Fixed(3.0))
                                    .height(Length::Fixed(30.0))
                                    .style(move |_| container::Style {
                                        background: Some(Background::Color(pal.accent)),
                                        border: Border { radius: 2.0.into(), ..Default::default() },
                                        ..Default::default()
                                    }),
                                icons::icon(icons::LINK_CHAIN, 14.0, pal.accent),
                                column![
                                    text(domain).size(12).color(pal.text_primary),
                                    text(truncate_single_line(&first_url, 68))
                                        .size(11)
                                        .color(pal.text_muted),
                                ]
                                .spacing(1)
                                .width(Length::Fill),
                                button(icons::icon(icons::CLOSE, 13.0, pal.text_muted))
                                    .padding(4)
                                    .style(move |t, s| wa_ghost_button(pal, t, s))
                                    .on_press(UiMsg::DismissComposerLinkPreview(dismiss_url)),
                            ]
                            .align_y(Alignment::Center)
                            .spacing(8),
                        )
                        .width(Length::Fill)
                        .padding([6, 16])
                        .style(move |_| solid_panel(pal.bg_chrome, pal.border_subtle, 1.0)),
                    );
                }
            }
        }

        // Bottom Composer OR Live PTT Voice Recording Bar
        let bottom_bar: Element<'_, UiMsg> = if let Some(restriction_text) =
            self.group_compose_restriction(selected_jid)
        {
            container(
                text(restriction_text)
                    .size(13)
                    .shaping(text::Shaping::Advanced)
                    .color(pal.text_muted),
            )
            .center_x(Length::Fill)
            .center_y(Length::Fixed(48.0))
            .width(Length::Fill)
            .padding([8, 20])
            .style(move |_| container::Style {
                background: Some(Background::Color(pal.bg_chrome)),
                border: Border {
                    color: pal.border_subtle,
                    width: 1.0,
                    radius: 22.0.into(),
                },
                ..Default::default()
            })
            .into()
        } else if self.multi_select_mode {
            container(
                row![
                    button(icons::icon(icons::CLOSE, 16.0, pal.text_muted))
                        .padding(8)
                        .style(move |t, s| wa_ghost_button(pal, t, s))
                        .on_press(UiMsg::ToggleMultiSelectMode),
                    text(format!("{} selected", self.selected_msg_ids.len()))
                        .size(13)
                        .color(pal.text_primary),
                    horizontal_space(),
                    button(
                        row![
                            icons::icon(icons::STAR, 14.0, pal.accent),
                            text("Star").size(12).color(pal.accent),
                        ]
                        .align_y(Alignment::Center)
                        .spacing(6),
                    )
                    .padding([7, 12])
                    .style(move |t, s| wa_ghost_button(pal, t, s))
                    .on_press(UiMsg::BulkStarSelected),
                    button(
                        row![
                            icons::icon(icons::TRASH, 14.0, pal.danger),
                            text("Delete for me").size(12).color(pal.danger),
                        ]
                        .align_y(Alignment::Center)
                        .spacing(6),
                    )
                    .padding([7, 12])
                    .style(move |t, s| wa_ghost_button(pal, t, s))
                    .on_press(UiMsg::BulkDeleteSelected),
                ]
                .align_y(Alignment::Center)
                .spacing(10),
            )
            .width(Length::Fill)
            .padding([6, 14])
            .style(move |_| container::Style {
                background: Some(Background::Color(pal.bg_chrome)),
                border: Border {
                    color: pal.border_subtle,
                    width: 1.0,
                    radius: 20.0.into(),
                },
                ..Default::default()
            })
            .into()
        } else if let Some((rec, _started)) = &self.voice_recorder {
            let elapsed = rec.duration_secs().round() as u64;
            let is_paused = rec.is_paused();
            let live_peaks = rec.live_waveform_peaks();
            container(
                row![
                    button(icons::icon(icons::TRASH, 18.0, pal.danger))
                        .padding(8)
                        .style(move |t, s| wa_ghost_button(pal, t, s))
                        .on_press(UiMsg::DiscardVoiceRecording),
                    if !is_paused {
                        canvas_fx::pulsing_rec_dot(pal.danger, self.motion_phase)
                    } else {
                        Element::from(text("").size(1))
                    },
                    text(format!(
                        "{} {:02}:{:02}",
                        if is_paused { "Paused" } else { "REC" },
                        elapsed / 60,
                        elapsed % 60
                    ))
                    .size(13)
                    .color(if is_paused { pal.text_muted } else { pal.danger }),
                    canvas_fx::live_mic_bars(
                        live_peaks,
                        if is_paused { pal.text_muted } else { pal.danger },
                    ),
                    button(text(if is_paused { "Resume" } else { "Pause" }).size(11).color(pal.text_primary))
                        .padding([5, 10])
                        .style(move |t, s| wa_ghost_button(pal, t, s))
                        .on_press(UiMsg::TogglePauseVoiceRecording),
                    button(text("Preview").size(11).color(pal.accent))
                        .padding([5, 10])
                        .style(move |t, s| wa_ghost_button(pal, t, s))
                        .on_press(UiMsg::PreviewVoiceRecording),
                    button(
                        row![
                            icons::icon(
                                icons::LOCK,
                                12.0,
                                if self.voice_rec_locked { pal.on_accent } else { pal.text_muted },
                            ),
                            text(if self.voice_rec_locked { "Locked" } else { "Lock" })
                                .size(11)
                                .color(if self.voice_rec_locked { pal.on_accent } else { pal.text_muted }),
                        ]
                        .align_y(Alignment::Center)
                        .spacing(4),
                    )
                    .padding([5, 9])
                    .style(move |t, s| {
                        if self.voice_rec_locked {
                            wa_primary_button(pal, t, s)
                        } else {
                            wa_ghost_button(pal, t, s)
                        }
                    })
                    .on_press(UiMsg::ToggleVoiceRecLock),
                    horizontal_space(),
                    button(
                        row![
                            container(text("1").size(10).color(if self.voice_view_once { pal.accent } else { pal.on_accent }))
                                .center_x(Length::Fixed(16.0))
                                .center_y(Length::Fixed(16.0))
                                .style(move |_| container::Style {
                                    background: Some(Background::Color(if self.voice_view_once {
                                        pal.on_accent
                                    } else {
                                        pal.accent
                                    })),
                                    border: Border { radius: 8.0.into(), ..Default::default() },
                                    ..Default::default()
                                }),
                            text(if self.voice_view_once { "View once · ON" } else { "View once" })
                                .size(11)
                                .color(if self.voice_view_once { pal.on_accent } else { pal.text_primary }),
                        ]
                        .align_y(Alignment::Center)
                        .spacing(5),
                    )
                    .padding([6, 10])
                    .style(move |t, s| {
                        if self.voice_view_once {
                            wa_primary_button(pal, t, s)
                        } else {
                            wa_ghost_button(pal, t, s)
                        }
                    })
                    .on_press(UiMsg::ToggleVoiceViewOnce),
                    button(
                        row![
                            icons::icon(icons::STOP_SQUARE, 14.0, pal.on_accent),
                            text("Send voice note").size(12).color(pal.on_accent),
                        ]
                        .align_y(Alignment::Center)
                        .spacing(6),
                    )
                    .padding([8, 16])
                    .style(move |t, s| wa_primary_button(pal, t, s))
                    .on_press(UiMsg::StopAndSendVoiceRecording),
                ]
                .align_y(Alignment::Center)
                .spacing(12),
            )
            .width(Length::Fill)
            .padding([8, 16])
            .style(move |_| container::Style {
                background: Some(Background::Color(pal.bg_chrome)),
                border: Border {
                    color: pal.danger,
                    width: 1.0,
                    radius: 24.0.into(),
                },
                ..Default::default()
            })
            .into()
        } else {
            // Smooth Mic <-> Send morph transition driven by `composer_send_anim`
            let morph = ease_out_cubic(self.composer_send_anim);
            let is_send = morph >= 0.5;
            let morph_bg = Color {
                r: pal.bg_chrome.r + (pal.accent.r - pal.bg_chrome.r) * morph,
                g: pal.bg_chrome.g + (pal.accent.g - pal.bg_chrome.g) * morph,
                b: pal.bg_chrome.b + (pal.accent.b - pal.bg_chrome.b) * morph,
                a: if is_send { 1.0 } else { morph * 0.85 },
            };
            let send_or_mic: Element<'_, UiMsg> = button(
                container(icons::icon(
                    if is_send { icons::SEND } else { icons::MIC },
                    if is_send { 16.0 } else { 18.0 },
                    if is_send { pal.on_accent } else { pal.text_muted },
                ))
                .center_x(Length::Fixed(34.0))
                .center_y(Length::Fixed(34.0)),
            )
            .padding(0)
            .style(move |_t, s| {
                let bg = if matches!(s, button::Status::Hovered) {
                    if is_send {
                        Color { a: 0.88, ..pal.accent }
                    } else {
                        pal.bg_hover
                    }
                } else {
                    morph_bg
                };
                button::Style {
                    background: Some(Background::Color(bg)),
                    text_color: if is_send { pal.on_accent } else { pal.text_muted },
                    border: Border {
                        radius: 17.0.into(),
                        ..Default::default()
                    },
                    ..Default::default()
                }
            })
            .on_press(if is_send {
                UiMsg::SendMessage
            } else {
                UiMsg::StartVoiceRecording
            })
            .into();

            // Dynamically calculate wrapped visual lines from viewport width so long paragraphs scroll
            // smoothly via mouse wheel/scrollbar AND auto-scroll to the typing cursor without remounting.
            let est_chars_per_line =
                (((self.win_w - self.sidebar_width_px() - 250.0).max(200.0)) / 7.8) as usize;
            let chars_per_line = est_chars_per_line.max(24);
            // `iced::widget::text_editor::Content::text()` always appends a trailing `\n`;
            // strip that single sentinel newline so an empty or 1-line draft measures as 1 line.
            let logical_draft = draft_text
                .strip_suffix('\n')
                .unwrap_or(&draft_text)
                .strip_suffix('\r')
                .unwrap_or_else(|| draft_text.strip_suffix('\n').unwrap_or(&draft_text));
            let raw_visual_lines: usize = logical_draft
                .split('\n')
                .map(|seg| (seg.chars().count() / chars_per_line) + 1)
                .sum::<usize>()
                .max(1);
            let is_single_line = raw_visual_lines <= 1;
            let content_h = if is_single_line {
                30.0
            } else {
                (raw_visual_lines as f32 * 20.0 + 12.0).max(30.0)
            };
            let viewport_h = content_h.min(132.0);
            let enter_is_send = self.settings.enter_is_send;
            let composer_is_empty = trimmed_draft.is_empty();
            let editor = text_editor(&self.composer)
                .placeholder("Type a message")
                .on_action(UiMsg::ComposerAction)
                .key_binding(move |key_press| {
                    if matches!(key_press.status, text_editor::Status::Focused) {
                        if composer_is_empty && matches!(key_press.key, Key::Named(Named::ArrowUp)) {
                            return Some(text_editor::Binding::Custom(UiMsg::EditLastSentMessage));
                        }
                        if key_press.modifiers.command() && !key_press.modifiers.shift() {
                            if let Key::Character(ref ch) = key_press.key {
                                if ch.eq_ignore_ascii_case("b") {
                                    return Some(text_editor::Binding::Custom(UiMsg::ComposerFormat('*')));
                                }
                                if ch.eq_ignore_ascii_case("i") {
                                    return Some(text_editor::Binding::Custom(UiMsg::ComposerFormat('_')));
                                }
                                if ch.eq_ignore_ascii_case("s") {
                                    return Some(text_editor::Binding::Custom(UiMsg::ComposerFormat('~')));
                                }
                                if ch.eq_ignore_ascii_case("v") {
                                    return Some(text_editor::Binding::Custom(UiMsg::PasteClipboardOrImage));
                                }
                            }
                        }
                        let is_enter = matches!(key_press.key, Key::Named(Named::Enter))
                            || matches!(key_press.text.as_deref(), Some("\r" | "\n"));
                        if is_enter {
                            if enter_is_send {
                                if key_press.modifiers.shift() {
                                    return Some(text_editor::Binding::Enter);
                                }
                                return Some(text_editor::Binding::Custom(UiMsg::SendMessage));
                            } else if key_press.modifiers.command() {
                                return Some(text_editor::Binding::Custom(UiMsg::SendMessage));
                            }
                        }
                    }
                    text_editor::Binding::from_key_press(key_press)
                })
                .size(14)
                .height(Length::Fixed(content_h))
                .padding(iced::Padding {
                    top: 5.0,
                    right: 6.0,
                    bottom: 4.0,
                    left: 4.0,
                })
                .style(move |_t, _s| text_editor::Style {
                    background: Background::Color(Color::TRANSPARENT),
                    border: Border::default(),
                    icon: pal.text_muted,
                    placeholder: pal.text_muted,
                    value: pal.text_primary,
                    selection: pal.accent_dim,
                });

            // Always keep `editor` inside the same keyed `scrollable` so crossing line 6 never
            // remounts `text_editor` or drops focus, mouse-wheel scrolling works on any long text,
            // and `auto_scroll_composer()` smoothly tracks the cursor while typing.
            let editor_widget: Element<'_, UiMsg> = scrollable(editor)
                .id(self.composer_scroll_id.clone())
                .direction(scrollable::Direction::Vertical(
                    scrollable::Scrollbar::new()
                        .width(if content_h > 132.0 { 6 } else { 0 })
                        .scroller_width(if content_h > 132.0 { 6 } else { 0 }),
                ))
                .width(Length::Fill)
                .height(Length::Fixed(viewport_h))
                .into();

            let schedule_btn = button(icons::icon(
                icons::CLOCK,
                16.0,
                if pending_sched_count > 0 {
                    pal.accent
                } else {
                    pal.text_muted
                },
            ))
            .padding(6)
            .style(move |t, s| wa_ghost_button(pal, t, s))
            .on_press(UiMsg::OpenInlineModal(InlineModal::Schedule));

            container(
                row![
                    button(icons::icon(
                        icons::ATTACH,
                        17.0,
                        if self.show_attach_menu { pal.accent } else { pal.text_muted }
                    ))
                    .padding(6)
                    .style(move |t, s| wa_ghost_button(pal, t, s))
                    .on_press(UiMsg::ToggleAttachMenu),
                    button(icons::icon(
                        icons::STICKER,
                        17.0,
                        if self.show_picker { pal.accent } else { pal.text_muted }
                    ))
                    .padding(6)
                    .style(move |t, s| wa_ghost_button(pal, t, s))
                    .on_press(UiMsg::TogglePicker),
                    editor_widget,
                    schedule_btn,
                    send_or_mic,
                ]
                .spacing(4)
                .align_y(if is_single_line {
                    Alignment::Center
                } else {
                    Alignment::End
                }),
            )
            .width(Length::Fill)
            .padding([4, 10])
            .style(move |_| container::Style {
                background: Some(Background::Color(pal.bg_chrome)),
                border: Border {
                    color: pal.border_subtle,
                    width: 1.0,
                    radius: 22.0.into(),
                },
                ..Default::default()
            })
            .into()
        };

        let blur_comp = self.privacy_blur.enabled
            && self.privacy_blur.blur_composer
            && !self.hovered_composer;
        let bottom_wrapped: Element<'_, UiMsg> = if blur_comp {
            let comp_preview = if trimmed_draft.is_empty() {
                "Type a message".to_string()
            } else {
                truncate_single_line(&draft_text, 48)
            };
            container(canvas_fx::gaussian_blurred_line(
                &comp_preview,
                pal.text_muted,
                14.0,
                self.privacy_blur.strength.sigma_px(),
            ))
            .width(Length::Fill)
            .padding([12, 20])
            .style(move |_| container::Style {
                background: Some(Background::Color(pal.bg_chrome)),
                border: Border {
                    color: pal.border_subtle,
                    width: 1.0,
                    radius: 24.0.into(),
                },
                ..Default::default()
            })
            .into()
        } else {
            bottom_bar
        };
        chat_col = chat_col.push(
            mouse_area(
                container(bottom_wrapped)
                    .width(Length::Fill)
                    .padding([8, 12])
                    .style(move |_| solid_panel(pal.bg_app, Color::TRANSPARENT, 0.0)),
            )
            .on_enter(UiMsg::HoverComposer(true))
            .on_exit(UiMsg::HoverComposer(false)),
        );

        container(chat_col)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |_| solid_panel(pal.bg_app, Color::TRANSPARENT, 0.0))
            .into()
    }

    fn view_starred_pane(&self, pal: Palette) -> Element<'_, UiMsg> {
        let list: Element<'_, UiMsg> = if self.starred_messages.is_empty() {
            container(
                column![
                    icons::icon(icons::STAR, 28.0, pal.text_muted),
                    text("No starred messages yet").size(16).color(pal.text_primary),
                    text("Open the chevron menu on any message bubble to star it.")
                        .size(13)
                        .color(pal.text_muted),
                ]
                .align_x(Alignment::Center)
                .spacing(8),
            )
            .center_x(Length::Fill)
            .center_y(Length::Fill)
            .height(Length::Fill)
            .into()
        } else {
            scrollable(
                column(self.starred_messages.iter().map(|m| {
                    let preview = match &m.media {
                        Some(att) => att.sidebar_preview(&m.body),
                        None => m.body.clone(),
                    };
                    let chat_jid = m.chat_jid.clone();
                    let msg_id = m.id.clone();
                    container(
                        row![
                            column![
                                text(clean_display_name(&m.sender, m.chat_jid.as_str()))
                                    .size(12)
                                    .color(pal.accent),
                                text(preview).size(14).color(pal.text_primary),
                            ]
                            .spacing(4)
                            .width(Length::Fill),
                            button(text("Open chat").size(12).color(pal.accent))
                                .padding([5, 10])
                                .style(move |t, s| wa_ghost_button(pal, t, s))
                                .on_press(UiMsg::SelectChat(chat_jid)),
                            button(text("Unstar").size(12).color(pal.text_muted))
                                .padding([5, 10])
                                .style(move |t, s| wa_ghost_button(pal, t, s))
                                .on_press(UiMsg::ToggleStarMessage(msg_id)),
                        ]
                        .align_y(Alignment::Center)
                        .spacing(8),
                    )
                    .padding(14)
                    .style(move |_| container::Style {
                        background: Some(Background::Color(pal.bg_list)),
                        border: Border {
                            color: pal.border_subtle,
                            width: 1.0,
                            radius: 10.0.into(),
                        },
                        ..Default::default()
                    })
                    .into()
                }))
                .spacing(10)
                .padding(20),
            )
            .height(Length::Fill)
            .into()
        };

        container(
            column![
                container(
                    row![
                        icons::icon(icons::STAR, 20.0, pal.accent),
                        text("Starred messages").size(18).color(pal.text_primary),
                    ]
                    .align_y(Alignment::Center)
                    .spacing(10),
                )
                .width(Length::Fill)
                .padding([14, 20])
                .style(move |_| solid_panel(pal.bg_chrome, pal.border_subtle, 1.0)),
                list,
            ]
            .width(Length::Fill)
            .height(Length::Fill),
        )
        .width(Length::Fill)
        .height(Length::Fill)
        .style(move |_| solid_panel(pal.bg_app, Color::TRANSPARENT, 0.0))
        .into()
    }

}

fn now_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn now_unix_nanos() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0)
}

fn sha256_hex(bytes: &[u8]) -> String {
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(digest.len() * 2);
    for b in digest {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

fn load_saved_stickers(dir: &PathBuf) -> Vec<LocalSticker> {
    let mut out = Vec::new();
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) == Some("webp") {
                if let Ok(bytes) = std::fs::read(&path) {
                    let sha = sha256_hex(&bytes);
                    out.push(LocalSticker {
                        path,
                        sha256: sha,
                        handle: image::Handle::from_bytes(bytes),
                    });
                }
            }
        }
    }
    out
}

fn convert_to_whatsapp_webp_sticker(src: &PathBuf) -> anyhow::Result<Vec<u8>> {
    let img = ::image::open(src)?;
    let resized = img.thumbnail(512, 512).to_rgba8();
    let mut canvas = ::image::RgbaImage::new(512, 512);
    let offset_x = (512 - resized.width()) / 2;
    let offset_y = (512 - resized.height()) / 2;
    ::image::imageops::overlay(&mut canvas, &resized, i64::from(offset_x), i64::from(offset_y));
    let mut cursor = std::io::Cursor::new(Vec::new());
    ::image::DynamicImage::ImageRgba8(canvas).write_to(&mut cursor, ::image::ImageFormat::WebP)?;
    Ok(cursor.into_inner())
}

fn tinted_avatar_palette(seed: &str) -> (Color, Color) {
    let hash: usize = seed.bytes().fold(0usize, |acc, b| acc.wrapping_add(b as usize));
    match hash % 5 {
        0 => (Color::from_rgb(0.20, 0.11, 0.14), Color::from_rgb(0.97, 0.44, 0.44)),
        1 => (Color::from_rgb(0.09, 0.18, 0.24), Color::from_rgb(0.38, 0.75, 0.98)),
        2 => (Color::from_rgb(0.16, 0.12, 0.24), Color::from_rgb(0.75, 0.52, 0.99)),
        3 => (Color::from_rgb(0.08, 0.21, 0.17), Color::from_rgb(0.20, 0.83, 0.60)),
        _ => (Color::from_rgb(0.23, 0.16, 0.09), Color::from_rgb(0.98, 0.75, 0.15)),
    }
}

fn step_toward(current: f32, target: f32, delta: f32) -> f32 {
    if current < target {
        (current + delta).min(target)
    } else {
        (current - delta).max(target)
    }
}

fn ease_out_cubic(t: f32) -> f32 {
    let clamped = t.clamp(0.0, 1.0);
    1.0 - (1.0 - clamped).powi(3)
}

fn format_phone_jid(raw: &str) -> String {
    if raw.ends_with("@lid") {
        return raw.split('@').next().unwrap_or(raw).to_string();
    }
    let user = raw.split('@').next().unwrap_or(raw);
    let base = user.split(':').next().unwrap_or(user);
    format_e164_digits(base)
}

fn country_from_e164(digits: &str) -> Option<&'static str> {
    if digits.starts_with("62") {
        Some("Indonesia")
    } else if digits.starts_with("60") {
        Some("Malaysia")
    } else if digits.starts_with("65") {
        Some("Singapore")
    } else if digits.starts_with("63") {
        Some("Philippines")
    } else if digits.starts_with("66") {
        Some("Thailand")
    } else if digits.starts_with("84") {
        Some("Vietnam")
    } else if digits.starts_with("91") {
        Some("India")
    } else if digits.starts_with("81") {
        Some("Japan")
    } else if digits.starts_with("82") {
        Some("South Korea")
    } else if digits.starts_with("44") {
        Some("United Kingdom")
    } else if digits.starts_with("49") {
        Some("Germany")
    } else if digits.starts_with("61") {
        Some("Australia")
    } else if digits.starts_with('1') && digits.len() == 11 {
        Some("United States / Canada")
    } else {
        None
    }
}

fn format_e164_digits(digits: &str) -> String {
    if !digits.chars().all(|c| c.is_ascii_digit()) || digits.len() < 8 || digits.len() > 15 {
        return digits.to_string();
    }
    if let Some(rest) = digits.strip_prefix("62") {
        if rest.len() >= 9 {
            let (a, tail) = rest.split_at(3);
            let (b, c) = tail.split_at(tail.len() / 2);
            return format!("+62 {a}-{b}-{c}");
        }
        return format!("+62 {rest}");
    }
    if let Some(rest) = digits.strip_prefix('1') {
        if rest.len() == 10 {
            return format!("+1 ({}) {}-{}", &rest[0..3], &rest[3..6], &rest[6..10]);
        }
    }
    let (cc, rest) = digits.split_at(2);
    if rest.len() >= 7 {
        let (a, tail) = rest.split_at(3);
        let (b, c) = tail.split_at(tail.len() / 2);
        format!("+{cc} {a}-{b}-{c}")
    } else {
        format!("+{cc} {rest}")
    }
}

fn clean_display_name(name: &str, fallback_jid: &str) -> String {
    let raw = if name.is_empty() { fallback_jid } else { name };
    let is_lid = raw.ends_with("@lid") || fallback_jid.ends_with("@lid");
    let user = raw.split('@').next().unwrap_or(raw);
    let base = user.split(':').next().unwrap_or(user);
    if !is_lid && base.chars().all(|c| c.is_ascii_digit()) && base.len() >= 8 && base.len() <= 15 {
        format_e164_digits(base)
    } else {
        base.to_string()
    }
}

fn truncate_single_line(input: &str, max_chars: usize) -> String {
    let flat: String = input
        .chars()
        .map(|c| if matches!(c, '\n' | '\r' | '\t') { ' ' } else { c })
        .collect();
    let mut out = String::new();
    for (i, ch) in flat.trim().chars().enumerate() {
        if i >= max_chars {
            out.push_str("...");
            break;
        }
        out.push(ch);
    }
    out
}

fn filter_pill(
    pal: Palette,
    label: impl Into<String>,
    filter: ChatFilter,
    active: ChatFilter,
) -> Element<'static, UiMsg> {
    let is_active = filter == active;
    button(
        text(label.into())
            .size(12)
            .color(if is_active { pal.accent } else { pal.text_muted }),
    )
    .padding([4, 11])
    .style(move |_theme, status| button::Style {
        background: Some(Background::Color(if is_active {
            pal.accent_dim
        } else if matches!(status, button::Status::Hovered) {
            pal.bg_hover
        } else {
            pal.bg_chrome
        })),
        text_color: if is_active { pal.accent } else { pal.text_muted },
        border: Border {
            color: pal.border_subtle,
            width: 1.0,
            radius: 14.0.into(),
        },
        ..Default::default()
    })
    .on_press(UiMsg::SelectChatFilter(filter))
    .into()
}

fn gsearch_pill(
    pal: Palette,
    label: &'static str,
    filter: SearchMediaFilter,
    active: SearchMediaFilter,
) -> Element<'static, UiMsg> {
    let is_active = filter == active;
    button(
        text(label)
            .size(11)
            .color(if is_active { pal.accent } else { pal.text_muted }),
    )
    .padding([4, 9])
    .style(move |_t, _s| button::Style {
        background: Some(Background::Color(if is_active {
            pal.accent_dim
        } else {
            pal.bg_chrome
        })),
        text_color: if is_active { pal.accent } else { pal.text_muted },
        border: Border {
            color: pal.border_subtle,
            width: 1.0,
            radius: 12.0.into(),
        },
        ..Default::default()
    })
    .on_press(UiMsg::SelectGlobalSearchFilter(filter))
    .into()
}

fn rail_icon_btn(
    pal: Palette,
    outline_svg: &'static [u8],
    filled_svg: &'static [u8],
    tab: SidebarTab,
    active: SidebarTab,
    badge_count: usize,
) -> Element<'static, UiMsg> {
    let is_active = tab == active;
    let color = if is_active { pal.accent } else { pal.text_muted };
    let glyph = if is_active { filled_svg } else { outline_svg };
    let base = button(
        container(icons::icon(glyph, 20.0, color))
            .center_x(40)
            .center_y(40),
    )
    .padding(0)
    .style(move |_theme, status| {
        let bg = if is_active {
            pal.accent_dim
        } else if matches!(status, button::Status::Hovered) {
            pal.bg_hover
        } else {
            pal.bg_chrome
        };
        button::Style {
            background: Some(Background::Color(bg)),
            text_color: color,
            border: Border {
                radius: 20.0.into(),
                ..Default::default()
            },
            ..Default::default()
        }
    })
    .on_press(UiMsg::SelectTab(tab));

    let pill_indicator = container(text(""))
        .width(Length::Fixed(3.0))
        .height(Length::Fixed(if is_active { 20.0 } else { 0.0 }))
        .style(move |_| container::Style {
            background: Some(Background::Color(if is_active {
                pal.accent
            } else {
                Color::TRANSPARENT
            })),
            border: Border {
                radius: 2.0.into(),
                ..Default::default()
            },
            ..Default::default()
        });

    let icon_with_badge: Element<'static, UiMsg> = if badge_count > 0 {
        let badge = container(
            text(if badge_count > 99 {
                "99+".to_string()
            } else {
                badge_count.to_string()
            })
            .size(9)
            .color(pal.on_accent),
        )
        .padding([1, 5])
        .style(move |_| container::Style {
            background: Some(Background::Color(pal.accent)),
            border: Border {
                radius: 9.0.into(),
                ..Default::default()
            },
            ..Default::default()
        });
        stack![
            base,
            container(row![horizontal_space(), badge]).width(Length::Fixed(42.0))
        ]
        .into()
    } else {
        base.into()
    };

    row![pill_indicator, icon_with_badge]
        .align_y(Alignment::Center)
        .spacing(4)
        .into()
}

fn solid_panel(bg: Color, border_color: Color, border_width: f32) -> container::Style {
    container::Style {
        background: Some(Background::Color(bg)),
        border: Border {
            color: border_color,
            width: border_width,
            radius: 0.0.into(),
        },
        ..Default::default()
    }
}

fn spawn_pdf_render_task(
    path: PathBuf,
    pdf_bytes: Arc<Vec<u8>>,
    page_index: usize,
    zoom_pct: u16,
) -> Task<UiMsg> {
    Task::perform(
        async move {
            tokio::task::spawn_blocking(move || {
                crate::file_preview::render_pdf_page_blocking(&pdf_bytes, page_index, zoom_pct)
            })
            .await
            .unwrap_or_else(|e| Err(format!("PDF render task failed: {e}")))
        },
        move |result| UiMsg::PdfPageRendered {
            path: path.clone(),
            page_index,
            zoom_pct,
            result,
        },
    )
}

fn wa_primary_button(pal: Palette, _theme: &Theme, status: button::Status) -> button::Style {
    let bg = match status {
        button::Status::Hovered | button::Status::Pressed => Color { a: 0.88, ..pal.accent },
        _ => pal.accent,
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color: pal.on_accent,
        border: Border {
            radius: 8.0.into(),
            ..Default::default()
        },
        ..Default::default()
    }
}

fn wa_ghost_button(pal: Palette, _theme: &Theme, status: button::Status) -> button::Style {
    let bg = match status {
        button::Status::Hovered | button::Status::Pressed => pal.bg_hover,
        _ => Color::TRANSPARENT,
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color: pal.text_primary,
        border: Border {
            radius: 10.0.into(),
            ..Default::default()
        },
        ..Default::default()
    }
}

fn wa_input_style(pal: Palette, _theme: &Theme, status: text_input::Status) -> text_input::Style {
    let border_color = match status {
        text_input::Status::Focused => pal.accent,
        _ => pal.border_subtle,
    };
    text_input::Style {
        background: Background::Color(pal.bg_chrome),
        border: Border {
            color: border_color,
            width: 1.0,
            radius: 8.0.into(),
        },
        icon: pal.text_muted,
        placeholder: pal.text_muted,
        value: pal.text_primary,
        selection: pal.accent_dim,
    }
}

fn wa_pill_input_style(pal: Palette, _theme: &Theme, _status: text_input::Status) -> text_input::Style {
    text_input::Style {
        background: Background::Color(Color::TRANSPARENT),
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 0.0.into(),
        },
        icon: pal.text_muted,
        placeholder: pal.text_muted,
        value: pal.text_primary,
        selection: pal.accent_dim,
    }
}
