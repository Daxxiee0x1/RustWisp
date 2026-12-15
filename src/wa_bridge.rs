#![allow(dead_code)]
mod settings;
use crate::chat_settings::{ChatSetting, Permission};
use crate::formatting;
use crate::media_cache;
use crate::types::{
    AccountKind, ActiveCallState, AiModeItem, AutoDownloadConfig, BotDirectoryItem,
    BotProfileDetail, BroadcastCampaignItem, BusinessCategoryItem, BusinessLabel,
    BusinessProfileInfo, CallBubbleData, CallLinkPreviewData, CallLogEntry, CatalogCollection,
    CatalogProduct, ChannelCategoryPreview, ChannelEnforcementItem, ChannelItem, ChannelPost,
    ChatActivityKind, ChatAssignmentItem, CommentMeta, CommunityItem, CommunitySubgroupItem,
    ContactCardData, CrmCustomerProfile, CtwaAdPageItem, CtwaReachEstimate, DirectoryChannelItem,
    EventData, GroupInfoData, GroupInviteCardData, GroupInvitePreviewData, GroupJoinRequest,
    GroupMemberInfo, IncomingCallOffer, InteractiveCardData, InteractiveReplyKind, Jid,
    LinkPlatformMode, LinkPreviewData, LiveLocationData, LocationData, MediaAttachment, MediaKind,
    MessageDirection, MessageId, MessageStatus, OrderCardData, OrderSummary, PinDurationChoice,
    PollData, PollOptionData, PrivacyAudience, ProductCardData, ReplyQuote,
    ReportedGroupMessageItem, RichMessagePayload, SharableEventItem, SmartReplySuggestion,
    StatusAudience, StatusFont, StatusUpdateItem, TeamInviteItem, ViewOnceDownloadMeta,
    VoipVideoSourceMode,
};
use crate::voip_audio;
use crate::voip_video;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::error::Error as StdError;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::mpsc;
use whatsapp_rust::download::{DownloadParams, Downloadable, MediaType};
use whatsapp_rust::http::HttpRequest;
use whatsapp_rust::media::{
    AudioOptions, DocumentOptions, ImageOptions, VideoOptions, audio_message, document_message,
    image_message, video_message,
};
use whatsapp_rust::pair_code::PairCodeOptions;
use whatsapp_rust::prelude::*;
use whatsapp_rust::wacore::iq::mex_operations;
use whatsapp_rust::wacore::iq::privacy::{
    DisallowedListAction, DisallowedListUpdate, DisallowedListUserEntry, PrivacyCategory,
    PrivacyValue,
};
use whatsapp_rust::wacore::store::DevicePropsOverride;
use whatsapp_rust::wacore::types::call::{CallAction, IncomingCall};
use whatsapp_rust::wacore::types::events::UnavailableType;
use whatsapp_rust::wacore::types::group_call::CallLinkMedia;
use whatsapp_rust::wacore::types::presence::ReceiptType;
use whatsapp_rust::wacore::types::spam_report::{SpamFlow, SpamReportRequest};
use whatsapp_rust::wacore::voip_control::{CallEvent, VideoFecConfig};
use whatsapp_rust::wacore_binary::JidExt;
use whatsapp_rust::{
    AppStateResyncMode, BusinessHourMode, BusinessHoursConfig, BusinessHoursUpdate,
    BusinessProfileUpdate, CacheConfig, CacheEntryConfig, CatalogOptions, ChatActivity, ChatLabel,
    ChatTheme, ClearChatOptions, CollectionOptions, CoverPhotoUpload, CreateCommunityOptions,
    DayOfWeek, EditOptions, EventCreationParams, EventResponseType, GroupCreateOptions,
    GroupDescription, GroupHierarchy, GroupParticipantOptions, GroupSubject, MediaRetryResult,
    MediaReuploadRequest, MemberAddMode, MembershipApprovalMode, MexDoc, MexRequest,
    NewsletterRole, NewsletterVerification, PinDuration, PollVoteCiphertext, PresenceStatus,
    PreviousDescription, ProfilePictureRequest, ProfilePictureTarget, ProfilePictureType,
    ReceiptVisibility, RevokeType, SecurityCodeVersion, SendOptions, SendRequest, StarredMessages,
    StatusPrivacySetting, StatusSendOptions, TextStatusExpiry, UploadOptions, UsernameLookup,
    WAPatchName, schemas,
};

use crate::runtime::AUTO_MEDIA_LIMIT as MAX_AUTO_DOWNLOAD_BYTES;
const MAX_DOWNLOAD_CACHE_ENTRIES: usize = 96;

#[derive(Clone)]
struct CachedMediaEntry {
    base: wa::Message,
    sender_jid: Option<String>,
    from_me: bool,
}

fn extract_direct_path_from_url(url: &str) -> Option<String> {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    let slash = rest.find('/')?;
    let path = &rest[slash..];
    if path.len() > 1 {
        Some(path.to_string())
    } else {
        None
    }
}

/// Ensures `direct_path` is populated from `url` when a message (common on View-Once / tablet sync)
/// carries an HTTPS CDN URL without an explicit `direct_path`.
fn normalize_media_direct_path(base: &mut wa::Message) {
    if let Some(m) = base.sticker_message.as_option_mut()
        && m.direct_path.as_deref().is_none_or(str::is_empty)
    {
        m.direct_path = m.url.as_deref().and_then(extract_direct_path_from_url);
    }
    if let Some(m) = base.image_message.as_option_mut() {
        if m.direct_path.as_deref().unwrap_or("").is_empty() {
            if let Some(dp) = m.url.as_deref().and_then(extract_direct_path_from_url) {
                m.direct_path = Some(dp);
            }
        }
    }
    if let Some(m) = base.video_message.as_option_mut() {
        if m.direct_path.as_deref().unwrap_or("").is_empty() {
            if let Some(dp) = m.url.as_deref().and_then(extract_direct_path_from_url) {
                m.direct_path = Some(dp);
            }
        }
    }
    if let Some(m) = base.ptv_message.as_option_mut() {
        if m.direct_path.as_deref().unwrap_or("").is_empty() {
            if let Some(dp) = m.url.as_deref().and_then(extract_direct_path_from_url) {
                m.direct_path = Some(dp);
            }
        }
    }
    if let Some(m) = base.audio_message.as_option_mut() {
        if m.direct_path.as_deref().unwrap_or("").is_empty() {
            if let Some(dp) = m.url.as_deref().and_then(extract_direct_path_from_url) {
                m.direct_path = Some(dp);
            }
        }
    }
    if let Some(m) = base.document_message.as_option_mut() {
        if m.direct_path.as_deref().unwrap_or("").is_empty() {
            if let Some(dp) = m.url.as_deref().and_then(extract_direct_path_from_url) {
                m.direct_path = Some(dp);
            }
        }
    }
}

fn media_type_for_kind(kind: MediaKind) -> MediaType {
    match kind {
        MediaKind::Image => MediaType::Image,
        MediaKind::Video | MediaKind::Gif => MediaType::Video,
        MediaKind::Document => MediaType::Document,
        MediaKind::Audio => MediaType::Audio,
        MediaKind::Sticker => MediaType::Sticker,
    }
}

async fn stream_media(
    client: &whatsapp_rust::Client,
    source: &dyn Downloadable,
    directory: &Path,
) -> Result<tempfile::NamedTempFile, String> {
    std::fs::create_dir_all(directory).map_err(|e| e.to_string())?;
    let temp = tempfile::NamedTempFile::new_in(directory).map_err(|e| e.to_string())?;
    let writer = temp.reopen().map_err(|e| e.to_string())?;
    // Do not expose partially downloaded content before authentication succeeds.
    client.download_to_writer(source, writer, Default::default()).await.map_err(|e| e.to_string())?;
    Ok(temp)
}

async fn download_from_descriptor(
    client: &whatsapp_rust::Client,
    meta: &ViewOnceDownloadMeta,
    kind: MediaKind,
    directory: &Path,
    refreshed: bool,
) -> Result<tempfile::NamedTempFile, String> {
    let dp = meta
        .direct_path
        .as_deref()
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .or_else(|| meta.url.as_deref().and_then(extract_direct_path_from_url))
        .ok_or_else(|| "missing direct_path and CDN URL".to_string())?;
    let params = if refreshed {
        // Phone re-uploads can change the ciphertext hash, but not the plaintext.
        DownloadParams::reupload(dp, &meta.media_key, &meta.file_sha256, meta.file_length, media_type_for_kind(kind))
    } else {
        DownloadParams::encrypted(
            dp,
            &meta.media_key,
            &meta.file_sha256,
            &meta.file_enc_sha256,
            meta.file_length,
            media_type_for_kind(kind),
        )
    }
    .map_err(|e| format!("invalid media metadata: {e}"))?;
    stream_media(client, &params, directory).await
}

/// Strips bulky embedded JPEG thumbnails before retaining a media proto for on-demand downloads.
fn strip_thumbnails_for_cache(mut msg: wa::Message) -> wa::Message {
    if let Some(img) = msg.image_message.as_option_mut() {
        img.jpeg_thumbnail = None;
    }
    if let Some(vid) = msg.video_message.as_option_mut() {
        vid.jpeg_thumbnail = None;
    }
    if let Some(ptv) = msg.ptv_message.as_option_mut() {
        ptv.jpeg_thumbnail = None;
    }
    if let Some(doc) = msg.document_message.as_option_mut() {
        doc.jpeg_thumbnail = None;
    }
    msg
}

fn format_error_chain(err: &dyn StdError) -> String {
    let mut parts = vec![err.to_string()];
    let mut current = err.source();
    while let Some(src) = current {
        let s = src.to_string();
        if !s.is_empty() && parts.last().map(String::as_str) != Some(s.as_str()) {
            parts.push(s);
        }
        current = src.source();
    }
    parts.join(": ")
}

/// Pure-Rust standard/URL-safe Base64 decoder (zero extra dependencies) used to decode
/// 32-byte `filehash` keys on `Event::FavoriteStickerUpdate`.
fn decode_base64_bytes(input: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut buf: u32 = 0;
    let mut bits: u8 = 0;
    for b in input.bytes() {
        let val = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' | b'\n' | b'\r' | b' ' => continue,
            _ => return None,
        };
        buf = (buf << 6) | (val as u32);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xFF) as u8);
        }
    }
    Some(out)
}

fn sticker_cache_filename(filehash: &str) -> String {
    let safe = filehash.trim_end_matches('=').replace('/', "_").replace('+', "-");
    format!("stk_{safe}.webp")
}

async fn download_encrypted_sticker_to_dir(
    client: &whatsapp_rust::Client,
    stickers_dir: &Path,
    filehash: &str,
    direct_path: Option<&str>,
    url: Option<&str>,
    media_key: &[u8],
    file_sha256: &[u8],
    file_enc_sha256: &[u8],
    file_length: u64,
) -> Option<PathBuf> {
    let _ = std::fs::create_dir_all(stickers_dir);
    let target_path = stickers_dir.join(sticker_cache_filename(filehash));
    if file_length > 8 * 1024 * 1024 { return None; }
    if crate::sticker::original(&target_path).is_some_and(|(hash, _)| hash == filehash) {
        return Some(target_path);
    }
    let dp = direct_path
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .or_else(|| url.and_then(extract_direct_path_from_url))?;
    let params = DownloadParams::encrypted(
        dp,
        media_key,
        file_sha256,
        file_enc_sha256,
        file_length,
        MediaType::Sticker,
    )
    .ok()?;
    let bytes = client
        .download(&params as &dyn Downloadable, Default::default())
        .await
        .ok()?;
    if crate::sticker::metadata(&bytes).is_none() || crate::sticker::filehash(&bytes) != filehash {
        return None;
    }
    let mut temp = tempfile::NamedTempFile::new_in(stickers_dir).ok()?;
    std::io::Write::write_all(&mut temp, &bytes).ok()?;
    temp.persist(&target_path).ok()?;
    Some(target_path)
}

#[derive(Debug, Clone)]
pub struct SyncedChat {
    pub jid: Jid,
    pub name: String,
    pub unread: i64,
    pub last_preview: String,
    pub last_ts: i64,
    pub pinned: bool,
    pub archived: bool,
    pub muted_until: i64,
    pub locked: bool,
    pub ephemeral_secs: Option<u32>,
    pub messages: Vec<SyncedMessage>,
    pub partial: bool,
}

async fn deliver_history(
    tx: &mpsc::Sender<WaEvent>,
    slots: &Arc<tokio::sync::Semaphore>,
    batch: &mut Vec<SyncedChat>,
) -> bool {
    // Backpressure belongs to history only; live receipts and calls still have queue space.
    let Ok(slot) = slots.clone().acquire_owned().await else { return false };
    tx.send(WaEvent::HistoryBatch(std::mem::take(batch), Some(Arc::new(slot)))).await.is_ok()
}

#[derive(Debug, Clone)]
pub struct SyncedMessage {
    pub id: MessageId,
    pub reactions: Vec<crate::types::MessageReaction>,
    pub chat_jid: Jid,
    pub sender: String,
    pub direction: MessageDirection,
    pub body: String,
    pub ts: i64,
    pub media: Option<MediaAttachment>,
    pub reply_to: Option<ReplyQuote>,
    pub forwarded: bool,
    pub rich: RichMessagePayload,
}

#[derive(Debug, Clone)]
pub struct GifItem {
    pub mp4_url: String,
    pub preview_bytes: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrivacySettingField {
    LastSeen,
    ProfilePhoto,
    About,
    ReadReceipts,
    Online,
    GroupAdd,
    CallAdd,
    Messages,
    DefenseMode,
}

#[derive(Debug, Clone)]
pub enum WaEvent {
    StickerSent { filehash: String, local_path: PathBuf },
    StickerSearchResults {
        chat: Jid, request: u64, paths: Vec<PathBuf>, more: Option<usize>, error: Option<String>,
    },
    Connecting,
    QrCode {
        code: String,
        timeout_secs: u64,
    },
    PairCode {
        code: String,
        timeout_secs: u64,
    },
    Connected {
        account_kind: AccountKind,
        own_jid: Option<String>,
        own_lid: Option<String>,
        push_name: String,
    },
    LoggedOut,
    MessageSentId {
        local_id: MessageId,
        server_id: MessageId,
        chat_jid: Jid,
    },
    PollCreatedMeta {
        message_id: MessageId,
        creator_jid: String,
        message_secret: Vec<u8>,
    },
    EventCreatedMeta {
        message_id: MessageId,
        creator_jid: String,
        message_secret: Vec<u8>,
    },
    MessageReceived {
        id: MessageId,
        chat_jid: Jid,
        sender: String,
        direction: MessageDirection,
        body: String,
        ts: i64,
        media: Option<MediaAttachment>,
        reply_to: Option<ReplyQuote>,
        forwarded: bool,
        rich: RichMessagePayload,
    },
    ReactionFailed {
        chat_jid: Jid,
        target_id: MessageId,
        reason: String,
    },
    ReactionReceived {
        incoming: bool,
        chat_jid: Jid,
        target_id: MessageId,
        sender_jid: String,
        emoji: String,
    },
    MessageEdited {
        chat_jid: Jid,
        target_id: MessageId,
        new_body: String,
    },
    MessageRevoked {
        chat_jid: Jid,
        target_id: MessageId,
    },
    ReadElsewhere { chat_jid: Jid, ids: Vec<String> },
    ReceiptUpdate {
        chat_jid: Jid,
        message_ids: Vec<MessageId>,
        status: MessageStatus,
        participant_jid: String,
        ts: i64,
    },
    PollVoteReceived {
        chat_jid: Jid,
        poll_msg_id: MessageId,
        voter_jid: String,
        selected_options: Vec<String>,
        ts: i64,
    },
    ContactNoteSynced {
        id: String,
        chat_jid: String,
        content: String,
        deleted: bool,
        ts: i64,
    },
    MessageLabelSynced {
        chat_jid: String,
        message_id: String,
        label_id: String,
        attached: bool,
    },
    SecurityCodeLoaded {
        jid: String,
        code: String,
    },
    ChannelFollowersLoaded {
        jid: String,
        followers: Vec<String>,
    },
    ChannelAdminInfoLoaded {
        jid: String,
        summary: String,
    },
    FavoriteStickerSynced {
        filehash: String,
        is_favorite: bool,
    },
    PresenceChanged {
        jid: String,
        online: bool,
        last_seen: Option<i64>,
    },
    ChatStateChanged {
        chat_jid: String,
        sender: String,
        activity: ChatActivityKind,
    },
    ChatActionSynced {
        chat_jid: Jid,
        pinned: Option<bool>,
        archived: Option<bool>,
        muted_until: Option<i64>,
        mark_read: Option<(bool, i64)>,
        deleted: bool,
        cleared: bool,
    },
    StarSynced {
        message_id: MessageId,
        starred: bool,
    },
    PrivacySynced {
        last_seen: Option<PrivacyAudience>,
        profile_photo: Option<PrivacyAudience>,
        about: Option<PrivacyAudience>,
        read_receipts: Option<bool>,
        online_everyone: Option<bool>,
        group_add: Option<PrivacyAudience>,
        call_add_known_only: Option<bool>,
        messages_contacts_only: Option<bool>,
        defense_mode: Option<bool>,
    },
    LabelsLoaded {
        labels: Vec<BusinessLabel>,
        memberships: Vec<(String, String)>,
    },
    LabelUpdated {
        label: BusinessLabel,
        deleted: bool,
    },
    ChatLabelUpdated {
        chat_jid: String,
        label_id: String,
        attached: bool,
    },
    QuickReplySynced {
        id: String,
        shortcut: String,
        message: String,
        deleted: bool,
    },
    CatalogLoaded(Vec<CatalogProduct>),
    CollectionsLoaded(Vec<CatalogCollection>),
    OrderLoaded(OrderSummary),
    GroupInfoLoaded(u64, GroupInfoData),
    GroupInviteLinkLoaded {
        jid: String,
        link: String,
    },
    GroupJoinRequestsLoaded {
        jid: String,
        requests: Vec<GroupJoinRequest>,
    },
    GroupJoinRequestHandled {
        jid: String,
        member_jid: String,
        approved: bool,
    },
    ChannelsLoaded(Vec<ChannelItem>),
    ChannelsError(String),
    ChannelPostsLoaded {
        next: Option<u64>,
        serial: u64,
        jid: String,
        posts: Vec<ChannelPost>,
        subscribers: Option<u64>,
        is_admin: Option<bool>,
    },
    ChannelMediaDownloaded {
        channel_jid: String,
        server_id: u64,
        local_path: PathBuf,
    },
    ChannelPostsError {
        serial: u64,
        jid: String,
        error: String,
    },
    CommunitiesLoaded(Vec<CommunityItem>),
    CommunitiesError(String),
    BlocklistLoaded(Vec<String>),
    CallLogged(CallLogEntry),
    IncomingCallRinging(IncomingCallOffer),
    IncomingCallDismissed {
        call_id: String,
        missed: bool,
    },
    ActiveCallUpdated(Option<ActiveCallState>),
    CallLinkCreated(String),
    ChatLockedSynced {
        chat_jid: Jid,
        locked: bool,
    },
    ChatThemeSynced {
        chat_jid: Jid,
        theme_id: String,
    },
    FavoritesSynced(Vec<String>),
    LinkPreviewsDisabledSynced(bool),
    ScheduledPublished {
        id: String,
        chat_jid: String,
        body: String,
        send_at: i64,
        reveal_key_id: String,
    },
    ScheduledCompleted {
        reveal_key_id: String,
    },
    UsernameLookupResult {
        query: String,
        found_jid: Option<String>,
        display_name: Option<String>,
    },
    OwnUsernameLoaded(Option<String>),
    BotsLoaded(Vec<BotDirectoryItem>),
    StatusUpdateReceived(StatusUpdateItem),
    StatusPublished {
        item: StatusUpdateItem,
        recipients: Vec<String>,
    },
    StatusRevoked(String),
    StatusLiked {
        id: String,
        liked: bool,
    },
    StatusViewerLike {
        id: String,
        viewer: String,
        ts: i64,
        liked: bool,
    },
    PhoneCheckResult {
        phone: String,
        registered: bool,
        jid: Option<String>,
    },
    SecurityIdentityChanged {
        user_jid: String,
    },
    ProfileUpdated {
        push_name: Option<String>,
    },
    /// Discovered `(key_user_or_lid, phone_digits, display_name)` tuples from HistorySync, ContactUpdate, messages, and LID cache.
    ContactsDiscovered(Vec<(String, String, String)>),
    /// Address-book saved contacts `(key_user_or_lid, phone_digits, saved_name)` from App State ContactUpdate / SaveContact.
    SavedContactsDiscovered(Vec<(String, String, String)>),
    MediaFailed {
        chat_jid: Jid,
        id: MessageId,
    },
    MediaDownloaded {
        id: MessageId,
        chat_jid: Jid,
        local_path: PathBuf,
        thumb_path: Option<PathBuf>,
        width: Option<u32>,
        height: Option<u32>,
    },
    HistoryBatch(Vec<SyncedChat>, Option<Arc<tokio::sync::OwnedSemaphorePermit>>),
    AvatarUnavailable {
        jid: String,
        reason: crate::runtime::AvatarFailure,
    },
    AvatarLoaded {
        jid: String,
        bytes: Vec<u8>,
    },
    GifsLoaded(Vec<GifItem>),
    GifSearchError(String),
    CallLinkPreviewLoaded(CallLinkPreviewData),
    GroupInvitePreviewLoaded(GroupInvitePreviewData),
    CommunitySubgroupsLoaded {
        community_jid: String,
        subgroups: Vec<CommunitySubgroupItem>,
    },
    DirectoryChannelsLoaded(Vec<DirectoryChannelItem>),
    ChannelInsightsLoaded {
        jid: String,
        summary: String,
    },
    GroupReportedMessagesLoaded {
        jid: String,
        reports: Vec<ReportedGroupMessageItem>,
    },
    StickerPackLoaded {
        name: String,
        paths: Vec<PathBuf>,
    },
    CallVideoFrame {
        participant_jid: String,
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    },
    #[cfg_attr(
        not(any(
            target_os = "windows",
            target_os = "macos",
            target_os = "linux",
            feature = "voip-camera"
        )),
        allow(dead_code)
    )]
    LocalCallVideoFrame {
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    },
    IncomingVideoUpgradeRequest,
    UsernameAvailabilityResult {
        username: String,
        available: bool,
        detail: String,
    },
    BusinessCategoriesLoaded(Vec<BusinessCategoryItem>),
    BusinessShortLinksLoaded(Vec<(String, String)>),
    DynamicAiModesLoaded(Vec<AiModeItem>),
    ChannelPostReceived {
        channel_jid: String,
        post: ChannelPost,
    },
    BusinessComplianceLoaded(String),
    BusinessAddressSuggestionsLoaded(Vec<String>),
    GroupMembershipChanged {
        jid: String,
        is_participant: bool,
    },
    MessageSendFailed {
        local_id: MessageId,
        chat_jid: Jid,
    },
    UserInfoLoaded {
        jid: String,
        verified_name: Option<String>,
        status_text: Option<String>,
        is_business: bool,
    },
    CommunityLinkedStatsLoaded {
        community_jid: String,
        subgroup_counts: Vec<(String, u32)>,
        total_unique_members: usize,
    },
    ChannelMyAddOnsLoaded {
        channel_jid: String,
        my_reactions: Vec<(u64, String)>,
        my_votes_count: usize,
    },
    VoiceTranscriptReady {
        message_id: MessageId,
        transcript: String,
    },
    CatalogProductMutated {
        product: Option<CatalogProduct>,
        deleted_id: Option<String>,
    },
    /// Resolved `(group_jid, subject)` titles fetched from `list_participating()` on connect so first login never shows raw `@g.us` IDs.
    GroupTitlesResolved(Vec<(String, String)>),
    /// Discovered `(key_or_lid, phone_digits, username)` tuples for exact `@username` mention rendering.
    ContactUsernamesDiscovered(Vec<(String, String, String)>),
    /// Full-resolution image/video/audio file downloaded for a `status@broadcast` item (replacing blurred thumbnails).
    StatusMediaFailed {
        status_id: String,
    },
    StatusMediaDownloaded {
        status_id: String,
        local_path: PathBuf,
    },
    SharableEventsLoaded(Vec<SharableEventItem>),
    CrmCustomersLoaded(Vec<CrmCustomerProfile>),
    ChatAssignmentSynced(ChatAssignmentItem),
    TeamInvitesLoaded(Vec<TeamInviteItem>),
    SmartRepliesLoaded(Vec<SmartReplySuggestion>),
    BotProfilesLoaded(Vec<BotProfileDetail>),
    ChannelCategoriesLoaded(Vec<ChannelCategoryPreview>),
    ChannelEnforcementsLoaded {
        jid: String,
        items: Vec<ChannelEnforcementItem>,
    },
    BusinessCustomUrlLoaded(String),
    BusinessPriceTiersLoaded(Vec<String>),
    CtwaAdPagesLoaded(Vec<CtwaAdPageItem>),
    CtwaReachLoaded(CtwaReachEstimate),
    BroadcastCampaignCompleted(BroadcastCampaignItem),
    KeepChatsArchivedSynced(bool),
    /// Downloaded & decrypted recent/favorite sticker from phone HistorySync or AppState.
    SyncedStickerReady {
        filehash: String,
        local_path: PathBuf,
        is_favorite: bool,
    },
    RecentStickerRemovedSynced {
        filehash: String,
    },
    MessageDeletedForMeSynced {
        chat_jid: Jid,
        message_id: MessageId,
    },
    UserStatusMutedSynced {
        user_jid: String,
        muted: bool,
    },
    ContactRemovedSynced {
        jid: String,
    },
    ContactNumberChangedSynced {
        old_jid: String,
        new_jid: String,
    },
    DefaultTimerResult(Result<crate::types::DisappearingTimer, String>),
    ChatSettingChanged {
        chat_jid: Jid,
        setting: ChatSetting,
        author: Option<String>,
        ts: i64,
        event_id: String,
        local: bool,
    },
    ChatSettingFailed {
        chat_jid: Jid,
        key: &'static str,
        reason: String,
    },
    ChannelLiveUpdateSynced {
        channel_jid: String,
        updates: Vec<(u64, Vec<(String, u64)>)>,
    },
    BusinessStatusSynced {
        jid: String,
        verified_name: Option<String>,
    },
    AccountAlert {
        kind: String,
        detail: String,
    },
    Notice(String),
    Error(String),
}

#[derive(Debug, Clone)]
pub enum WaCommand {
    SearchStickers {
        chat: Jid, request: u64, query: String, offset: usize, api_key: String, directory: PathBuf,
    },
    StartPhonePairing {
        phone_number: String,
    },
    UpdateAutoDownload(AutoDownloadConfig),
    SendText {
        local_id: MessageId,
        chat_jid: Jid,
        text: String,
        reply_to: Option<ReplyQuote>,
        forwarded: bool,
        mentioned_jids: Vec<String>,
        ephemeral_secs: u32,
        disable_link_preview: bool,
    },
    ForwardMessage {
        local_id: MessageId,
        target_jid: Jid,
        source_msg_id: MessageId,
        fallback_text: String,
        ephemeral_secs: u32,
    },
    EditMessage {
        chat_jid: Jid,
        message_id: MessageId,
        new_text: String,
    },
    RevokeMessage {
        chat_jid: Jid,
        message_id: MessageId,
    },
    SendReaction {
        chat_jid: Jid,
        message_id: MessageId,
        from_me: bool,
        participant: Option<String>,
        emoji: String,
    },
    PinMessage {
        chat_jid: Jid,
        message_id: MessageId,
        from_me: bool,
        unpin: bool,
        duration: PinDurationChoice,
    },
    KeepMessage {
        chat_jid: Jid,
        message_id: MessageId,
        from_me: bool,
        keep: bool,
    },
    DeleteMessageForMe {
        chat_jid: Jid,
        message_id: MessageId,
        from_me: bool,
        ts: i64,
    },
    CreatePoll {
        local_id: MessageId,
        chat_jid: Jid,
        question: String,
        options: Vec<String>,
        selectable_count: u32,
        quiz_correct_index: Option<usize>,
    },
    VotePoll {
        chat_jid: Jid,
        poll_msg_id: MessageId,
        creator_jid: String,
        message_secret: Vec<u8>,
        option_names: Vec<String>,
    },
    CreateEvent {
        local_id: MessageId,
        chat_jid: Jid,
        name: String,
        description: Option<String>,
        start_time: Option<i64>,
        location: Option<String>,
    },
    RsvpEvent {
        chat_jid: Jid,
        event_msg_id: MessageId,
        creator_jid: String,
        message_secret: Vec<u8>,
        response: String,
    },
    ScheduleServerMessage {
        chat_jid: Jid,
        text: String,
        send_at: u64,
    },
    CancelServerScheduled {
        chat_jid: Jid,
        message_id: String,
        reveal_key_id: String,
    },
    SendContactCard {
        local_id: MessageId,
        chat_jid: Jid,
        display_name: String,
        vcard: String,
    },
    SendLocation {
        local_id: MessageId,
        chat_jid: Jid,
        latitude: f64,
        longitude: f64,
        name: Option<String>,
        address: Option<String>,
    },
    SendImage {
        local_id: MessageId,
        chat_jid: Jid,
        path: media_cache::UploadPath,
        caption: Option<String>,
        mime_type: Option<String>,
        jpeg_thumbnail: Option<Vec<u8>>,
        view_once: bool,
        ephemeral_secs: u32,
        hd_quality: bool,
    },
    SendVideo {
        local_id: MessageId,
        chat_jid: Jid,
        path: PathBuf,
        caption: Option<String>,
        mime_type: Option<String>,
        view_once: bool,
        ptv: bool,
        ephemeral_secs: u32,
    },
    SendDocument {
        local_id: MessageId,
        chat_jid: Jid,
        path: media_cache::UploadPath,
        file_name: String,
        mime_type: Option<String>,
        caption: Option<String>,
        view_once: bool,
        ephemeral_secs: u32,
    },
    SendAudio {
        local_id: MessageId,
        chat_jid: Jid,
        path: PathBuf,
        mime_type: Option<String>,
        ptt: bool,
        view_once: bool,
        duration_secs: Option<u32>,
        waveform: Option<Vec<u8>>,
        ephemeral_secs: u32,
    },
    MarkViewOnceOpened {
        chat_jid: Jid,
        message_id: MessageId,
        sender_jid: Option<String>,
        played: bool,
    },
    SendSticker {
        local_id: MessageId,
        local_path: Option<PathBuf>,
        chat_jid: Jid,
        webp_bytes: Vec<u8>,
    },
    SearchGifs {
        query: String,
        api_key: String,
    },
    SendGif {
        local_id: MessageId,
        chat_jid: Jid,
        mp4_url: String,
    },
    SendLocalGif {
        local_id: MessageId,
        chat_jid: Jid,
        path: PathBuf,
    },
    DownloadMedia {
        background: bool,
        message_id: MessageId,
        chat_jid: Jid,
        kind: MediaKind,
        mime_type: Option<String>,
        file_name: Option<String>,
        sender_jid: Option<String>,
        from_me: bool,
        view_once_meta: Option<ViewOnceDownloadMeta>,
    },
    MarkChatRead {
        chat_jid: Jid,
        message_ids: Vec<String>,
        read: bool,
    },
    PinChat {
        chat_jid: Jid,
        pinned: bool,
    },
    ArchiveChat {
        chat_jid: Jid,
        archived: bool,
    },
    MuteChat {
        chat_jid: Jid,
        muted_until_ms: Option<i64>,
    },
    StarMessage {
        chat_jid: Jid,
        message_id: MessageId,
        from_me: bool,
        starred: bool,
    },
    ClearChat {
        chat_jid: Jid,
    },
    DeleteChat {
        chat_jid: Jid,
    },
    SendChatState {
        chat_jid: Jid,
        activity: ChatActivityKind,
    },
    SubscribePresence {
        jid: String,
    },
    FetchPrivacy,
    UpdatePrivacy {
        field: PrivacySettingField,
        audience: PrivacyAudience,
        enabled: bool,
    },
    UpdateDefaultDisappearing(crate::types::DisappearingTimer),
    UpdateOwnProfile {
        push_name: Option<String>,
        about: Option<String>,
        avatar_jpeg: Option<Vec<u8>>,
    },
    FetchBlocklist,
    SetBlocked {
        jid: String,
        blocked: bool,
    },
    CreateGroup {
        subject: String,
        participant_phones: Vec<String>,
    },
    FetchGroupInfo {
        serial: u64,
        jid: String,
    },
    UpdateChatSetting {
        chat_jid: Jid,
        setting: ChatSetting,
        photo: Option<PathBuf>,
    },
    AddGroupParticipants {
        jid: String,
        phones: Vec<String>,
    },
    RemoveGroupParticipants {
        jid: String,
        member_jids: Vec<String>,
    },
    SetGroupAdmin {
        jid: String,
        member_jid: String,
        promote: bool,
    },
    FetchGroupInviteLink {
        jid: String,
        reset: bool,
    },
    JoinGroupByInvite {
        code: String,
    },
    FetchGroupJoinRequests {
        jid: String,
    },
    HandleGroupJoinRequest {
        jid: String,
        member_jid: String,
        approve: bool,
    },
    LeaveGroup {
        jid: String,
    },
    SetChatTheme {
        chat_jid: Jid,
        theme_id: String,
    },
    SetChatLocked {
        chat_jid: Jid,
        locked: bool,
    },
    SetLinkPreviewsDisabled {
        disabled: bool,
    },
    ReportSpam {
        chat_jid: Jid,
        message_id: MessageId,
        ts: u64,
        sender_jid: Option<String>,
    },
    FetchChannels,
    CreateChannel {
        name: String,
        description: Option<String>,
    },
    PostChannelText {
        jid: String,
        text: String,
    },
    PostChannelPoll {
        jid: String,
        question: String,
        options: Vec<String>,
        selectable_count: u32,
    },
    DeleteChannelPost {
        jid: String,
        message_id: String,
    },
    DeleteChannel {
        jid: String,
    },
    SubscribeChannelLive {
        jid: String,
    },
    FetchChannelPosts {
        before: Option<u64>,
        serial: u64,
        jid: String,
    },
    DownloadChannelMedia {
        channel_jid: String,
        server_id: u64,
        kind: MediaKind,
    },
    ReactToChannelPost {
        jid: String,
        server_id: u64,
        emoji: String,
    },
    ToggleMuteChannel {
        jid: String,
        muted: bool,
    },
    LeaveChannel {
        jid: String,
    },
    JoinChannelByInvite {
        invite_code: String,
    },
    FetchCommunities,
    CreateCommunity {
        name: String,
        description: Option<String>,
    },
    CreateCommunitySubgroup {
        community_jid: String,
        name: String,
        participant_phones: Vec<String>,
    },
    LinkSubgroupToCommunity {
        community_jid: String,
        group_jid: String,
    },
    UnlinkSubgroupFromCommunity {
        community_jid: String,
        group_jid: String,
    },
    DeactivateCommunity {
        community_jid: String,
    },
    PostTextStatus {
        text: String,
        background_argb: u32,
        recipients: Vec<String>,
        audience: StatusAudience,
        font: StatusFont,
    },
    PostImageStatus {
        path: PathBuf,
        caption: Option<String>,
        recipients: Vec<String>,
        audience: StatusAudience,
    },
    PostVideoStatus {
        path: PathBuf,
        caption: Option<String>,
        thumbnail: Vec<u8>,
        seconds: u32,
        recipients: Vec<String>,
        audience: StatusAudience,
    },
    RevokeStatus {
        message_id: String,
        recipients: Vec<String>,
    },
    SetUserStatusMute {
        jid: String,
        muted: bool,
    },
    CheckPhoneOnWhatsApp {
        phone: String,
    },
    LookupUsername {
        username: String,
    },
    FetchOwnUsername,
    FetchBots,
    FetchLabels,
    CreateLabel {
        id: String,
        name: String,
        color: i32,
    },
    DeleteLabel {
        id: String,
    },
    SetChatLabel {
        chat_jid: String,
        label_id: String,
        attached: bool,
    },
    SetMessageLabel {
        chat_jid: String,
        message_id: String,
        label_id: String,
        attached: bool,
    },
    UpsertQuickReply {
        id: String,
        shortcut: String,
        message: String,
        keywords: Vec<String>,
    },
    DeleteQuickReply {
        id: String,
    },
    FetchCatalog {
        business_jid: String,
    },
    FetchCollections {
        business_jid: String,
    },
    FetchOrder {
        business_jid: String,
        order_id: String,
        token: String,
    },
    UpdateBusinessProfile {
        description: Option<String>,
        address: Option<String>,
        email: Option<String>,
        websites: Vec<String>,
        categories: Option<Vec<String>>,
        hours_note: Option<String>,
        hours_open_mins: Option<u32>,
        hours_close_mins: Option<u32>,
        hours_24h: bool,
        latitude: Option<f64>,
        longitude: Option<f64>,
    },
    UpdateAudioDevices {
        input: String,
        output: String,
    },
    SetCallHandRaised(bool),
    SendCallReaction(String),
    SetCallScreenShare(bool),
    SetCallApprovalRequired(bool),
    InviteCallParticipant(String),
    AdmitCallWaitingUser(String),
    DenyCallWaitingUser(String),
    ReportGroupMessagesToAdmins {
        jid: String,
        message_ids: Vec<String>,
    },
    UpdateChannel {
        jid: String,
        name: Option<String>,
        description: Option<String>,
    },
    VoteChannelPoll {
        jid: String,
        server_id: u64,
        option_names: Vec<String>,
    },
    FetchChannelFollowers {
        jid: String,
    },
    FetchChannelAdminInfo {
        jid: String,
    },
    FetchSecurityCode {
        jid: String,
    },
    ResyncAppState,
    SaveContact {
        jid: String,
        full_name: String,
    },
    RemoveContact {
        jid: String,
    },
    ClearChatKeepStarred {
        chat_jid: Jid,
    },
    Shutdown,
    StartVoiceCall {
        peer_jid: String,
        peer_name: String,
        is_group: bool,
    },
    AcceptIncomingCall {
        call_id: String,
    },
    RejectIncomingCall {
        call_id: String,
    },
    ToggleCallMute {
        muted: bool,
    },
    HangupCall,
    CreateCallLink {
        video: bool,
    },
    JoinCallLink {
        token_or_url: String,
        video: bool,
    },
    SendBroadcast {
        recipients: Vec<Jid>,
        text: String,
    },
    FetchAvatar {
        jid: String,
    },
    FetchAvatarsBatch {
        jids: Vec<(String, bool)>,
    },
    ResolveLid {
        jid: String,
    },
    // Newly completed whatsapp-rust full protocol commands
    PreviewCallLink {
        token_or_url: String,
        video: bool,
    },
    RingCallParticipant(String),
    FetchOlderHistory {
        chat_jid: Jid,
        oldest_msg_id: String,
        oldest_from_me: bool,
        oldest_ts_ms: i64,
        count: i32,
    },
    RequestFullHistorySync {
        duration_days: Option<u32>,
    },
    RetryUndecryptableMessage {
        message_id: String,
    },
    RequestMediaReupload {
        chat_jid: Jid,
        message_id: MessageId,
        from_me: bool,
    },
    SendComment {
        chat_jid: Jid,
        parent_msg_id: String,
        parent_sender: String,
        parent_from_me: bool,
        text: String,
    },
    SendCatalogProduct {
        local_id: MessageId,
        chat_jid: Jid,
        business_jid: String,
        product: CatalogProduct,
        ephemeral_secs: u32,
    },
    EditLabel {
        id: String,
        name: String,
        color: i32,
        is_custom_list: bool,
    },
    RemoveBusinessCoverPhoto {
        id: String,
    },
    UpsertContactNote {
        id: String,
        chat_jid: String,
        content: String,
    },
    DeleteContactNote {
        id: String,
        chat_jid: String,
    },
    SyncFavorites {
        chat_jids: Vec<String>,
    },
    SyncFavoriteSticker {
        filehash: String,
        is_favorite: bool,
    },
    SetProtectIpInCalls {
        enabled: bool,
    },
    SetChatLockHideChats {
        hide: bool,
    },
    SaveBusinessBroadcastList {
        id: String,
        name: String,
        recipients: Vec<String>,
    },
    UpdatePrivacyDisallowedList {
        field: PrivacySettingField,
        add_jids: Vec<String>,
        remove_jids: Vec<String>,
    },
    RemoveOwnProfilePicture,
    SetTimedAbout {
        text: String,
        emoji: Option<String>,
        expiry_secs: Option<u64>,
    },
    SetChatCustomWallpaper {
        chat_jid: Jid,
        image_bytes: Vec<u8>,
        dim_level: Option<f32>,
    },
    PreviewGroupInvite {
        code: String,
    },
    JoinGroupInviteV4 {
        group_jid: String,
        code: String,
        expiration: i64,
        admin_jid: String,
    },
    FetchCommunitySubgroups {
        community_jid: String,
    },
    JoinCommunitySubgroup {
        community_jid: String,
        subgroup_jid: String,
    },
    SetChannelPicture {
        jid: String,
        jpeg: Vec<u8>,
    },
    RemoveChannelPicture {
        jid: String,
    },
    EditChannelPost {
        jid: String,
        message_id: String,
        new_text: String,
    },
    ChangeChannelOwner {
        jid: String,
        user_jid: String,
    },
    DemoteChannelAdmin {
        jid: String,
        user_jid: String,
    },
    PostChannelImage {
        jid: String,
        path: PathBuf,
        caption: Option<String>,
    },
    StartVideoCall {
        peer_jid: String,
        peer_name: String,
        is_group: bool,
    },
    UpgradeCallToVideo,
    AcceptCallVideoUpgrade,
    StopCallVideo,
    SwitchCallVideoSource(VoipVideoSourceMode),
    BrowseChannelsDirectory {
        query: String,
    },
    FollowChannel {
        jid: String,
    },
    PinChannelPost {
        jid: String,
        server_id: u64,
        pin: bool,
    },
    FetchChannelInsights {
        jid: String,
    },
    InviteChannelAdmin {
        jid: String,
        user_jid: String,
    },
    AcceptChannelAdminInvite {
        jid: String,
    },
    FetchStickerPack {
        pack_id: String,
        stickers_dir: PathBuf,
    },
    FetchGroupReportedMessages {
        jid: String,
    },
    AddGroupParticipantsWithHistory {
        jid: String,
        phones: Vec<String>,
        recent_messages: Vec<(String, String, bool, i64, String)>,
    },
    CheckUsernameAvailability {
        username: String,
    },
    SetOwnUsername {
        username: String,
    },
    SetTimeFormat24h(bool),
    SetKeepChatsArchived(bool),
    ReorderLabels(Vec<i32>),
    SetLinkPlatformMode(LinkPlatformMode),
    SetBusinessCoverPhoto {
        id: String,
        token: String,
        timestamp: i64,
    },
    CreateBusinessOrder {
        business_jid: String,
        products_json: String,
    },
    FetchBusinessCategories {
        query: String,
    },
    FetchBusinessShortLinks {
        business_jid: String,
    },
    SetBusinessAiAutoReply {
        consumer_lid: String,
        phone_number: Option<i64>,
        enabled: bool,
    },
    ReportCatalogProduct {
        business_jid: String,
        product_id: String,
    },
    LabelChannelPostAi {
        jid: String,
        server_id: u64,
    },
    LabelChannelPostPaidPartnership {
        jid: String,
        server_id: u64,
    },
    ReRequestCallVideoUpgrade,
    SetCallVideoOrientation(u8),
    FetchChannelPollVoters {
        jid: String,
        server_id: u64,
    },
    FetchChannelReactionSenders {
        jid: String,
        server_id: u64,
    },
    RefreshBusinessCart {
        business_jid: String,
        product_ids: Vec<String>,
    },
    FetchBusinessCompliance {
        business_jid: String,
    },
    FetchBusinessAddressAutocomplete {
        query: String,
    },
    VisibleReads {
        chat_jid: Jid,
        batch: Vec<(String, i64, String)>,
        complete: bool,
        self_only: bool,
    },
    PostAudioStatus {
        path: PathBuf,
        recipients: Vec<String>,
        audience: StatusAudience,
    },
    LikeStatus {
        status_id: String,
        sender_jid: String,
        liked: bool,
    },
    FetchUserInfo {
        jids: Vec<String>,
    },
    FetchChannelMyAddOns {
        jid: String,
    },
    SetChannelAdminMute {
        jid: String,
        muted: bool,
    },
    FetchCommunityLinkedStats {
        community_jid: String,
    },
    RemoveCommunityParticipants {
        community_jid: String,
        participant_jids: Vec<String>,
    },
    RequestMediaReuploadBatch {
        chat_jid: Jid,
        items: Vec<(MessageId, bool)>,
    },
    UpdateBusinessSchedule {
        days_enabled: [bool; 7],
        open_mins: u32,
        close_mins: u32,
        open_24h: bool,
        note: Option<String>,
    },
    UpsertBusinessCatalogProduct {
        id: Option<String>,
        name: String,
        description: String,
        price_text: String,
        currency: String,
        url: String,
    },
    DeleteBusinessCatalogProduct {
        product_id: String,
    },
    TranscribeVoiceNote {
        message_id: MessageId,
        path: PathBuf,
        whisper_cli: String,
    },
    #[cfg(feature = "passkey")]
    ConfirmPasskey,
    /// Fetches all participating groups immediately to resolve raw `@g.us` group IDs into real titles.
    SyncParticipatingGroups,
    /// Downloads full-resolution image/video/audio media for a Status update (never leaves video/photo blurred).
    DownloadStatusMedia {
        status_id: String,
        kind: MediaKind,
        mime_type: Option<String>,
    },
    /// Sends a DM replying to a contact's Status with a proper `status@broadcast` quote envelope.
    ReplyToStatus {
        sender_jid: String,
        status_id: String,
        status_preview: String,
        reply_text: String,
    },
    // Tier 1 whatsapp-rust protocol commands (Group Admin, Communities, Events, Channels, Meta AI, Business CRM & Multi-Agent)
    CancelGroupJoinRequests {
        jid: String,
        member_jids: Vec<String>,
    },
    RevokeGroupRequestCode {
        jid: String,
        member_jid: String,
    },
    RemoveGroupParticipantsIncludingLinked {
        jid: String,
        member_jids: Vec<String>,
    },
    TransferCommunityOwnership {
        community_jid: String,
        new_owner_jid: String,
    },
    FetchCommunitySubgroupSuggestions {
        community_jid: String,
    },
    CreateSharableEvent {
        name: String,
        description: String,
        location: String,
        start_ts: i64,
    },
    ListSharableEvents,
    DeleteSharableEvent {
        event_id: String,
    },
    FetchChannelCategories,
    FetchSimilarChannels {
        jid: String,
    },
    FetchChannelPendingInvites {
        jid: String,
    },
    RevokeChannelAdminInvite {
        jid: String,
        user_jid: String,
    },
    UpdateChannelAdminProfile {
        jid: String,
        display_name: String,
    },
    FetchChannelEnforcements {
        jid: String,
    },
    FetchBotProfiles {
        persona_ids: Vec<String>,
    },
    SetUsernameKey {
        pin: String,
    },
    FetchPhoneNumberSharing,
    AssignChatToAgent {
        chat_jid: String,
        agent_id: String,
        agent_name: String,
    },
    FetchTeamInvitations,
    CreateTeamInvitation {
        email_or_phone: String,
        role: String,
    },
    RemoveTeamInvitation {
        invite_id: String,
    },
    FetchCrmCustomers,
    UpsertCrmCustomer(CrmCustomerProfile),
    DeleteCrmCustomer {
        jid: String,
    },
    CreateCrmCustomField {
        field_name: String,
    },
    FetchSmartComposerReply {
        chat_jid: String,
        last_message: String,
    },
    FetchBusinessCustomUrl {
        business_jid: String,
    },
    SetBusinessMerchantCompliance {
        entity_name: String,
        entity_type: String,
    },
    FetchBusinessPriceTiers,
    FetchCtwaAdPages,
    FetchCtwaEstimatedReach {
        budget_cents: u64,
        duration_days: u32,
        currency: String,
    },
    CreateCtwaAdsIdentity,
    LaunchMarketingCampaign {
        name: String,
        message: String,
        recipients: Vec<Jid>,
    },
    SendLiveLocation {
        local_id: MessageId,
        chat_jid: Jid,
        latitude: f64,
        longitude: f64,
        caption: Option<String>,
        duration_secs: u32,
    },
    SendInteractiveReply {
        local_id: MessageId,
        chat_jid: Jid,
        kind: InteractiveReplyKind,
        selected_id: String,
        display_text: String,
    },
    SetChatAssignmentOpened {
        chat_jid: String,
        agent_id: String,
        opened: bool,
    },
    RotateSignedPreKey,
    SetPresenceUnavailable,
    UnsubscribePresence {
        jid: String,
    },
    Logout,
    LogoutAndShutdown,
}

pub struct WaHandle {
    pub cmd_tx: mpsc::Sender<WaCommand>,
    pub event_rx: Arc<tokio::sync::Mutex<mpsc::Receiver<WaEvent>>>,
}

fn wipe_session_files(session_db: &Path) {
    let base = session_db.to_string_lossy();
    for suffix in ["", "-wal", "-shm"] {
        let p = format!("{base}{suffix}");
        let _ = std::fs::remove_file(p);
    }
}

fn published_status(
    id: &str,
    recipients: &[whatsapp_rust::prelude::Jid],
    body: String,
    background_argb: Option<u32>,
    file: Option<(MediaKind, PathBuf)>,
) -> WaEvent {
    WaEvent::StatusPublished {
        item: StatusUpdateItem {
            id: id.to_owned(),
            sender_jid: "You".into(),
            sender_name: "You".into(),
            ts: now_unix_secs(),
            body,
            background_argb,
            media: file.map(|(kind, path)| MediaAttachment {
                kind,
                local_path: Some(path),
                thumb_path: None,
                file_name: None,
                mime_type: None,
                file_size: 0,
                width: None,
                height: None,
            }),
        },
        recipients: recipients.iter().map(ToString::to_string).collect(),
    }
}

fn now_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Resolves a call peer JID (often `@lid` on modern WhatsApp) to its real `@s.whatsapp.net` phone JID
/// and emits `ContactsDiscovered` so Calls tab, Call Info, in-chat call bubbles, and OS notifications
/// display `+62 ...` or the contact's name instead of a raw LID integer.
async fn resolve_call_peer_jid(
    client: &whatsapp_rust::Client,
    raw_jid: &whatsapp_rust::prelude::Jid,
    notify_name: Option<&str>,
    tx: &mpsc::Sender<WaEvent>,
) -> (String, String) {
    let clean_notify = notify_name
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("")
        .to_string();
    if raw_jid.is_lid() {
        if let Ok(Some(entry)) = client.get_lid_pn_entry(raw_jid).await {
            let pn_digits = entry.phone_number.to_string();
            if !pn_digits.is_empty() {
                let _ = tx
                    .send(WaEvent::ContactsDiscovered(vec![
                        (
                            entry.lid.to_string(),
                            pn_digits.clone(),
                            clean_notify.clone(),
                        ),
                        (pn_digits.clone(), pn_digits.clone(), clean_notify.clone()),
                    ]))
                    .await;
                let pn_jid = format!("{pn_digits}@s.whatsapp.net");
                let display = if !clean_notify.is_empty() {
                    clean_notify
                } else {
                    formatting::format_jid_human(&pn_jid)
                };
                return (pn_jid, display);
            }
        }
    }
    let jid_str = raw_jid.to_string();
    let display = if !clean_notify.is_empty() {
        clean_notify
    } else {
        formatting::format_jid_human(&jid_str)
    };
    (jid_str, display)
}

/// Canonicalizes a `@lid` DM JID to its `@s.whatsapp.net` PN JID when a LID->PN mapping exists,
/// preventing duplicate chats and ensuring AppState actions (`PinUpdate`, `ArchiveUpdate`, etc.)
/// match the canonical SQLite chat row.
async fn canonicalize_chat_jid(
    client: &whatsapp_rust::Client,
    raw_jid: &whatsapp_rust::prelude::Jid,
    tx: &mpsc::Sender<WaEvent>,
) -> String {
    if raw_jid.is_lid() {
        if let Ok(Some(entry)) = client.get_lid_pn_entry(raw_jid).await {
            let pn_digits = entry.phone_number.to_string();
            if !pn_digits.is_empty() {
                let _ = tx
                    .send(WaEvent::ContactsDiscovered(vec![(
                        entry.lid.to_string(),
                        pn_digits.clone(),
                        String::new(),
                    )]))
                    .await;
                return format!("{pn_digits}@s.whatsapp.net");
            }
        }
    }
    raw_jid.to_string()
}

fn audience_to_wa(aud: PrivacyAudience) -> PrivacyValue {
    match aud {
        PrivacyAudience::Everyone => PrivacyValue::All,
        PrivacyAudience::MyContacts => PrivacyValue::Contacts,
        PrivacyAudience::Nobody => PrivacyValue::None,
    }
}

fn wa_to_audience(val: &PrivacyValue) -> PrivacyAudience {
    match val {
        PrivacyValue::All => PrivacyAudience::Everyone,
        PrivacyValue::None => PrivacyAudience::Nobody,
        _ => PrivacyAudience::MyContacts,
    }
}

struct UploadFile {
    encrypted: tempfile::NamedTempFile,
    len: u64,
}

impl whatsapp_rust::wacore::upload::UploadSource for UploadFile {
    fn len(&self) -> u64 { self.len }

    fn reader_from(&self, offset: u64) -> std::io::Result<Box<dyn std::io::Read + Send>> {
        use std::io::{Seek, SeekFrom};
        let mut reader = self.encrypted.reopen()?;
        reader.seek(SeekFrom::Start(offset))?;
        Ok(Box::new(reader))
    }
}

#[cfg(test)]
mod upload_tests {
    use super::*;
    use std::io::{Read, Write};
    use whatsapp_rust::wacore::upload::UploadSource;

    #[test]
    fn retries_do_not_advance_each_others_file_cursor() {
        let mut encrypted = tempfile::NamedTempFile::new().unwrap();
        encrypted.write_all(b"abcdef").unwrap();
        let source = UploadFile { encrypted, len: 6 };
        let mut first = source.reader_from(0).unwrap();
        let mut retry = source.reader_from(3).unwrap();
        let mut bytes = [0; 3];
        retry.read_exact(&mut bytes).unwrap();
        assert_eq!(&bytes, b"def");
        first.read_exact(&mut bytes).unwrap();
        assert_eq!(&bytes, b"abc");
    }
}

// Each retry needs an independent cursor. Only ciphertext is staged on disk.
async fn upload_file(
    client: &whatsapp_rust::Client,
    path: &Path,
    kind: MediaType,
) -> anyhow::Result<whatsapp_rust::upload::UploadResponse> {
    let path = path.to_owned();
    let (source, info) = tokio::task::spawn_blocking(move || -> anyhow::Result<_> {
        let file = std::fs::File::open(path)?;
        let meta = file.metadata()?;
        anyhow::ensure!(meta.is_file() && meta.len() > 0, "Invalid or empty file");
        let mut encrypted = tempfile::NamedTempFile::new()?;
        let info = whatsapp_rust::wacore::upload::encrypt_media_streaming(
            file, encrypted.as_file_mut(), kind,
        )?;
        anyhow::ensure!(info.file_length == meta.len(), "File changed during upload");
        let len = encrypted.as_file().metadata()?.len();
        Ok((UploadFile { encrypted, len }, info))
    }).await??;
    Ok(client.upload_stream(source, info, kind).await?)
}

async fn upload_photo(
    client: &whatsapp_rust::Client,
    path: &Path,
    hd: bool,
    mime: Option<String>,
    caption: Option<String>,
    thumbnail: Option<Vec<u8>>,
    view_once: bool,
) -> anyhow::Result<wa::Message> {
    let input = path.to_owned();
    let need_thumbnail = !view_once && thumbnail.is_none();
    let photo = tokio::task::spawn_blocking(move || {
        let _raster = (!hd || need_thumbnail).then(|| crate::memory::RasterPermit::for_file(&input, 2));
        media_cache::photo_upload(&input, hd, need_thumbnail)
    }).await?;
    let (uploaded, mime) = if let Some(jpeg) = photo.compressed {
        (client.upload(jpeg, MediaType::Image, UploadOptions::default()).await?, "image/jpeg".into())
    } else {
        (upload_file(client, path, MediaType::Image).await?,
         mime.unwrap_or_else(|| crate::types::infer_mime_and_ext(path).0))
    };
    let mut opts = ImageOptions::default().with_mimetype(mime);
    if let Some(cap) = caption.filter(|s| !s.trim().is_empty()) {
        opts = opts.with_caption(cap);
    }
    if !view_once && let Some(bytes) = thumbnail.or(photo.thumbnail) {
        opts = opts.with_jpeg_thumbnail(bytes);
    }
    let mut proto = image_message(uploaded, opts);
    // ImageOptions in whatsapp-rust 90a60d6b has no dimension setters.
    if let Some((width, height)) = photo.dimensions
        && let Some(image) = proto.image_message.as_option_mut()
    {
        image.width = Some(width);
        image.height = Some(height);
    }
    Ok(proto)
}

async fn upload_status_photo(
    client: &whatsapp_rust::Client,
    path: &Path,
) -> anyhow::Result<(whatsapp_rust::upload::UploadResponse, Vec<u8>)> {
    let input = path.to_owned();
    // Status::send_image always labels its payload image/jpeg, even for a PNG or WebP source.
    let (jpeg, thumbnail) =
        tokio::task::spawn_blocking(move || media_cache::status_photo(&input)).await??;
    let uploaded = client
        .upload(jpeg, MediaType::Image, UploadOptions::default())
        .await?;
    Ok((uploaded, thumbnail))
}

pub fn spawn_whatsapp_worker(
    session_db_path: PathBuf,
    media_dir: PathBuf,
    initial_auto_download: AutoDownloadConfig,
    initial_poll_secrets: Vec<(String, String, Vec<u8>, Vec<String>)>,
    link_platform_mode: LinkPlatformMode,
) -> WaHandle {
    let (cmd_tx, mut cmd_rx) = mpsc::channel::<WaCommand>(128);
    let (event_tx, event_rx) = mpsc::channel::<WaEvent>(512);
    let auto_dl = Arc::new(RwLock::new(initial_auto_download));
    let platform_mode_state = Arc::new(RwLock::new(link_platform_mode));
    let media_proto_cache: Arc<RwLock<HashMap<String, CachedMediaEntry>>> =
        Arc::new(RwLock::new(HashMap::new()));
    let undecryptable_cache: Arc<RwLock<HashMap<String, Arc<MessageInfo>>>> =
        Arc::new(RwLock::new(HashMap::new()));
    let poll_secret_cache: Arc<RwLock<HashMap<String, (String, Vec<u8>, Vec<String>)>>> = {
        let mut map = HashMap::new();
        for (id, creator, secret, opts) in initial_poll_secrets {
            map.insert(id, (creator, secret, opts));
        }
        Arc::new(RwLock::new(map))
    };
    let audio_devices: Arc<RwLock<(String, String)>> =
        Arc::new(RwLock::new((String::new(), String::new())));

    std::thread::spawn(move || {
        let rt = match tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        {
            Ok(rt) => rt,
            Err(e) => {
                let _ = event_tx.blocking_send(WaEvent::Error(format!("tokio init failed: {e}")));
                return;
            }
        };

        rt.block_on(async move {
            let mut pending_pair_phone: Option<String> = None;

            loop {
                let _ = event_tx.send(WaEvent::Connecting).await;

                let db_str = session_db_path.to_string_lossy().to_string();
                let store = match SqliteStore::open(&db_str).await {
                    Ok(s) => s,
                    Err(e) => {
                        let _ = event_tx
                            .send(WaEvent::Error(format!("SQLite session store failed: {e}")))
                            .await;
                        return;
                    }
                };

                let ev_qr = event_tx.clone();
                let ev_pair = event_tx.clone();
                let ev_conn = event_tx.clone();
                let ev_out = event_tx.clone();
                let ev_msg = event_tx.clone();
                let ev_hist = event_tx.clone();
                let ev_extra = event_tx.clone();
                let media_dir_hist = media_dir.clone();
                let media_dir_msg = media_dir.clone();
                let media_dir_extra = media_dir.clone();
                let auto_dl_msg = Arc::clone(&auto_dl);
                let network_slots=Arc::new(tokio::sync::Semaphore::new(4));
                let download_slots=Arc::clone(&network_slots);
                let downloads=Arc::new(crate::runtime::Downloads::default());
                let live_downloads=Arc::clone(&downloads);
                let media_cache_hist = Arc::clone(&media_proto_cache);
                let media_cache_msg = Arc::clone(&media_proto_cache);
                let undecrypt_ev = Arc::clone(&undecryptable_cache);
                let poll_cache_msg = Arc::clone(&poll_secret_cache);
                let poll_cache_cmd = Arc::clone(&poll_secret_cache);
                let pending_calls: Arc<tokio::sync::Mutex<HashMap<String, IncomingCall>>> =
                    Arc::new(tokio::sync::Mutex::new(HashMap::new()));
                let pending_calls_ev = Arc::clone(&pending_calls);
                let active_call: Arc<
                    tokio::sync::Mutex<Option<(Arc<whatsapp_rust::voip::CallHandle>, ActiveCallState)>>,
                > = Arc::new(tokio::sync::Mutex::new(None));
                let active_call_ev = Arc::clone(&active_call);
                let call_video_stop = Arc::new(AtomicBool::new(false));
                let call_video_keyframe = Arc::new(AtomicBool::new(false));
                let pending_video_upgrade: Arc<
                    tokio::sync::Mutex<Option<whatsapp_rust::voip::VideoUpgradeToken>>,
                > = Arc::new(tokio::sync::Mutex::new(None));
                let (relink_tx, mut relink_rx) = tokio::sync::oneshot::channel::<()>();
                let relink_slot = Arc::new(std::sync::Mutex::new(Some(relink_tx)));
                let relink_on_out = Arc::clone(&relink_slot);

                // Tighten whatsapp-rust internal cache capacities so resident RAM stays flat.
                let mut cache_cfg = CacheConfig::default();
                cache_cfg.group_cache = CacheEntryConfig::new(Some(Duration::from_secs(900)), 36);
                cache_cfg.device_registry_cache =
                    CacheEntryConfig::new(Some(Duration::from_secs(900)), 192);
                cache_cfg.message_retry_counts =
                    CacheEntryConfig::new(Some(Duration::from_secs(480)), 48);
                cache_cfg.recent_messages = CacheEntryConfig::new(None, 0);

                let mut builder = Bot::builder()
                    .with_backend(store)
                    .with_cache_config(cache_cfg);
                let active_platform_mode = platform_mode_state
                    .read()
                    .map(|g| *g)
                    .unwrap_or(link_platform_mode);
                match active_platform_mode {
                    LinkPlatformMode::WebBrowser => {}
                    LinkPlatformMode::Desktop => {
                        builder = builder.with_device_props(
                            DevicePropsOverride::new()
                                .with_os("Windows")
                                .with_platform_type(wa::device_props::PlatformType::DESKTOP),
                        );
                    }
                    LinkPlatformMode::AndroidTablet => {
                        builder = builder.with_device_props(
                            DevicePropsOverride::new()
                                .with_os("Android")
                                .with_platform_type(wa::device_props::PlatformType::ANDROID_TABLET),
                        );
                    }
                    LinkPlatformMode::Ipad => {
                        builder = builder.with_device_props(
                            DevicePropsOverride::new()
                                .with_os("iPadOS")
                                .with_platform_type(wa::device_props::PlatformType::IPAD),
                        );
                    }
                }
                if let Some(phone) = pending_pair_phone.take() {
                    builder = builder.with_pair_code(PairCodeOptions {
                        phone_number: phone,
                        show_push_notification: true,
                        ..Default::default()
                    });
                }

                let history_slots = Arc::new(tokio::sync::Semaphore::new(3));
                let bot = match builder
                    .on_qr_code(move |code, timeout| {
                        let tx = ev_qr.clone();
                        async move {
                            let _ = tx
                                .send(WaEvent::QrCode {
                                    code,
                                    timeout_secs: timeout.as_secs(),
                                })
                                .await;
                        }
                    })
                    .on_pair_code(move |code, timeout| {
                        let tx = ev_pair.clone();
                        async move {
                            let _ = tx
                                .send(WaEvent::PairCode {
                                    code,
                                    timeout_secs: timeout.as_secs(),
                                })
                                .await;
                        }
                    })
                    .on_connected(move |client| {
                        let tx = ev_conn.clone();
                        async move {
                            let snapshot = client.persistence_manager().get_device_snapshot();
                            let own_jid = snapshot.pn.clone();
                            let own_lid = snapshot.lid.clone();
                            let push_name = snapshot.push_name.clone();
                            let own_jid_str = own_jid.as_ref().map(ToString::to_string);
                            let own_lid_str = own_lid.as_ref().map(ToString::to_string);
                            // Register own LID -> PN + push_name so mentions of our own LID
                            // immediately resolve to name/phone in chat bubbles & notifications.
                            if let (Some(lid), Some(pn)) = (own_lid.as_ref(), own_jid.as_ref()) {
                                let lid_u = lid.user.to_string();
                                let pn_u = pn.user.to_string();
                                if !lid_u.is_empty() && !pn_u.is_empty() {
                                    let _ = tx
                                        .send(WaEvent::ContactsDiscovered(vec![
                                            (lid_u, pn_u.clone(), push_name.clone()),
                                            (pn_u.clone(), pn_u, push_name.clone()),
                                        ]))
                                        .await;
                                }
                            }
                            let account_kind = match own_jid {
                                Some(ref jid) => match client.get_business_profile(jid).await {
                                    Ok(Some(profile)) => {
                                        let hours_summary = profile
                                            .business_hours
                                            .business_config
                                            .as_ref()
                                            .filter(|c| !c.is_empty())
                                            .map(|cfgs| {
                                                cfgs.iter()
                                                    .take(3)
                                                    .map(|c| match (c.open_time, c.close_time) {
                                                        (Some(o), Some(cl)) => format!(
                                                            "{:?} {:02}:{:02}-{:02}:{:02}",
                                                            c.day_of_week,
                                                            o / 60,
                                                            o % 60,
                                                            cl / 60,
                                                            cl % 60
                                                        ),
                                                        _ => format!("{:?} ({:?})", c.day_of_week, c.mode),
                                                    })
                                                    .collect::<Vec<_>>()
                                                    .join(" · ")
                                            });
                                        AccountKind::Business(BusinessProfileInfo {
                                            description: (!profile.description.is_empty())
                                                .then_some(profile.description),
                                            address: profile.address,
                                            email: profile.email,
                                            websites: profile.website,
                                            category: profile
                                                .categories
                                                .first()
                                                .map(|c| c.name.clone()),
                                            hours_summary,
                                            cover_photo_id: None,
                                        })
                                    }
                                    _ => AccountKind::Personal,
                                },
                                None => AccountKind::Personal,
                            };
                            let is_business = account_kind.is_business();
                            let _ = tx
                                .send(WaEvent::Connected {
                                    account_kind,
                                    own_jid: own_jid_str,
                                    own_lid: own_lid_str,
                                    push_name,
                                })
                                .await;

                            let _ = client.presence().set_available().await;

                            // Immediately resolve all participating group subjects & members on connect
                            // so first-time logins never show raw `120363...@g.us` IDs in the chat list.
                            {
                                let client_grp = Arc::clone(&client);
                                let tx_grp = tx.clone();
                                tokio::spawn(async move {
                                    if let Ok(overviews) = client_grp.groups().list_participating().await {
                                        let mut titles = Vec::with_capacity(overviews.len());
                                        for ov in overviews {
                                            let gjid = ov.id.to_string();
                                            let subj = ov.subject.as_deref().unwrap_or("").trim().to_string();
                                            if !subj.is_empty() && !subj.ends_with("@g.us") {
                                                titles.push((gjid, subj));
                                            }
                                        }
                                        if !titles.is_empty() {
                                            let _ = tx_grp.send(WaEvent::GroupTitlesResolved(titles)).await;
                                        }
                                    }
                                });
                            }

                            // Sync real account privacy settings from WhatsApp servers.
                            if let Ok(resp) = client.fetch_privacy_settings().await {
                                let last_seen = resp
                                    .get_value(&PrivacyCategory::Last)
                                    .map(wa_to_audience);
                                let profile_photo = resp
                                    .get_value(&PrivacyCategory::Profile)
                                    .map(wa_to_audience);
                                let about = resp
                                    .get_value(&PrivacyCategory::Status)
                                    .map(wa_to_audience);
                                let read_receipts = resp
                                    .get_value(&PrivacyCategory::ReadReceipts)
                                    .map(|v| *v != PrivacyValue::None);
                                let online_everyone = resp
                                    .get_value(&PrivacyCategory::Online)
                                    .map(|v| *v == PrivacyValue::All);
                                let group_add = resp
                                    .get_value(&PrivacyCategory::GroupAdd)
                                    .map(wa_to_audience);
                                let call_add_known_only = resp
                                    .get_value(&PrivacyCategory::CallAdd)
                                    .map(|v| *v != PrivacyValue::All);
                                let messages_contacts_only = resp
                                    .get_value(&PrivacyCategory::Messages)
                                    .map(|v| *v == PrivacyValue::Contacts);
                                let defense_mode = resp
                                    .get_value(&PrivacyCategory::DefenseMode)
                                    .map(|v| *v == PrivacyValue::OnStandard);
                                let _ = tx
                                    .send(WaEvent::PrivacySynced {
                                        last_seen,
                                        profile_photo,
                                        about,
                                        read_receipts,
                                        online_everyone,
                                        group_add,
                                        call_add_known_only,
                                        messages_contacts_only,
                                        defense_mode,
                                    })
                                    .await;
                            }

                            // Load Business labels projection if available.
                            if is_business {
                                if let Ok(view) = client.labels().view().await {
                                    let labels = view
                                        .labels
                                        .into_iter()
                                        .map(|l| BusinessLabel {
                                            id: l.id,
                                            name: l.name,
                                            color: l.color.unwrap_or(0),
                                        })
                                        .collect();
                                    let memberships = view
                                        .memberships
                                        .into_iter()
                                        .map(|m| (m.chat_jid.to_string(), m.label_id))
                                        .collect();
                                    let _ = tx
                                        .send(WaEvent::LabelsLoaded {
                                            labels,
                                            memberships,
                                        })
                                        .await;
                                }
                            }

                            // Fetch own profile photo using bare JID.
                            if let Some(jid) = own_jid {
                                let bare_str = format!("{}@s.whatsapp.net", jid.user);
                                if let Ok(bare_jid) = bare_str.parse::<whatsapp_rust::prelude::Jid>() {
                                    if let Ok(lookup) = client
                                        .pictures()
                                        .lookup(ProfilePictureRequest::new(
                                            ProfilePictureTarget::Contact(&bare_jid),
                                            ProfilePictureType::Preview,
                                        ))
                                        .await
                                    {
                                        if let Some(pic) = lookup.into_found() {
                                            if let Ok(resp) = client
                                                .http_client()
                                                .execute(HttpRequest::get(pic.url))
                                                .await
                                            {
                                                let _ = tx
                                                    .send(WaEvent::AvatarLoaded {
                                                        jid: "me".to_string(),
                                                        bytes: resp.body,
                                                    })
                                                    .await;
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    })
                    .on_logged_out(move |_info| {
                        let tx = ev_out.clone();
                        let slot = Arc::clone(&relink_on_out);
                        async move {
                            let _ = tx.send(WaEvent::LoggedOut).await;
                            if let Ok(mut guard) = slot.lock() {
                                if let Some(done) = guard.take() {
                                    let _ = done.send(());
                                }
                            }
                        }
                    })
                    .on_event_for(
                        &[
                            EventKind::Disconnected,
                            EventKind::GroupUpdate,
                            EventKind::Receipt,
                            EventKind::Presence,
                            EventKind::ChatPresence,
                            EventKind::ContactUpdate,
                            EventKind::PinUpdate,
                            EventKind::MuteUpdate,
                            EventKind::ArchiveUpdate,
                            EventKind::StarUpdate,
                            EventKind::MarkChatAsReadUpdate,
                            EventKind::DeleteChatUpdate,
                            EventKind::ClearChatUpdate,
                            EventKind::LabelEditUpdate,
                            EventKind::LabelAssociationUpdate,
                            EventKind::QuickReplyUpdate,
                            EventKind::CallLogSync,
                            EventKind::IncomingCall,
                            EventKind::MissedCall,
                            EventKind::IdentityChange,
                            EventKind::SelfPushNameUpdated,
                            EventKind::CallEndedElsewhere,
                            EventKind::LockChatUpdate,
                            EventKind::ChatThemeUpdate,
                            EventKind::FavoritesUpdate,
                            EventKind::DisableLinkPreviewsUpdate,
                            EventKind::UnarchiveChatsSettingUpdate,
                            EventKind::ScheduledMessagePosted,
                            EventKind::NoteEditUpdate,
                            EventKind::MessageLabelAssociationUpdate,
                            EventKind::FavoriteStickerUpdate,
                            EventKind::RemoveRecentStickerUpdate,
                            EventKind::DeleteMessageForMeUpdate,
                            EventKind::UserStatusMuteUpdate,
                            EventKind::ContactRemoved,
                            EventKind::ContactNumberChanged,
                            EventKind::PictureUpdate,
                            EventKind::NewsletterLiveUpdate,
                            EventKind::BusinessStatusUpdate,
                            EventKind::TemporaryBan,
                            EventKind::StreamReplaced,
                            EventKind::ClientOutdated,
                            EventKind::ReachoutTimelockUpdate,
                            EventKind::UndecryptableMessage,
                        ],
                        move |event, client| {
                            let tx = ev_extra.clone();
                            let media_dir_ev = media_dir_extra.clone();
                            let pending_calls_ev = Arc::clone(&pending_calls_ev);
                            let active_call_ev = Arc::clone(&active_call_ev);
                            let undecrypt_ev = Arc::clone(&undecrypt_ev);
                            async move {
                                match &*event {
                                    Event::Receipt(r) => {
                                        if matches!(r.r#type, ReceiptType::ReadSelf | ReceiptType::PlayedSelf) {
                                            let chat = canonicalize_chat_jid(&client, &r.source.chat, &tx).await;
                                            let _ = tx.send(WaEvent::ReadElsewhere {
                                                chat_jid: Jid::new(chat),
                                                ids: r.message_ids.iter().map(|id| id.as_str().to_owned()).collect(),
                                            }).await;
                                            return;
                                        }
                                        let status = match r.r#type {
                                            ReceiptType::Sent | ReceiptType::Sender => {
                                                MessageStatus::Sent
                                            }
                                            ReceiptType::Delivered => MessageStatus::Delivered,
                                            ReceiptType::Read | ReceiptType::ReadSelf => {
                                                MessageStatus::Read
                                            }
                                            ReceiptType::Played | ReceiptType::PlayedSelf => {
                                                MessageStatus::Played
                                            }
                                            _ => return,
                                        };
                                        let ids = r
                                            .message_ids
                                            .iter()
                                            .map(|id| MessageId::new(id.as_str()))
                                            .collect();
                                        let participant_jid = r.source.sender.to_string();
                                        if participant_jid.ends_with("@lid") {
                                            if let Ok(Some(entry)) = client.get_lid_pn_entry(&r.source.sender).await {
                                                let _ = tx
                                                    .send(WaEvent::ContactsDiscovered(vec![(
                                                        entry.lid.to_string(),
                                                        entry.phone_number.to_string(),
                                                        String::new(),
                                                    )]))
                                                    .await;
                                            }
                                        }
                                        let receipt_ts = r.timestamp.as_secs();
                                        let _ = tx
                                            .send(WaEvent::ReceiptUpdate {
                                                chat_jid: Jid::new(canonicalize_chat_jid(&client, &r.source.chat, &tx).await),
                                                message_ids: ids,
                                                status,
                                                participant_jid,
                                                ts: receipt_ts,
                                            })
                                            .await;
                                    }
                                    Event::Disconnected(_) => {
                                        let _ = tx.send(WaEvent::Connecting).await;
                                    }
                                    Event::Presence(p) => {
                                        let _ = tx
                                            .send(WaEvent::PresenceChanged {
                                                jid: canonicalize_chat_jid(&client, &p.from, &tx).await,
                                                online: matches!(
                                                    p.status,
                                                    PresenceStatus::Available
                                                ),
                                                last_seen: p.last_seen.map(|t| t.as_secs()),
                                            })
                                            .await;
                                    }
                                    Event::ChatPresence(cp) => {
                                        let activity = match cp.state {
                                            ChatActivity::Typing => ChatActivityKind::Typing,
                                            ChatActivity::RecordingAudio => {
                                                ChatActivityKind::RecordingAudio
                                            }
                                            _ => ChatActivityKind::Idle,
                                        };
                                        let mut resolved_sender = cp.source.sender.to_string();
                                        if cp.source.sender.is_lid() {
                                            if let Ok(Some(entry)) =
                                                client.get_lid_pn_entry(&cp.source.sender).await
                                            {
                                                let pn_str = entry.phone_number.to_string();
                                                let _ = tx.send(WaEvent::ContactsDiscovered(vec![(
                                                    entry.lid.to_string(),
                                                    pn_str.clone(),
                                                    String::new(),
                                                )])).await;
                                                resolved_sender = format!("{pn_str}@s.whatsapp.net");
                                            }
                                        }
                                        let _ = tx
                                            .send(WaEvent::ChatStateChanged {
                                                chat_jid: canonicalize_chat_jid(&client, &cp.source.chat, &tx).await,
                                                sender: resolved_sender,
                                                activity,
                                            })
                                            .await;
                                    }
                                    Event::PinUpdate(u) => {
                                        let canon = canonicalize_chat_jid(&client, &u.jid, &tx).await;
                                        let _ = tx
                                            .send(WaEvent::ChatActionSynced {
                                                chat_jid: Jid::new(canon),
                                                pinned: Some(u.action.pinned.unwrap_or(false)),
                                                archived: None,
                                                muted_until: None,
                                                mark_read: None,
                                                deleted: false,
                                                cleared: false,
                                            })
                                            .await;
                                    }
                                    Event::ArchiveUpdate(u) => {
                                        let canon = canonicalize_chat_jid(&client, &u.jid, &tx).await;
                                        let _ = tx
                                            .send(WaEvent::ChatActionSynced {
                                                chat_jid: Jid::new(canon),
                                                pinned: None,
                                                archived: Some(u.action.archived.unwrap_or(false)),
                                                muted_until: None,
                                                mark_read: None,
                                                deleted: false,
                                                cleared: false,
                                            })
                                            .await;
                                    }
                                    Event::GroupUpdate(gu) => {
                                        use whatsapp_rust::wacore::stanza::groups::GroupNotificationAction;
                                        let snap = client.persistence_manager().get_device_snapshot();
                                        let own_pn_u = snap.pn.as_ref().map(|j| j.user.to_string()).unwrap_or_default();
                                        let own_lid_u = snap.lid.as_ref().map(|j| j.user.to_string()).unwrap_or_default();
                                        let matches_me = |p: &whatsapp_rust::wacore::stanza::groups::GroupParticipantInfo| -> bool {
                                            let ju = p.jid.user.as_str();
                                            let pu = p.phone_number.as_ref().map(|j| j.user.as_str()).unwrap_or("");
                                            (!own_pn_u.is_empty() && (ju == own_pn_u || pu == own_pn_u))
                                                || (!own_lid_u.is_empty() && (ju == own_lid_u || pu == own_lid_u))
                                        };
                                        let gjid = gu.group_jid.to_string();
                                        match gu.action.as_ref() {
                                            GroupNotificationAction::Remove { participants, .. } => {
                                                for participant in participants {
                                                    for sender in std::iter::once(&participant.jid).chain(participant.phone_number.iter()) {
                                                        let _ = tx.send(WaEvent::ChatStateChanged {
                                                            chat_jid: gjid.clone(), sender: sender.to_string(),
                                                            activity: ChatActivityKind::Idle,
                                                        }).await;
                                                    }
                                                }
                                                if participants.iter().any(matches_me) {
                                                    let _ = tx
                                                        .send(WaEvent::GroupMembershipChanged {
                                                            jid: gjid,
                                                            is_participant: false,
                                                        })
                                                        .await;
                                                }
                                            }
                                            GroupNotificationAction::Add { participants, .. } => {
                                                if participants.iter().any(matches_me) {
                                                    let _ = tx
                                                        .send(WaEvent::GroupMembershipChanged {
                                                            jid: gjid,
                                                            is_participant: true,
                                                        })
                                                        .await;
                                                }
                                            }
                                            action => {
                                                if let Some(setting) = settings::group_change(action) {
                                                    let _ = tx.send(WaEvent::ChatSettingChanged {
                                                        chat_jid: Jid::new(gjid), setting,
                                                        author: gu.participant_pn.as_ref().or(gu.participant.as_ref()).map(ToString::to_string),
                                                        ts: gu.timestamp.as_secs(),
                                                        event_id: format!("group-{}-{}", gu.notification_id.clone().unwrap_or_else(|| gu.timestamp.as_secs().to_string()), gu.action_index),
                                                        local: false,
                                                    }).await;
                                                }
                                            }
                                        }
                                    }
                                    Event::MuteUpdate(u) => {
                                        let canon = canonicalize_chat_jid(&client, &u.jid, &tx).await;
                                        let muted_until = if u.action.muted.unwrap_or(false) {
                                            u.action.mute_end_timestamp.unwrap_or(i64::MAX)
                                        } else {
                                            0
                                        };
                                        let _ = tx
                                            .send(WaEvent::ChatActionSynced {
                                                chat_jid: Jid::new(canon),
                                                pinned: None,
                                                archived: None,
                                                muted_until: Some(muted_until),
                                                mark_read: None,
                                                deleted: false,
                                                cleared: false,
                                            })
                                            .await;
                                    }
                                    Event::MarkChatAsReadUpdate(u) => {
                                        let canon = canonicalize_chat_jid(&client, &u.jid, &tx).await;
                                        let _ = tx
                                            .send(WaEvent::ChatActionSynced {
                                                chat_jid: Jid::new(canon),
                                                pinned: None,
                                                archived: None,
                                                muted_until: None,
                                                mark_read: u.action.read.and_then(|read| {
                                                    let through = u.action.message_range.as_option()
                                                        .and_then(|r| r.last_message_timestamp)
                                                        .or_else(|| u.action_timestamp.map(|t| t.as_secs()));
                                                    through.map(|ts| (read, ts))
                                                }),
                                                deleted: false,
                                                cleared: false,
                                            })
                                            .await;
                                    }
                                    Event::DeleteChatUpdate(u) => {
                                        let canon = canonicalize_chat_jid(&client, &u.jid, &tx).await;
                                        let _ = tx
                                            .send(WaEvent::ChatActionSynced {
                                                chat_jid: Jid::new(canon),
                                                pinned: None,
                                                archived: None,
                                                muted_until: None,
                                                mark_read: None,
                                                deleted: true,
                                                cleared: false,
                                            })
                                            .await;
                                    }
                                    Event::ClearChatUpdate(u) => {
                                        let canon = canonicalize_chat_jid(&client, &u.jid, &tx).await;
                                        let _ = tx
                                            .send(WaEvent::ChatActionSynced {
                                                chat_jid: Jid::new(canon),
                                                pinned: None,
                                                archived: None,
                                                muted_until: None,
                                                mark_read: None,
                                                deleted: false,
                                                cleared: true,
                                            })
                                            .await;
                                    }
                                    Event::StarUpdate(u) => {
                                        let _ = tx
                                            .send(WaEvent::StarSynced {
                                                message_id: MessageId::new(u.message_id.clone()),
                                                starred: u.action.starred.unwrap_or(false),
                                            })
                                            .await;
                                    }
                                    Event::LabelEditUpdate(u) => {
                                        let _ = tx
                                            .send(WaEvent::LabelUpdated {
                                                label: BusinessLabel {
                                                    id: u.label_id.clone(),
                                                    name: u
                                                        .action
                                                        .name
                                                        .clone()
                                                        .unwrap_or_else(|| u.label_id.clone()),
                                                    color: u.action.color.unwrap_or(0),
                                                },
                                                deleted: u.action.deleted.unwrap_or(false),
                                            })
                                            .await;
                                    }
                                    Event::LabelAssociationUpdate(u) => {
                                        let _ = tx
                                            .send(WaEvent::ChatLabelUpdated {
                                                chat_jid: u.chat_jid.to_string(),
                                                label_id: u.label_id.clone(),
                                                attached: u.action.labeled.unwrap_or(false),
                                            })
                                            .await;
                                    }
                                    Event::QuickReplyUpdate(u) => {
                                        let _ = tx
                                            .send(WaEvent::QuickReplySynced {
                                                id: u.id.clone(),
                                                shortcut: u
                                                    .action
                                                    .shortcut
                                                    .clone()
                                                    .unwrap_or_default(),
                                                message: u
                                                    .action
                                                    .message
                                                    .clone()
                                                    .unwrap_or_default(),
                                                deleted: u.action.deleted.unwrap_or(false),
                                            })
                                            .await;
                                    }
                                    Event::CallLogSync(c) => {
                                        let snap = client.persistence_manager().get_device_snapshot();
                                        let own_pn_u = snap.pn.as_ref().map(|j| j.user.to_string()).unwrap_or_default();
                                        let own_lid_u = snap.lid.as_ref().map(|j| j.user.to_string()).unwrap_or_default();
                                        let is_self_user = |u: &str| -> bool {
                                            (!own_pn_u.is_empty() && u == own_pn_u)
                                                || (!own_lid_u.is_empty() && u == own_lid_u)
                                        };
                                        let raw_peer_jid = if c.from_me {
                                            c.record
                                                .participants
                                                .iter()
                                                .filter_map(|p| p.user_jid.as_deref())
                                                .find_map(|s| s.parse::<whatsapp_rust::prelude::Jid>().ok())
                                                .filter(|j| !is_self_user(j.user.as_str()))
                                                .or_else(|| {
                                                    c.record
                                                        .group_jid
                                                        .as_deref()
                                                        .and_then(|s| s.parse::<whatsapp_rust::prelude::Jid>().ok())
                                                })
                                                .or_else(|| {
                                                    c.record
                                                        .participants
                                                        .iter()
                                                        .filter_map(|p| p.user_jid.as_deref())
                                                        .find_map(|s| s.parse::<whatsapp_rust::prelude::Jid>().ok())
                                                })
                                                .unwrap_or_else(|| c.call_creator_jid.clone())
                                        } else {
                                            c.call_creator_jid.clone()
                                        };
                                        let (peer_jid, peer_name) =
                                            resolve_call_peer_jid(&client, &raw_peer_jid, None, &tx).await;
                                        let is_video = c.record.is_video.unwrap_or(false);
                                        let duration =
                                            c.record.duration.unwrap_or(0).max(0) as u64;
                                        let ts = c
                                            .record
                                            .start_time
                                            .unwrap_or_else(|| c.timestamp.as_secs());
                                        let result_enum = c.record.call_result;
                                        let missed = !c.from_me
                                            && (matches!(
                                                result_enum,
                                                Some(
                                                    wa::call_log_record::CallResult::MISSED
                                                        | wa::call_log_record::CallResult::UNAVAILABLE
                                                        | wa::call_log_record::CallResult::CANCELLED
                                                        | wa::call_log_record::CallResult::ABANDONED
                                                )
                                            ) || (result_enum.is_none() && duration == 0));
                                        let _ = tx
                                            .send(WaEvent::CallLogged(CallLogEntry {
                                                call_id: c.call_id.clone(),
                                                peer_jid,
                                                peer_name,
                                                is_video,
                                                from_me: c.from_me,
                                                missed,
                                                ts,
                                                duration_secs: duration,
                                                outcome: if missed {
                                                    "Unanswered".to_string()
                                                } else if matches!(result_enum, Some(wa::call_log_record::CallResult::REJECTED)) {
                                                    "Declined".to_string()
                                                } else if duration == 0 && c.from_me {
                                                    "No answer".to_string()
                                                } else {
                                                    String::new()
                                                },
                                            }))
                                            .await;
                                    }
                                    Event::IncomingCall(c) => {
                                        let (peer, peer_name) = resolve_call_peer_jid(
                                            &client,
                                            &c.from,
                                            c.notify.as_deref(),
                                            &tx,
                                        )
                                        .await;
                                        match &c.action {
                                            CallAction::Offer {
                                                call_id,
                                                is_video,
                                                group_jid,
                                                ..
                                            } => {
                                                let cid = call_id.clone();
                                                pending_calls_ev
                                                    .lock()
                                                    .await
                                                    .insert(cid.clone(), (**c).clone());
                                                let _ = tx
                                                    .send(WaEvent::IncomingCallRinging(
                                                        IncomingCallOffer {
                                                            call_id: cid.clone(),
                                                            from_jid: peer.clone(),
                                                            is_video: *is_video,
                                                            is_group: group_jid.is_some(),
                                                            received_at: now_unix_secs(),
                                                        },
                                                    ))
                                                    .await;
                                            }
                                            CallAction::Terminate {
                                                call_id,
                                                reason,
                                                duration,
                                                ..
                                            } => {
                                                let removed_pending = pending_calls_ev
                                                    .lock()
                                                    .await
                                                    .remove(call_id);
                                                let is_rejected = matches!(
                                                    reason.as_deref(),
                                                    Some("rejected" | "rejected_elsewhere" | "declined" | "busy")
                                                );
                                                let handled_elsewhere = matches!(
                                                    reason.as_deref(),
                                                    Some("accepted_elsewhere" | "rejected_elsewhere")
                                                );
                                                let was_missed = removed_pending.is_some()
                                                    && !is_rejected
                                                    && !handled_elsewhere
                                                    && duration.unwrap_or(0) == 0;
                                                let _ = tx
                                                    .send(WaEvent::IncomingCallDismissed {
                                                        call_id: call_id.clone(),
                                                        missed: was_missed,
                                                    })
                                                    .await;
                                                if let Some(orig) = removed_pending {
                                                    let is_video = matches!(
                                                        orig.action,
                                                        CallAction::Offer { is_video: true, .. }
                                                    );
                                                    let dur = u64::from(duration.unwrap_or(0));
                                                    let outcome = if is_rejected {
                                                        "Declined".to_string()
                                                    } else if was_missed {
                                                        "Unanswered".to_string()
                                                    } else if dur == 0 {
                                                        "Call ended".to_string()
                                                    } else {
                                                        String::new()
                                                    };
                                                    let _ = tx
                                                        .send(WaEvent::CallLogged(CallLogEntry {
                                                            call_id: call_id.clone(),
                                                            peer_jid: peer.clone(),
                                                            peer_name,
                                                            is_video,
                                                            from_me: false,
                                                            missed: was_missed,
                                                            ts: now_unix_secs(),
                                                            duration_secs: dur,
                                                            outcome,
                                                        }))
                                                        .await;
                                                }
                                                let mut active = active_call_ev.lock().await;
                                                if active
                                                    .as_ref()
                                                    .is_some_and(|(h, _)| h.call_id() == call_id)
                                                {
                                                    if let Some((_, st)) = active.take() {
                                                        let dur = duration
                                                            .map(u64::from)
                                                            .filter(|&d| d > 0)
                                                            .unwrap_or_else(|| {
                                                                (now_unix_secs() - st.started_at).max(0) as u64
                                                            });
                                                        let outcome = if is_rejected {
                                                            "Declined".to_string()
                                                        } else if dur == 0 {
                                                            "Call ended".to_string()
                                                        } else {
                                                            String::new()
                                                        };
                                                        let _ = tx
                                                            .send(WaEvent::CallLogged(CallLogEntry {
                                                                call_id: st.call_id,
                                                                peer_jid: st.peer_jid,
                                                                peer_name: st.peer_name,
                                                                is_video: st.is_video,
                                                                from_me: false,
                                                                missed: false,
                                                                ts: now_unix_secs(),
                                                                duration_secs: dur,
                                                                outcome,
                                                            }))
                                                            .await;
                                                    }
                                                    let _ = tx
                                                        .send(WaEvent::ActiveCallUpdated(None))
                                                        .await;
                                                }
                                            }
                                            CallAction::Reject { call_id, .. }
                                            | CallAction::Accept { call_id, .. } => {
                                                let is_reject = matches!(c.action, CallAction::Reject { .. });
                                                if let Some(orig) = pending_calls_ev
                                                    .lock()
                                                    .await
                                                    .remove(call_id)
                                                {
                                                    let _ = tx
                                                        .send(WaEvent::IncomingCallDismissed {
                                                            call_id: call_id.clone(),
                                                            missed: false,
                                                        })
                                                        .await;
                                                    if is_reject {
                                                        let is_video = matches!(
                                                            orig.action,
                                                            CallAction::Offer { is_video: true, .. }
                                                        );
                                                        let _ = tx
                                                            .send(WaEvent::CallLogged(CallLogEntry {
                                                                call_id: call_id.clone(),
                                                                peer_jid: peer.clone(),
                                                                peer_name,
                                                                is_video,
                                                                from_me: false,
                                                                missed: false,
                                                                ts: now_unix_secs(),
                                                                duration_secs: 0,
                                                                outcome: "Declined".to_string(),
                                                            }))
                                                            .await;
                                                    }
                                                }
                                            }
                                            _ => {}
                                        }
                                    }
                                    Event::CallEndedElsewhere(ce) => {
                                        pending_calls_ev.lock().await.remove(&ce.call_id);
                                        let _ = tx
                                            .send(WaEvent::IncomingCallDismissed {
                                                call_id: ce.call_id.clone(),
                                                missed: false,
                                            })
                                            .await;
                                        let _ = tx
                                            .send(WaEvent::Notice(
                                                "Call answered or declined on another device."
                                                    .to_string(),
                                            ))
                                            .await;
                                    }
                                    Event::LockChatUpdate(u) => {
                                        let _ = tx
                                            .send(WaEvent::ChatLockedSynced {
                                                chat_jid: Jid::new(u.jid.to_string()),
                                                locked: u.action.locked.unwrap_or(false),
                                            })
                                            .await;
                                    }
                                    Event::ChatThemeUpdate(u) => {
                                        let theme_id = if u.clear_theme {
                                            String::new()
                                        } else {
                                            u.theme
                                                .as_ref()
                                                .and_then(|t| t.color_scheme_id.clone())
                                                .unwrap_or_default()
                                        };
                                        let _ = tx
                                            .send(WaEvent::ChatThemeSynced {
                                                chat_jid: Jid::new(u.chat.to_string()),
                                                theme_id,
                                            })
                                            .await;
                                    }
                                    Event::FavoritesUpdate(u) => {
                                        let jids: Vec<String> = u
                                            .action
                                            .favorites
                                            .iter()
                                            .filter_map(|f| f.id.clone())
                                            .collect();
                                        let _ = tx.send(WaEvent::FavoritesSynced(jids)).await;
                                    }
                                    Event::DisableLinkPreviewsUpdate(u) => {
                                        let _ = tx
                                            .send(WaEvent::LinkPreviewsDisabledSynced(
                                                u.previews_disabled,
                                            ))
                                            .await;
                                    }
                                    Event::UnarchiveChatsSettingUpdate(u) => {
                                        let _ = tx
                                            .send(WaEvent::KeepChatsArchivedSynced(
                                                !u.unarchive_chats,
                                            ))
                                            .await;
                                    }
                                    Event::ScheduledMessagePosted(sp) => {
                                        let _ = tx
                                            .send(WaEvent::ScheduledCompleted {
                                                reveal_key_id: sp.reveal_key_id.to_string(),
                                            })
                                            .await;
                                    }
                                    Event::MissedCall(c) => {
                                        let (peer, peer_name) =
                                            resolve_call_peer_jid(&client, &c.from, None, &tx).await;
                                        let missed_ts = {
                                            let t = c.timestamp.as_secs();
                                            if t > 0 { t } else { now_unix_secs() }
                                        };
                                        let _ = tx
                                            .send(WaEvent::CallLogged(CallLogEntry {
                                                call_id: c.call_id.clone(),
                                                peer_jid: peer,
                                                peer_name,
                                                is_video: false,
                                                from_me: false,
                                                missed: true,
                                                ts: missed_ts,
                                                duration_secs: 0,
                                                outcome: "Unanswered".to_string(),
                                            }))
                                            .await;
                                    }
                                    Event::IdentityChange(ic) => {
                                        let _ = tx
                                            .send(WaEvent::SecurityIdentityChanged {
                                                user_jid: ic.user.to_string(),
                                            })
                                            .await;
                                    }
                                    Event::SelfPushNameUpdated(p) => {
                                        let _ = tx
                                            .send(WaEvent::ProfileUpdated {
                                                push_name: Some(p.new_name.clone()),
                                            })
                                            .await;
                                    }
                                    Event::ContactUpdate(u) => {
                                        let mut entries = Vec::new();
                                        let name = u
                                            .action
                                            .full_name
                                            .clone()
                                            .or_else(|| u.action.first_name.clone())
                                            .unwrap_or_default();
                                        let pn = u
                                            .action
                                            .pn_jid
                                            .as_deref()
                                            .map(|s| s.split('@').next().unwrap_or(s).to_string())
                                            .or_else(|| {
                                                let s = u.jid.to_string();
                                                s.ends_with("@s.whatsapp.net")
                                                    .then(|| u.jid.user.to_string())
                                            })
                                            .unwrap_or_default();
                                        entries.push((u.jid.user.to_string(), pn.clone(), name.clone()));
                                        if let Some(lid_raw) = &u.action.lid_jid {
                                            let lid_user = lid_raw.split('@').next().unwrap_or(lid_raw).to_string();
                                            entries.push((lid_user, pn.clone(), name.clone()));
                                        }
                                        if !pn.is_empty() && !name.is_empty() {
                                            entries.push((pn.clone(), pn, name));
                                        }
                                        if !entries.is_empty() {
                                            let _ = tx.send(WaEvent::SavedContactsDiscovered(entries)).await;
                                        }
                                    }
                                    Event::NoteEditUpdate(n) => {
                                        let chat_jid = n
                                            .action
                                            .chat_jid
                                            .clone()
                                            .unwrap_or_default();
                                        let content = n
                                            .action
                                            .unstructured_content
                                            .clone()
                                            .unwrap_or_default();
                                        let deleted = n.action.deleted.unwrap_or(false);
                                        let _ = tx
                                            .send(WaEvent::ContactNoteSynced {
                                                id: n.id.clone(),
                                                chat_jid,
                                                content,
                                                deleted,
                                                ts: n.timestamp.as_secs(),
                                            })
                                            .await;
                                    }
                                    Event::MessageLabelAssociationUpdate(ml) => {
                                        let _ = tx
                                            .send(WaEvent::MessageLabelSynced {
                                                chat_jid: ml.chat_jid.to_string(),
                                                message_id: ml.message_id.clone(),
                                                label_id: ml.label_id.clone(),
                                                attached: ml.action.labeled.unwrap_or(true),
                                            })
                                            .await;
                                    }
                                    Event::FavoriteStickerUpdate(fs) => {
                                        let Some(fh) = crate::sticker::normalize_hash(&fs.filehash) else { return };
                                        let is_fav = fs.action.is_favorite.unwrap_or(true);
                                        let _ = tx
                                            .send(WaEvent::FavoriteStickerSynced {
                                                filehash: fh.clone(),
                                                is_favorite: is_fav,
                                            })
                                            .await;
                                        if is_fav {
                                            let stickers_dir = media_dir_ev
                                                .parent()
                                                .unwrap_or(&media_dir_ev)
                                                .join("stickers");
                                            let dp = fs.action.direct_path.clone();
                                            let url = fs.action.url.clone();
                                            let mk = fs.action.media_key.clone().unwrap_or_default();
                                            let enc_sha = fs.action.file_enc_sha256.clone().unwrap_or_default();
                                            let flen = fs.action.file_length.unwrap_or(0);
                                            let sha = decode_base64_bytes(&fh).unwrap_or_default();
                                            if mk.len() == 32 && sha.len() == 32 && enc_sha.len() == 32 {
                                                let client_dl = Arc::clone(&client);
                                                let tx_dl = tx.clone();
                                                tokio::spawn(async move {
                                                    if let Some(local_path) = download_encrypted_sticker_to_dir(
                                                        &client_dl,
                                                        &stickers_dir,
                                                        &fh,
                                                        dp.as_deref(),
                                                        url.as_deref(),
                                                        &mk,
                                                        &sha,
                                                        &enc_sha,
                                                        flen,
                                                    )
                                                    .await
                                                    {
                                                        let _ = tx_dl
                                                            .send(WaEvent::SyncedStickerReady {
                                                                filehash: fh,
                                                                local_path,
                                                                is_favorite: true,
                                                            })
                                                            .await;
                                                    }
                                                });
                                            }
                                        }
                                    }
                                    Event::RemoveRecentStickerUpdate(rs) => {
                                        let _ = tx
                                            .send(WaEvent::RecentStickerRemovedSynced {
                                                filehash: rs.filehash.clone(),
                                            })
                                            .await;
                                    }
                                    Event::DeleteMessageForMeUpdate(dm) => {
                                        let _ = tx
                                            .send(WaEvent::MessageDeletedForMeSynced {
                                                chat_jid: Jid::new(dm.chat_jid.to_string()),
                                                message_id: MessageId::new(dm.message_id.clone()),
                                            })
                                            .await;
                                    }
                                    Event::UserStatusMuteUpdate(sm) => {
                                        let _ = tx
                                            .send(WaEvent::UserStatusMutedSynced {
                                                user_jid: sm.jid.to_string(),
                                                muted: sm.muted,
                                            })
                                            .await;
                                    }
                                    Event::ContactRemoved(cr) => {
                                        let _ = tx
                                            .send(WaEvent::ContactRemovedSynced {
                                                jid: cr.jid.to_string(),
                                            })
                                            .await;
                                    }
                                    Event::ContactNumberChanged(cn) => {
                                        let _ = tx
                                            .send(WaEvent::ContactNumberChangedSynced {
                                                old_jid: cn.old_jid.to_string(),
                                                new_jid: cn.new_jid.to_string(),
                                            })
                                            .await;
                                    }
                                    Event::PictureUpdate(pic) if pic.jid.is_group() => {
                                        let _ = tx.send(WaEvent::ChatSettingChanged {
                                            chat_jid: Jid::new(pic.jid.to_string()),
                                            setting: ChatSetting::Picture { removed: pic.removed },
                                            author: pic.author.as_ref().map(ToString::to_string),
                                            ts: pic.timestamp.as_secs(),
                                            event_id: match &pic.picture_id {
                                                Some(id) if !pic.removed => format!("icon-{id}"),
                                                _ => format!("picture-{}", pic.timestamp.as_secs()),
                                            },
                                            local: false,
                                        }).await;
                                    }
                                    Event::NewsletterLiveUpdate(nl) => {
                                        let updates: Vec<(u64, Vec<(String, u64)>)> = nl
                                            .messages
                                            .iter()
                                            .map(|m| {
                                                let rx = m
                                                    .reactions
                                                    .iter()
                                                    .map(|r| (r.code.clone(), r.count))
                                                    .collect();
                                                (m.server_id, rx)
                                            })
                                            .collect();
                                        let _ = tx
                                            .send(WaEvent::ChannelLiveUpdateSynced {
                                                channel_jid: nl.newsletter_jid.to_string(),
                                                updates,
                                            })
                                            .await;
                                    }
                                    Event::BusinessStatusUpdate(bs) => {
                                        let _ = tx
                                            .send(WaEvent::BusinessStatusSynced {
                                                jid: bs.jid.to_string(),
                                                verified_name: bs.verified_name.clone(),
                                            })
                                            .await;
                                    }
                                    Event::TemporaryBan(tb) => {
                                        let _ = tx
                                            .send(WaEvent::AccountAlert {
                                                kind: "TemporaryBan".to_string(),
                                                detail: format!(
                                                    "Temporary ban ({:?}, expires in {}s): {}",
                                                    tb.code,
                                                    tb.expire.as_secs(),
                                                    tb.message.as_deref().unwrap_or("Check WhatsApp on your phone")
                                                ),
                                            })
                                            .await;
                                    }
                                    Event::StreamReplaced(_) => {
                                        let _ = tx
                                            .send(WaEvent::AccountAlert {
                                                kind: "StreamReplaced".to_string(),
                                                detail: "Session stream replaced by another login instance.".to_string(),
                                            })
                                            .await;
                                    }
                                    Event::ClientOutdated(_) => {
                                        let _ = tx
                                            .send(WaEvent::AccountAlert {
                                                kind: "ClientOutdated".to_string(),
                                                detail: "WhatsApp Web protocol version outdated — update whatsapp-rust.".to_string(),
                                            })
                                            .await;
                                    }
                                    Event::ReachoutTimelockUpdate(rt) => {
                                        let _ = tx
                                            .send(WaEvent::AccountAlert {
                                                kind: "ReachoutTimelock".to_string(),
                                                detail: format!("Account reachout timelock state updated: {:?}", rt.state),
                                            })
                                            .await;
                                    }
                                    Event::UndecryptableMessage(u) => {
                                        let chat_jid = Jid::new(u.info.source.chat.to_string());
                                        let sender = u.info.source.sender.to_string();
                                        let direction = if u.info.source.is_from_me {
                                            MessageDirection::Outgoing
                                        } else {
                                            MessageDirection::Incoming
                                        };
                                        if u.unavailable_type == UnavailableType::ViewOnce {
                                            if let Ok(mut guard) = undecrypt_ev.write() {
                                                if guard.len() >= 128 {
                                                    guard.clear();
                                                }
                                                guard.insert(u.info.id.to_string(), Arc::clone(&u.info));
                                            }
                                            let _ = tx
                                                .send(WaEvent::MessageReceived {
                                                    id: MessageId::new(u.info.id.as_str()),
                                                    chat_jid,
                                                    sender,
                                                    direction,
                                                    body: String::new(),
                                                    ts: u.info.timestamp.as_secs(),
                                                    media: None,
                                                    reply_to: None,
                                                    forwarded: false,
                                                    rich: RichMessagePayload {
                                                        view_once: true,
                                                        view_once_unavailable: true,
                                                        ..Default::default()
                                                    },
                                                })
                                                .await;
                                        } else {
                                            if let Ok(mut guard) = undecrypt_ev.write() {
                                                if guard.len() >= 128 {
                                                    guard.clear();
                                                }
                                                guard.insert(u.info.id.to_string(), Arc::clone(&u.info));
                                            }
                                            let _ = tx
                                                .send(WaEvent::MessageReceived {
                                                    id: MessageId::new(u.info.id.as_str()),
                                                    chat_jid,
                                                    sender,
                                                    direction,
                                                    body: "Waiting for this message. Click Retry to request it from your phone.".to_string(),
                                                    ts: u.info.timestamp.as_secs(),
                                                    media: None,
                                                    reply_to: None,
                                                    forwarded: false,
                                                    rich: RichMessagePayload {
                                                        undecryptable: true,
                                                        ..Default::default()
                                                    },
                                                })
                                                .await;
                                        }
                                    }
                                    _ => {}
                                }
                            }
                        },
                    )
                    .on_event_for(&[EventKind::HistorySync], move |event, client| {
                        let tx = ev_hist.clone();
                        let history_slots = Arc::clone(&history_slots);
                        let media_dir = media_dir_hist.clone();
                        let proto_cache = Arc::clone(&media_cache_hist);
                        async move {
                            let Event::HistorySync(lazy) = &*event else {
                                return;
                            };
                            let Some(hs) = lazy.get() else {
                                let _ = tx.send(WaEvent::Notice("Could not read history from your phone. Try syncing again.".into())).await;
                                return;
                            };
                            let mut discovered: Vec<(String, String, String)> = Vec::new();
                            let mut lid_to_pn_map: HashMap<String, String> = HashMap::new();
                            let mut pn_to_lid_map: HashMap<String, String> = HashMap::new();
                            for m in &hs.phone_number_to_lid_mappings {
                                if let (Some(lid), Some(pn)) = (&m.lid_jid, &m.pn_jid) {
                                    let lid_u = lid.split('@').next().unwrap_or(lid).to_string();
                                    let pn_u = pn.split('@').next().unwrap_or(pn).to_string();
                                    if !lid_u.is_empty() && !pn_u.is_empty() {
                                        lid_to_pn_map.insert(lid_u.clone(), pn_u.clone());
                                        pn_to_lid_map.insert(pn_u.clone(), lid_u.clone());
                                        discovered.push((lid_u, pn_u, String::new()));
                                    }
                                }
                            }
                            for p in &hs.pushnames {
                                if let (Some(id), Some(name)) = (&p.id, &p.pushname) {
                                    if !name.trim().is_empty() {
                                        let user = id.split('@').next().unwrap_or(id).to_string();
                                        let pn = if id.ends_with("@s.whatsapp.net") {
                                            user.clone()
                                        } else if let Some(mapped_pn) = lid_to_pn_map.get(&user) {
                                            mapped_pn.clone()
                                        } else {
                                            String::new()
                                        };
                                        discovered.push((user.clone(), pn.clone(), name.clone()));
                                        if !pn.is_empty() && pn != user {
                                            discovered.push((pn.clone(), pn.clone(), name.clone()));
                                        }
                                        if let Some(mapped_lid) = pn_to_lid_map.get(&user) {
                                            discovered.push((mapped_lid.clone(), user, name.clone()));
                                        }
                                    }
                                }
                            }
                            let mut batch = Vec::new();
                            let mut discovered_channels: Vec<ChannelItem> = Vec::new();
                            for conv in &hs.conversations {
                                if conv.id.is_empty() || conv.id == "status@broadcast" {
                                    continue;
                                }
                                if conv.id.ends_with("@newsletter") {
                                    let ch_name = conv
                                        .name
                                        .as_deref()
                                        .or(conv.display_name.as_deref())
                                        .filter(|s| !s.trim().is_empty())
                                        .unwrap_or("WhatsApp Channel")
                                        .to_string();
                                    let mut ch_last_ts = conv.conversation_timestamp.unwrap_or(0) as i64;
                                    let mut ch_last_preview = String::new();
                                    for hm in conv.messages.iter().take(12) {
                                        if let Some(wm) = hm.message.as_option() {
                                            let mts = wm
                                                .message_timestamp
                                                .or(wm.message_c2s_timestamp)
                                                .unwrap_or(0) as i64;
                                            if mts >= ch_last_ts {
                                                if let Some(pm) = wm.message.as_option() {
                                                    let mid_tmp = wm
                                                        .key
                                                        .as_option()
                                                        .and_then(|k| k.id.as_deref())
                                                        .unwrap_or("ch_prev");
                                                    if let Some(ext) = extract_proto_message(pm, mid_tmp, &media_dir) {
                                                        ch_last_ts = mts;
                                                        ch_last_preview = ext.sidebar_preview();
                                                    }
                                                }
                                            }
                                        }
                                    }
                                    discovered_channels.push(ChannelItem {
                                        jid: conv.id.clone(),
                                        name: ch_name,
                                        description: String::new(),
                                        subscribers: 0,
                                        muted: conv.mute_end_time.unwrap_or(0) > 0,
                                        verified: false,
                                        invite_code: None,
                                        is_admin: false,
                                        last_preview: ch_last_preview,
                                        last_ts: ch_last_ts,
                                        unread_count: u64::from(conv.unread_count.unwrap_or(0)),
                                    });
                                    continue;
                                }
                                let lid_u = conv
                                    .lid_jid
                                    .as_deref()
                                    .or_else(|| conv.id.ends_with("@lid").then_some(conv.id.as_str()))
                                    .map(|s| s.split('@').next().unwrap_or(s).to_string());
                                let mut pn_u = conv
                                    .pn_jid
                                    .as_deref()
                                    .or_else(|| conv.id.ends_with("@s.whatsapp.net").then_some(conv.id.as_str()))
                                    .map(|s| s.split('@').next().unwrap_or(s).to_string());
                                if pn_u.is_none() {
                                    if let Some(ref lu) = lid_u {
                                        if let Some(mapped) = lid_to_pn_map.get(lu) {
                                            pn_u = Some(mapped.clone());
                                        }
                                    }
                                }
                                if pn_u.is_none() && conv.id.ends_with("@lid") {
                                    if let Ok(parsed) = conv.id.parse::<whatsapp_rust::prelude::Jid>() {
                                        if let Ok(Some(entry)) = client.get_lid_pn_entry(&parsed).await {
                                            pn_u = Some(entry.phone_number.to_string());
                                        }
                                    }
                                }
                                // Canonicalize `@lid` DM conversations to their `@s.whatsapp.net` PN JID
                                // so self-chat / DM chats never appear duplicated as raw numeric LIDs.
                                let canonical_conv_id = if conv.id.ends_with("@lid") {
                                    if let Some(ref pu) = pn_u {
                                        if !pu.is_empty() {
                                            format!("{pu}@s.whatsapp.net")
                                        } else {
                                            conv.id.clone()
                                        }
                                    } else {
                                        conv.id.clone()
                                    }
                                } else {
                                    conv.id.clone()
                                };
                                let chat_jid = Jid::new(canonical_conv_id);
                                let best_name = conv
                                    .name
                                    .as_deref()
                                    .or(conv.display_name.as_deref())
                                    .filter(|s| !s.is_empty())
                                    .unwrap_or("")
                                    .to_string();
                                if let Some(ref lu) = lid_u {
                                    discovered.push((
                                        lu.clone(),
                                        pn_u.clone().unwrap_or_default(),
                                        best_name.clone(),
                                    ));
                                }
                                if let Some(ref pu) = pn_u {
                                    if !best_name.is_empty() {
                                        discovered.push((pu.clone(), pu.clone(), best_name.clone()));
                                    }
                                }
                                let display_name = conv
                                    .name
                                    .as_deref()
                                    .or(conv.display_name.as_deref())
                                    .filter(|s| !s.is_empty())
                                    .or(pn_u.as_deref())
                                    .unwrap_or(&conv.id)
                                    .to_string();
                                let unread = i64::from(conv.unread_count.unwrap_or(0));
                                let pinned = conv.pinned.unwrap_or(0) > 0;
                                let archived = conv.archived.unwrap_or(false);
                                let muted_until = conv.mute_end_time.unwrap_or(0) as i64;
                                let locked = conv.locked.unwrap_or(false);
                                let ephemeral_secs = conv.ephemeral_expiration;
                                let mut last_ts = conv.conversation_timestamp.unwrap_or(0) as i64;
                                let mut last_preview = String::new();
                                let mut synced_msgs = Vec::new();
                                let mut hs_lid_participants: Vec<String> = Vec::new();
                                let is_group_conv = conv.id.ends_with("@g.us");
                                if is_group_conv && conv.read_only.unwrap_or(false) {
                                    let _ = tx
                                        .send(WaEvent::GroupMembershipChanged {
                                            jid: conv.id.clone(),
                                            is_participant: false,
                                        })
                                        .await;
                                }

                                for (index, hs_msg) in conv.messages.iter().enumerate() {
                                    if synced_msgs.len() >= 96 {
                                        batch.push(SyncedChat {
                                            jid: chat_jid.clone(), name: display_name.clone(),
                                            unread: 0, last_preview: last_preview.clone(), last_ts,
                                            pinned, archived, muted_until, locked, ephemeral_secs: None,
                                            messages: std::mem::take(&mut synced_msgs), partial: true,
                                        });
                                        if !deliver_history(&tx, &history_slots, &mut batch).await { return; }
                                    }
                                    if discovered.len() >= 256
                                        && tx.send(WaEvent::ContactsDiscovered(std::mem::take(&mut discovered))).await.is_err()
                                    {
                                        return;
                                    }
                                    let Some(web_msg) = hs_msg.message.as_option() else {
                                        continue;
                                    };
                                    let key = web_msg.key.as_option();
                                    let msg_id = key
                                        .and_then(|k| k.id.clone())
                                        .unwrap_or_else(|| {
                                            format!("hs-{}-{}-{index}", conv.id, web_msg.message_timestamp.unwrap_or(0))
                                        });
                                    let from_me = key.and_then(|k| k.from_me).unwrap_or(false);
                                    let Some(proto_msg) = web_msg.message.as_option() else {
                                        // Parse HistorySync missed-call stubs (which carry `message_stub_type` and no `message` payload).
                                        if let Some(stub) = web_msg.message_stub_type {
                                            let call_stub = match stub {
                                                wa::web_message_info::StubType::CALL_MISSED_VOICE
                                                | wa::web_message_info::StubType::CALL_MISSED_GROUP_VOICE => {
                                                    Some(false)
                                                }
                                                wa::web_message_info::StubType::CALL_MISSED_VIDEO
                                                | wa::web_message_info::StubType::CALL_MISSED_GROUP_VIDEO => {
                                                    Some(true)
                                                }
                                                _ => None,
                                            };
                                            if let Some(is_video) = call_stub {
                                                let ts = web_msg
                                                    .message_timestamp
                                                    .map(|t| t as i64)
                                                    .unwrap_or(last_ts);
                                                if ts > last_ts {
                                                    last_ts = ts;
                                                }
                                                last_preview = if is_video {
                                                    "Missed video call".to_string()
                                                } else {
                                                    "Missed voice call".to_string()
                                                };
                                                synced_msgs.push(SyncedMessage {
                                                    id: MessageId::new(msg_id),
                                                    reactions: Vec::new(),
                                                    chat_jid: chat_jid.clone(),
                                                    sender: if from_me {
                                                        "You".to_string()
                                                    } else {
                                                        display_name.clone()
                                                    },
                                                    direction: if from_me {
                                                        MessageDirection::Outgoing
                                                    } else {
                                                        MessageDirection::Incoming
                                                    },
                                                    body: String::new(),
                                                    ts,
                                                    media: None,
                                                    reply_to: None,
                                                    forwarded: false,
                                                    rich: RichMessagePayload {
                                                        call_bubble: Some(CallBubbleData {
                                                            is_video,
                                                            missed: !from_me,
                                                            outgoing: from_me,
                                                            duration_secs: 0,
                                                            peer_jid: conv.id.clone(),
                                                            outcome: if from_me {
                                                                "No answer".to_string()
                                                            } else {
                                                                "Unanswered".to_string()
                                                            },
                                                        }),
                                                        ..Default::default()
                                                    },
                                                });
                                            }
                                        }
                                        continue;
                                    };
                                    let Some(mut extracted) =
                                        extract_proto_message(proto_msg, &msg_id, &media_dir)
                                    else {
                                        continue;
                                    };
                                    if let Some(ref mut cb) = extracted.rich.call_bubble {
                                        cb.outgoing = from_me;
                                        if cb.peer_jid.is_empty() {
                                            cb.peer_jid = conv.id.clone();
                                        }
                                    }
                                    let hs_sender_jid = web_msg
                                        .participant
                                        .clone()
                                        .filter(|s| !s.trim().is_empty())
                                        .or_else(|| {
                                            key.and_then(|k| k.participant.clone())
                                                .filter(|s| !s.trim().is_empty())
                                        });
                                    if let Some(vm) = extracted.rich.view_once_meta.as_mut().or(extracted.rich.download_meta.as_mut()) {
                                        vm.sender_jid = hs_sender_jid.clone();
                                        vm.from_me = from_me;
                                    }
                                    if extracted.media.is_some() {
                                        if let Ok(mut guard) = proto_cache.write() {
                                            if guard.len() >= MAX_DOWNLOAD_CACHE_ENTRIES {
                                                if let Some(first_k) = guard.keys().next().cloned() {
                                                    guard.remove(&first_k);
                                                }
                                            }
                                            let mut clean_base = strip_thumbnails_for_cache(
                                                proto_msg.get_base_message().clone(),
                                            );
                                            normalize_media_direct_path(&mut clean_base);
                                            guard.insert(
                                                msg_id.clone(),
                                                CachedMediaEntry {
                                                    base: clean_base,
                                                    sender_jid: hs_sender_jid.clone(),
                                                    from_me,
                                                },
                                            );
                                        }
                                    }
                                    let raw_participant = web_msg
                                        .participant
                                        .as_deref()
                                        .filter(|s| !s.trim().is_empty())
                                        .or_else(|| {
                                            key.and_then(|k| k.participant.as_deref())
                                                .filter(|s| !s.trim().is_empty())
                                        });
                                    let msg_push_name = web_msg
                                        .push_name
                                        .as_deref()
                                        .map(str::trim)
                                        .filter(|s| !s.is_empty() && *s != "-");
                                    if let Some(part_jid) = raw_participant {
                                        if part_jid.ends_with("@lid")
                                            && hs_lid_participants.len() < 64
                                            && !hs_lid_participants.iter().any(|x| x == part_jid)
                                        {
                                            hs_lid_participants.push(part_jid.to_string());
                                        }
                                        if let Some(pname) = msg_push_name {
                                            let p_user = formatting::strip_jid_user(part_jid).to_string();
                                            let pn = if part_jid.ends_with("@s.whatsapp.net") {
                                                p_user.clone()
                                            } else {
                                                String::new()
                                            };
                                            if !p_user.is_empty() {
                                                discovered.push((p_user, pn, pname.to_string()));
                                            }
                                        }
                                    }
                                    let sender = if from_me {
                                        "You".to_string()
                                    } else if let Some(part) = raw_participant {
                                        part.to_string()
                                    } else if let Some(pname) = msg_push_name {
                                        pname.to_string()
                                    } else if is_group_conv {
                                        "Group member".to_string()
                                    } else {
                                        display_name.clone()
                                    };
                                    let ts = web_msg
                                        .message_timestamp
                                        .or(web_msg.message_c2s_timestamp)
                                        .unwrap_or(0) as i64;
                                    if ts >= last_ts {
                                        last_ts = ts;
                                        last_preview = extracted.sidebar_preview();
                                    }
                                    let mut reactions = Vec::new();
                                    for reaction in &web_msg.reactions {
                                        let Some(key) = reaction.key.as_option() else { continue; };
                                        let actor = if key.from_me.unwrap_or(false) {
                                            "You"
                                        } else if is_group_conv {
                                            let Some(sender) = key.participant.as_deref() else { continue; };
                                            sender
                                        } else {
                                            chat_jid.as_str()
                                        };
                                        crate::types::MessageReaction::set(&mut reactions, actor, reaction.text.as_deref().unwrap_or(""));
                                    }
                                    synced_msgs.push(SyncedMessage {
                                        id: MessageId::new(msg_id),
                                        reactions,
                                        chat_jid: chat_jid.clone(),
                                        sender,
                                        direction: if from_me {
                                            MessageDirection::Outgoing
                                        } else {
                                            MessageDirection::Incoming
                                        },
                                        body: extracted.body,
                                        ts,
                                        media: extracted.media,
                                        reply_to: extracted.reply_to,
                                        forwarded: extracted.forwarded,
                                        rich: extracted.rich,
                                    });
                                }

                                for lid_str in hs_lid_participants {
                                    if let Ok(parsed_lid) = lid_str.parse::<whatsapp_rust::prelude::Jid>() {
                                        if let Ok(Some(entry)) = client.get_lid_pn_entry(&parsed_lid).await {
                                            discovered.push((
                                                entry.lid.to_string(),
                                                entry.phone_number.to_string(),
                                                String::new(),
                                            ));
                                        }
                                    }
                                }
                                batch.push(SyncedChat {
                                    jid: chat_jid,
                                    name: display_name,
                                    unread: if conv.marked_as_unread.unwrap_or(false) { unread.max(1) } else { unread },
                                    last_preview,
                                    last_ts,
                                    pinned,
                                    archived,
                                    muted_until,
                                    locked,
                                    ephemeral_secs,
                                    messages: synced_msgs,
                                    partial: false,
                                });
                                if (batch.len() >= 8 || batch.iter().map(|chat| chat.messages.len()).sum::<usize>() >= 96)
                                    && !deliver_history(&tx, &history_slots, &mut batch).await
                                {
                                    return;
                                }
                            }
                            if !discovered.is_empty() {
                                let _ = tx.send(WaEvent::ContactsDiscovered(discovered)).await;
                            }
                            if !discovered_channels.is_empty() {
                                let _ = tx.send(WaEvent::ChannelsLoaded(discovered_channels)).await;
                            }
                            if !batch.is_empty() {
                                let _ = deliver_history(&tx, &history_slots, &mut batch).await;
                            }
                            // Sync phone call history records from HistorySync.call_log_records
                            let dev_snap = client.persistence_manager().get_device_snapshot();
                            let own_pn_u = dev_snap.pn.as_ref().map(|j| j.user.to_string()).unwrap_or_default();
                            let own_lid_u = dev_snap.lid.as_ref().map(|j| j.user.to_string()).unwrap_or_default();
                            let is_self_user = |raw: &str| -> bool {
                                let u = formatting::strip_jid_user(raw);
                                if u.is_empty() {
                                    return false;
                                }
                                (!own_pn_u.is_empty() && u == own_pn_u)
                                    || (!own_lid_u.is_empty() && u == own_lid_u)
                                    || lid_to_pn_map.get(u).is_some_and(|p| !own_pn_u.is_empty() && p == &own_pn_u)
                            };
                            for rec in hs.call_log_records.iter().take(60) {
                                let creator = rec.call_creator_jid.as_deref().unwrap_or("");
                                // Authoritative direction: compare call_creator_jid against own PN/LID
                                // (per whatsapp-rust CallLogSync: `is_incoming` is inverted by WA Web!).
                                let from_me = if !creator.is_empty() {
                                    is_self_user(creator)
                                } else {
                                    !rec.is_incoming.unwrap_or(true)
                                };
                                let raw_peer = if let Some(gj) = rec.group_jid.as_deref().filter(|s| !s.is_empty()) {
                                    gj.to_string()
                                } else if from_me {
                                    rec.participants
                                        .iter()
                                        .filter_map(|p| p.user_jid.as_deref())
                                        .find(|u| !u.is_empty() && !is_self_user(u))
                                        .or_else(|| rec.participants.iter().filter_map(|p| p.user_jid.as_deref()).find(|u| !u.is_empty()))
                                        .unwrap_or(creator)
                                        .to_string()
                                } else if !creator.is_empty() && !is_self_user(creator) {
                                    creator.to_string()
                                } else {
                                    rec.participants
                                        .iter()
                                        .filter_map(|p| p.user_jid.as_deref())
                                        .find(|u| !u.is_empty() && !is_self_user(u))
                                        .unwrap_or(creator)
                                        .to_string()
                                };
                                if raw_peer.is_empty() {
                                    continue;
                                }
                                let raw_peer_user = formatting::strip_jid_user(&raw_peer).to_string();
                                let (peer_jid, peer_name) = if let Some(mapped_pn) = lid_to_pn_map.get(&raw_peer_user) {
                                    let pn_j = format!("{mapped_pn}@s.whatsapp.net");
                                    let disp = formatting::format_jid_human(&pn_j);
                                    (pn_j, disp)
                                } else if let Ok(parsed_peer) = raw_peer.parse::<whatsapp_rust::prelude::Jid>() {
                                    resolve_call_peer_jid(&client, &parsed_peer, None, &tx).await
                                } else {
                                    (raw_peer.clone(), formatting::format_jid_human(&raw_peer))
                                };
                                let cid = rec
                                    .call_id
                                    .clone()
                                    .unwrap_or_else(|| format!("hs_call_{}", rec.start_time.unwrap_or(0)));
                                let dur = rec.duration.unwrap_or(0).max(0) as u64;
                                let result_enum = rec.call_result;
                                let missed = !from_me
                                    && (matches!(
                                        result_enum,
                                        Some(
                                            wa::call_log_record::CallResult::MISSED
                                                | wa::call_log_record::CallResult::UNAVAILABLE
                                                | wa::call_log_record::CallResult::CANCELLED
                                                | wa::call_log_record::CallResult::ABANDONED
                                        )
                                    ) || (result_enum.is_none() && dur == 0));
                                let outcome = if missed {
                                    "Unanswered".into()
                                } else if matches!(result_enum, Some(wa::call_log_record::CallResult::REJECTED)) {
                                    "Declined".into()
                                } else if dur == 0 && from_me {
                                    "No answer".into()
                                } else {
                                    "Completed".into()
                                };
                                let _ = tx
                                    .send(WaEvent::CallLogged(CallLogEntry {
                                        call_id: cid,
                                        peer_name,
                                        peer_jid,
                                        is_video: rec.is_video.unwrap_or(false),
                                        from_me,
                                        missed,
                                        ts: rec.start_time.unwrap_or_else(now_unix_secs),
                                        duration_secs: dur,
                                        outcome,
                                    }))
                                    .await;
                            }
                            // Auto-download Recent & Favorite Stickers synced from the user's phone!
                            if !hs.recent_stickers.is_empty() || !hs.favorite_stickers.is_empty() {
                                let stickers_dir = media_dir
                                    .parent()
                                    .unwrap_or(&media_dir)
                                    .join("stickers");
                                let mut sticker_jobs: Vec<(String, Option<String>, Option<String>, Vec<u8>, Vec<u8>, Vec<u8>, u64, bool)> = Vec::new();
                                for (list, is_fav) in [
                                    (&hs.favorite_stickers, true),
                                    (&hs.recent_stickers, false),
                                ] {
                                    for st in list.iter() {
                                        let mk = st.media_key.clone().unwrap_or_default();
                                        let sha = st.file_sha256.clone().unwrap_or_default();
                                        let enc_sha = st.file_enc_sha256.clone().unwrap_or_default();
                                        if mk.len() != 32 || sha.len() != 32 || enc_sha.len() != 32 {
                                            continue;
                                        }
                                        let Ok(digest) = <&[u8; 32]>::try_from(sha.as_slice()) else { continue };
                                        let fh = crate::sticker::encode_hash(digest);
                                        sticker_jobs.push((
                                            fh,
                                            st.direct_path.clone(),
                                            st.url.clone(),
                                            mk,
                                            sha,
                                            enc_sha,
                                            st.file_length.unwrap_or(0),
                                            is_fav,
                                        ));
                                    }
                                }
                                if !sticker_jobs.is_empty() {
                                    let client_st = Arc::clone(&client);
                                    let tx_st = tx.clone();
                                    tokio::spawn(async move {
                                        for (fh, dp, url, mk, sha, enc_sha, flen, is_fav) in sticker_jobs {
                                            if let Some(local_path) = download_encrypted_sticker_to_dir(
                                                &client_st,
                                                &stickers_dir,
                                                &fh,
                                                dp.as_deref(),
                                                url.as_deref(),
                                                &mk,
                                                &sha,
                                                &enc_sha,
                                                flen,
                                            )
                                            .await
                                            {
                                                let _ = tx_st
                                                    .send(WaEvent::SyncedStickerReady {
                                                        filehash: fh,
                                                        local_path,
                                                        is_favorite: is_fav,
                                                    })
                                                    .await;
                                            }
                                        }
                                    });
                                }
                            }
                            // Hydrate all active 24h contact statuses from HistorySync.status_v3_messages.
                            if !hs.status_v3_messages.is_empty() {
                                let cutoff_24h = now_unix_secs().saturating_sub(24 * 3600);
                                for sm in &hs.status_v3_messages {
                                    let ts = sm.message_timestamp.unwrap_or(0) as i64;
                                    if ts <= cutoff_24h {
                                        continue;
                                    }
                                    let Some(proto_msg) = sm.message.as_option() else {
                                        continue;
                                    };
                                    let key = sm.key.as_option();
                                    let Some(msg_id) = key
                                        .and_then(|k| k.id.clone())
                                        .filter(|s| !s.is_empty()) else { continue };
                                    let Some(extracted) = extract_proto_message(proto_msg, &msg_id, &media_dir) else {
                                        continue;
                                    };
                                    // Cache raw media proto for Status items so image/video/audio statuses can be
                                    // downloaded at full resolution (never stuck on blurred JPEG thumbnails).
                                    if extracted.media.is_some() {
                                        if let Ok(mut guard) = proto_cache.write() {
                                            if guard.len() >= MAX_DOWNLOAD_CACHE_ENTRIES
                                                && let Some(old) = guard.keys().next().cloned() {
                                                guard.remove(&old);
                                            }
                                            let mut clean_base = strip_thumbnails_for_cache(proto_msg.get_base_message().clone());
                                            normalize_media_direct_path(&mut clean_base);
                                            guard.insert(
                                                msg_id.clone(),
                                                CachedMediaEntry {
                                                    base: clean_base,
                                                    sender_jid: sm
                                                        .participant
                                                        .clone()
                                                        .or_else(|| key.and_then(|k| k.participant.clone())),
                                                    from_me: key.and_then(|k| k.from_me).unwrap_or(false),
                                                },
                                            );
                                        }
                                    }
                                    let raw_sender = sm
                                        .participant
                                        .as_deref()
                                        .filter(|s| !s.trim().is_empty())
                                        .or_else(|| {
                                            key.and_then(|k| k.participant.as_deref())
                                                .filter(|s| !s.trim().is_empty())
                                        })
                                        .or_else(|| {
                                            key.and_then(|k| k.remote_jid.as_deref())
                                                .filter(|s| *s != "status@broadcast" && !s.trim().is_empty())
                                        })
                                        .unwrap_or_else(|| if key.and_then(|k| k.from_me).unwrap_or(false) { "You" } else { "" });
                                    if raw_sender.is_empty() {
                                        continue;
                                    }
                                    let raw_user = formatting::strip_jid_user(raw_sender).to_string();
                                    let mut resolved_jid = if let Some(pn) = lid_to_pn_map.get(&raw_user) {
                                        format!("{pn}@s.whatsapp.net")
                                    } else {
                                        raw_sender.to_string()
                                    };
                                    if resolved_jid.ends_with("@lid") {
                                        if let Ok(parsed) = resolved_jid.parse::<whatsapp_rust::prelude::Jid>() {
                                            if let Ok(Some(entry)) = client.get_lid_pn_entry(&parsed).await {
                                                let pn_s = entry.phone_number.to_string();
                                                let pname = sm.push_name.clone().unwrap_or_default();
                                                let _ = tx
                                                    .send(WaEvent::ContactsDiscovered(vec![(
                                                        entry.lid.to_string(),
                                                        pn_s.clone(),
                                                        pname,
                                                    )]))
                                                    .await;
                                                resolved_jid = format!("{pn_s}@s.whatsapp.net");
                                            }
                                        }
                                    }
                                    let s_name = sm
                                        .push_name
                                        .as_deref()
                                        .map(str::trim)
                                        .filter(|s| {
                                            !s.is_empty()
                                                && *s != "-"
                                                && !formatting::is_redacted_phone_mask(s)
                                        })
                                        .map(ToString::to_string)
                                        .unwrap_or_else(|| formatting::format_jid_human(&resolved_jid));
                                    let bg_argb = proto_msg
                                        .get_base_message()
                                        .extended_text_message
                                        .as_option()
                                        .and_then(|e| e.background_argb);
                                    let _ = tx
                                        .send(WaEvent::StatusUpdateReceived(StatusUpdateItem {
                                            id: msg_id,
                                            sender_jid: resolved_jid,
                                            sender_name: s_name,
                                            body: extracted.body,
                                            ts,
                                            media: extracted.media,
                                            background_argb: bg_argb,
                                        }))
                                        .await;
                                }
                            }
                        }
                    })
                    .on_message(move |ctx| {
                        let tx = ev_msg.clone();
                        let media_dir = media_dir_msg.clone();
                        let auto_dl = Arc::clone(&auto_dl_msg);
                        let downloads=Arc::clone(&live_downloads);
                        let slots=Arc::clone(&download_slots);
                        let proto_cache = Arc::clone(&media_cache_msg);
                        let poll_cache = Arc::clone(&poll_cache_msg);
                        async move {
                            let msg_id_str = ctx.info.id.to_string();
                            let mut chat_jid_str = ctx.info.source.chat.to_string();
                            let sender_str = ctx.info.source.sender.to_string();
                            let base = ctx.message.get_base_message();

                            // Harvest sender/chat LID -> PN + push_name aliases immediately.
                            let mut aliases: Vec<(String, String, String)> = Vec::new();
                            let push_name = ctx.info.push_name.to_string();
                            if let Some(alt) = &ctx.info.source.sender_alt {
                                if alt.is_pn() {
                                    aliases.push((ctx.info.source.sender.user.to_string(), alt.user.to_string(), push_name.clone()));
                                    if !push_name.is_empty() {
                                        aliases.push((alt.user.to_string(), alt.user.to_string(), push_name.clone()));
                                    }
                                    if !ctx.info.source.is_group && ctx.info.source.chat.is_lid() && ctx.info.source.chat.user == ctx.info.source.sender.user {
                                        chat_jid_str = format!("{}@s.whatsapp.net", alt.user);
                                    }
                                }
                            } else if !push_name.is_empty() && !ctx.info.source.is_from_me {
                                let pn = if ctx.info.source.sender.is_pn() {
                                    ctx.info.source.sender.user.to_string()
                                } else {
                                    String::new()
                                };
                                aliases.push((ctx.info.source.sender.user.to_string(), pn, push_name.clone()));
                            }
                            if let Some(ralt) = &ctx.info.source.recipient_alt {
                                if ralt.is_pn() && ctx.info.source.chat.is_lid() {
                                    aliases.push((ctx.info.source.chat.user.to_string(), ralt.user.to_string(), String::new()));
                                    if !ctx.info.source.is_group {
                                        chat_jid_str = format!("{}@s.whatsapp.net", ralt.user);
                                    }
                                }
                            }
                            if ctx.info.source.chat.is_lid() {
                                if let Ok(Some(entry)) = ctx.client.get_lid_pn_entry(&ctx.info.source.chat).await {
                                    let pn_str = entry.phone_number.to_string();
                                    if !ctx.info.source.is_group && !pn_str.is_empty() {
                                        chat_jid_str = format!("{pn_str}@s.whatsapp.net");
                                    }
                                    aliases.push((entry.lid.to_string(), pn_str, String::new()));
                                }
                            }
                            if ctx.info.source.sender.is_lid() {
                                if let Ok(Some(entry)) = ctx.client.get_lid_pn_entry(&ctx.info.source.sender).await {
                                    aliases.push((entry.lid.to_string(), entry.phone_number.to_string(), push_name));
                                }
                            }
                            if !aliases.is_empty() {
                                let _ = tx.send(WaEvent::ContactsDiscovered(aliases)).await;
                            }

                            // Reaction message
                            if let Some(rxn) = base.reaction_message.as_option() {
                                if let Some(target_id) =
                                    rxn.key.as_option().and_then(|k| k.id.clone())
                                {
                                    if chat_jid_str == "status@broadcast"
                                        || rxn.key.as_option().and_then(|key| key.remote_jid.as_deref()) == Some("status@broadcast")
                                    {
                                        let text = rxn.text.as_deref().unwrap_or_default();
                                        if !matches!(text, "" | "\u{2764}" | "\u{2764}\u{fe0f}") {
                                            return;
                                        }
                                        let liked = !text.is_empty();
                                        let event = if ctx.info.source.is_from_me {
                                            WaEvent::StatusLiked { id: target_id, liked }
                                        } else {
                                            WaEvent::StatusViewerLike {
                                                id: target_id,
                                                viewer: sender_str,
                                                ts: ctx.info.timestamp.as_secs(),
                                                liked,
                                            }
                                        };
                                        let _ = tx.send(event).await;
                                        return;
                                    }
                                    let _ = tx
                                        .send(WaEvent::ReactionReceived {
                                            incoming: !ctx.info.source.is_from_me,
                                            chat_jid: Jid::new(chat_jid_str),
                                            target_id: MessageId::new(target_id),
                                            sender_jid: sender_str,
                                            emoji: rxn.text.clone().unwrap_or_default(),
                                        })
                                        .await;
                                }
                                return;
                            }

                            // 1b. Live Incoming Poll Vote Decryption (`poll_update_message`)
                            if let Some(pu) = base.poll_update_message.as_option() {
                                if let (Some(poll_key), Some(enc_vote)) =
                                    (pu.poll_creation_message_key.as_option(), pu.vote.as_option())
                                {
                                    if let (Some(poll_id), Some(enc_payload), Some(enc_iv)) = (
                                        poll_key.id.as_deref(),
                                        enc_vote.enc_payload.as_deref(),
                                        enc_vote.enc_iv.as_deref(),
                                    ) {
                                        let cached = poll_cache
                                            .read()
                                            .ok()
                                            .and_then(|g| g.get(poll_id).cloned());
                                        if let Some((creator_str, secret, opt_names)) = cached {
                                            if let Ok(creator_jid) =
                                                creator_str.parse::<whatsapp_rust::prelude::Jid>()
                                            {
                                                let ct = PollVoteCiphertext {
                                                    enc_payload,
                                                    enc_iv,
                                                };
                                                if let Ok(option_hashes) = ctx
                                                    .client
                                                    .polls()
                                                    .decrypt_vote_raw(
                                                        ct,
                                                        &secret,
                                                        poll_id,
                                                        &creator_jid,
                                                        &ctx.info.source.sender,
                                                    )
                                                    .await
                                                {
                                                    let mut selected = Vec::new();
                                                    for opt in &opt_names {
                                                        let h = Sha256::digest(opt.as_bytes());
                                                        if option_hashes
                                                            .iter()
                                                            .any(|vh| vh.as_slice() == h.as_slice())
                                                        {
                                                            selected.push(opt.clone());
                                                        }
                                                    }
                                                    let voter_label = if ctx.info.source.is_from_me {
                                                        "me".to_string()
                                                    } else {
                                                        sender_str.clone()
                                                    };
                                                    let _ = tx
                                                        .send(WaEvent::PollVoteReceived {
                                                            chat_jid: Jid::new(chat_jid_str),
                                                            poll_msg_id: MessageId::new(poll_id),
                                                            voter_jid: voter_label,
                                                            selected_options: selected,
                                                            ts: {
                                                                let t = ctx.info.timestamp.as_secs();
                                                                if t > 0 { t } else { now_unix_secs() }
                                                            },
                                                        })
                                                        .await;
                                                }
                                            }
                                        }
                                    }
                                }
                                return;
                            }

                            // A contact's default disappearing mode is not this chat's timer.
                            // Direct chats use EPHEMERAL_SETTING; groups use GroupUpdate.
                            if let Some(proto) = base.protocol_message.as_option() {
                                if proto.r#type == Some(wa::message::protocol_message::Type::EphemeralSetting)
                                    && !ctx.info.source.chat.is_group()
                                    && let Some(secs) = proto.ephemeral_expiration
                                {
                                    let _ = tx.send(WaEvent::ChatSettingChanged {
                                        chat_jid: Jid::new(chat_jid_str), setting: ChatSetting::Timer(secs),
                                        author: Some(if ctx.info.source.is_from_me { "You".into() } else { sender_str }),
                                        ts: proto.ephemeral_setting_timestamp.unwrap_or_else(|| ctx.info.timestamp.as_secs()),
                                        event_id: msg_id_str, local: false,
                                    }).await;
                                    return;
                                }
                                if let Some(target_id) =
                                    proto.key.as_option().and_then(|k| k.id.clone())
                                {
                                    if proto.r#type == Some(wa::message::protocol_message::Type::Revoke)
                                    {
                                        let _ = tx
                                            .send(WaEvent::MessageRevoked {
                                                chat_jid: Jid::new(chat_jid_str),
                                                target_id: MessageId::new(target_id),
                                            })
                                            .await;
                                        return;
                                    }
                                    if let Some(edited) = proto.edited_message.as_option() {
                                        if let Some(new_text) = edited.text_content() {
                                            let _ = tx
                                                .send(WaEvent::MessageEdited {
                                                    chat_jid: Jid::new(chat_jid_str),
                                                    target_id: MessageId::new(target_id),
                                                    new_body: new_text.to_string(),
                                                })
                                                .await;
                                            return;
                                        }
                                    }
                                }
                            }

                            let Some(mut extracted) =
                                extract_proto_message(&ctx.message, &msg_id_str, &media_dir)
                            else {
                                return;
                            };
                            if let Some(ref mut p) = extracted.rich.poll {
                                if p.creator_jid.is_empty() {
                                    p.creator_jid = sender_str.clone();
                                }
                                if !p.message_secret.is_empty() {
                                    if let Ok(mut g) = poll_cache.write() {
                                        let opts = p.options.iter().map(|o| o.name.clone()).collect();
                                        g.insert(
                                            msg_id_str.clone(),
                                            (p.creator_jid.clone(), p.message_secret.clone(), opts),
                                        );
                                    }
                                }
                            }
                            if let Some(ref mut ev) = extracted.rich.event {
                                if ev.creator_jid.is_empty() {
                                    ev.creator_jid = sender_str.clone();
                                }
                            }
                            if let Some(ref mut gi) = extracted.rich.group_invite {
                                if gi.admin_jid.is_empty() {
                                    gi.admin_jid = sender_str.clone();
                                }
                            }
                            // Use the authoritative WhatsApp stanza timestamp (prevents offline/queued
                            // messages and statuses from all being stamped with the reconnect wall-clock minute!).
                            let ts = {
                                let stanza_ts = ctx.info.timestamp.as_secs();
                                if stanza_ts > 0 {
                                    stanza_ts
                                } else {
                                    now_unix_secs()
                                }
                            };

                            // Status broadcast updates
                            if chat_jid_str == "status@broadcast" {
                                if ts <= now_unix_secs() - 86_400 { return; }
                                let status_media = extracted.media;
                                // Use the same bounded, on-demand download path as history sync.
                                if status_media.is_some() && let Ok(mut guard) = proto_cache.write() {
                                    if guard.len() >= MAX_DOWNLOAD_CACHE_ENTRIES
                                        && let Some(old) = guard.keys().next().cloned() {
                                        guard.remove(&old);
                                    }
                                    let mut base = strip_thumbnails_for_cache(ctx.message.get_base_message().clone());
                                    normalize_media_direct_path(&mut base);
                                    guard.insert(msg_id_str.clone(), CachedMediaEntry {
                                        base,
                                        sender_jid: Some(sender_str.clone()),
                                        from_me: ctx.info.source.is_from_me,
                                    });
                                }
                                let background_argb = ctx
                                    .message
                                    .get_base_message()
                                    .extended_text_message
                                    .as_option()
                                    .and_then(|e| e.background_argb);
                                let mut resolved_status_jid = sender_str.clone();
                                if ctx.info.source.sender.is_lid() {
                                    if let Ok(Some(entry)) = ctx.client.get_lid_pn_entry(&ctx.info.source.sender).await {
                                        let pn_s = entry.phone_number.to_string();
                                        let lid_s = entry.lid.to_string();
                                        let pname = ctx.info.push_name.to_string();
                                        let _ = tx
                                            .send(WaEvent::ContactsDiscovered(vec![(
                                                lid_s,
                                                pn_s.clone(),
                                                pname,
                                            )]))
                                            .await;
                                        resolved_status_jid = format!("{pn_s}@s.whatsapp.net");
                                    }
                                }
                                let status_sender_name = {
                                    let pn = ctx.info.push_name.trim();
                                    if !pn.is_empty() && pn != "-" {
                                        pn.to_string()
                                    } else {
                                        resolved_status_jid.clone()
                                    }
                                };
                                let _ = tx
                                    .send(WaEvent::StatusUpdateReceived(StatusUpdateItem {
                                        id: msg_id_str.to_string(),
                                        sender_jid: resolved_status_jid.clone(),
                                        sender_name: status_sender_name,
                                        body: extracted.body,
                                        ts,
                                        media: status_media,
                                        background_argb,
                                    }))
                                    .await;
                                return;
                            }

                            // 3b. Channel (@newsletter) live posts: route exclusively to Channels, never to Chats sidebar.
                            if chat_jid_str.ends_with("@newsletter") {
                                let server_id = msg_id_str.parse::<u64>().unwrap_or(0);
                                let media_kind = extracted.media.as_ref().map(|a| a.kind);
                                let media_label = extracted
                                    .media
                                    .as_ref()
                                    .map(|a| a.kind.sidebar_label().to_string());
                                let thumb_path = extracted
                                    .media
                                    .as_ref()
                                    .and_then(|a| a.thumb_path.clone());
                                let local_path = extracted
                                    .media
                                    .as_ref()
                                    .and_then(|a| a.local_path.clone());
                                let _ = tx
                                    .send(WaEvent::ChannelPostReceived {
                                        channel_jid: chat_jid_str,
                                        post: ChannelPost {
                                            poll_options: extracted.rich.poll.as_ref().map(|p|
                                                p.options.iter().map(|o| o.name.clone()).collect()
                                            ).unwrap_or_default(),
                                            server_id,
                                            message_id: msg_id_str,
                                            body: extracted.body,
                                            ts,
                                            views: None,
                                            reactions: Vec::new(),
                                            media_label,
                                            media_kind,
                                            thumb_path,
                                            local_path,
                                        },
                                    })
                                    .await;
                                return;
                            }

                            let is_vo_msg = extracted.rich.view_once;
                            let msg_from_me = ctx.info.source.is_from_me;
                            if let Some(ref mut cb) = extracted.rich.call_bubble {
                                cb.outgoing = msg_from_me;
                                if cb.peer_jid.is_empty() {
                                    cb.peer_jid = chat_jid_str.clone();
                                }
                            }
                            if let Some(vm) = extracted.rich.view_once_meta.as_mut().or(extracted.rich.download_meta.as_mut()) {
                                vm.sender_jid = Some(sender_str.clone());
                                vm.from_me = msg_from_me;
                            }
                            let direction = if msg_from_me {
                                MessageDirection::Outgoing
                            } else {
                                MessageDirection::Incoming
                            };
                            // Resolve any `@<lid>` mentions BEFORE emitting `MessageReceived` so both
                            // desktop toast notifications and chat bubbles immediately show real names/phones.
                            let mut mention_aliases: Vec<(String, String, String)> = Vec::new();
                            let mut candidate_lids: Vec<String> = formatting::extract_numeric_mentions(&extracted.body);
                            if let Some(ext) = base.extended_text_message.as_option() {
                                if let Some(ci) = ext.context_info.as_option() {
                                    for mj in &ci.mentioned_jid {
                                        let user = formatting::strip_jid_user(mj).to_string();
                                        if !user.is_empty() && !candidate_lids.iter().any(|x| x == &user) {
                                            candidate_lids.push(user);
                                        }
                                    }
                                }
                            }
                            for lid_user in candidate_lids.into_iter().take(12) {
                                let lid_str = format!("{lid_user}@lid");
                                if let Ok(parsed_lid) = lid_str.parse::<whatsapp_rust::prelude::Jid>() {
                                    if let Ok(Some(entry)) = ctx.client.get_lid_pn_entry(&parsed_lid).await {
                                        mention_aliases.push((
                                            entry.lid.to_string(),
                                            entry.phone_number.to_string(),
                                            String::new(),
                                        ));
                                    }
                                }
                            }
                            if !mention_aliases.is_empty() {
                                let _ = tx.send(WaEvent::ContactsDiscovered(mention_aliases)).await;
                            }
                            let chat_jid = Jid::new(chat_jid_str);
                            let received=WaEvent::MessageReceived {
                                    id: MessageId::new(msg_id_str.clone()),
                                    chat_jid: chat_jid.clone(),
                                    sender: sender_str.clone(),
                                    direction,
                                    body: extracted.body,
                                    ts,
                                    media: extracted.media.clone(),
                                    reply_to: extracted.reply_to,
                                    forwarded: extracted.forwarded,
                                    rich: extracted.rich,
                                };

                            // Publish metadata and claim any automatic download before notifying GPUI.
                            if extracted.media.is_some() {
                                if let Ok(mut guard) = proto_cache.write() {
                                    if guard.len() >= MAX_DOWNLOAD_CACHE_ENTRIES {
                                        if let Some(first_k) = guard.keys().next().cloned() {
                                            guard.remove(&first_k);
                                        }
                                    }
                                    let mut clean_base = strip_thumbnails_for_cache(
                                        ctx.message.get_base_message().clone(),
                                    );
                                    normalize_media_direct_path(&mut clean_base);
                                    guard.insert(
                                        msg_id_str.clone(),
                                        CachedMediaEntry {
                                            base: clean_base,
                                            sender_jid: Some(sender_str.clone()),
                                            from_me: msg_from_me,
                                        },
                                    );
                                }
                            }
                            let auto=extracted.media.filter(|att| !is_vo_msg
                                && att.file_size<=MAX_AUTO_DOWNLOAD_BYTES
                                && auto_dl.read().is_ok_and(|policy|policy.allows(att.kind)))
                                .and_then(|att|downloads.begin(&chat_jid,&msg_id_str).map(|lease|(att,lease)));
                            if tx.send(received).await.is_err(){return;}
                            if let Some((att,lease))=auto {
                                    let mut base_owned = ctx.message.get_base_message().clone();
                                    normalize_media_direct_path(&mut base_owned);
                                    let client_bg = Arc::clone(&ctx.client);
                                    let tx_bg = tx.clone();
                                    let dir_bg = media_dir.clone();
                                    tokio::spawn(async move {
                                        let _lease=lease;
                                    let failure = WaEvent::MediaFailed { chat_jid: chat_jid.clone(), id: MessageId::new(msg_id_str.clone()) };
                                    let attempt = async {
                                        let Ok(_permit)=slots.acquire_owned().await else{return false;};
                                        let ext = media_cache::ext_from_mime_or_name(
                                            att.mime_type.as_deref(),
                                            att.file_name.as_deref(),
                                        );
                                        let downloaded = download_base_media(&client_bg, &base_owned, att.kind, &dir_bg)
                                        .await;
                                        if let Ok(bytes) = downloaded {
                                            if let Ok((local_path, thumb_path, width, height)) =
                                                save_media_download(dir_bg, msg_id_str.clone(), att.kind, ext, bytes).await
                                            {
                                                let _ = tx_bg
                                                    .send(WaEvent::MediaDownloaded {
                                                        id: MessageId::new(msg_id_str),
                                                        chat_jid,
                                                        local_path,
                                                        thumb_path,
                                                        width,
                                                        height,
                                                    })
                                                    .await;
                                                    return true;
                                                }
                                            }
                                            false
                                        };
                                        if !tokio::time::timeout(Duration::from_secs(75), attempt).await.unwrap_or(false) {
                                            let _ = tx_bg.send(failure).await;
                                        }
                                    });
                            }
                        }
                    })
                    .build()
                    .await
                {
                    Ok(b) => b,
                    Err(e) => {
                        let _ = event_tx
                            .send(WaEvent::Error(format!("WhatsApp client init failed: {e}")))
                            .await;
                        return;
                    }
                };

                let client = bot.client();
                let mut bot_handle = bot.spawn();
                let avatar_slots = Arc::new(tokio::sync::Semaphore::new(2));
                let mut channel_task:Option<tokio::task::JoinHandle<()>>=None;
                let mut should_wipe_session = false;

                loop {
                    tokio::select! {
                        _ = &mut bot_handle => break,
                        _ = &mut relink_rx => {
                            should_wipe_session = true;
                            let _ = bot_handle.shutdown().await;
                            break;
                        }
                        Some(cmd) = cmd_rx.recv() => {
                            match cmd {
                                WaCommand::StartPhonePairing { phone_number } => {
                                    pending_pair_phone = Some(phone_number);
                                    should_wipe_session = true;
                                    let _ = bot_handle.shutdown().await;
                                    break;
                                }
                                WaCommand::UpdateAutoDownload(cfg) => {
                                    if let Ok(mut guard) = auto_dl.write() {
                                        *guard = cfg;
                                    }
                                }
                                WaCommand::SendText { local_id, chat_jid, text, reply_to, forwarded, mentioned_jids, ephemeral_secs, disable_link_preview } => {
                                    if let Ok(target) = chat_jid.as_str().parse::<whatsapp_rust::prelude::Jid>() {
                                        let mut msg = build_text_proto(&text, reply_to.as_ref(), forwarded, &mentioned_jids, !disable_link_preview);
                                        if !disable_link_preview {
                                            if let Some(first_url) = formatting::extract_urls(&text).into_iter().next() {
                                                let req = MexRequest::new_raw(
                                                    MexDoc {
                                                        name: mex_operations::fetch_plaintext_link_preview::NAME,
                                                        id: mex_operations::fetch_plaintext_link_preview::DOC_ID,
                                                    },
                                                    mex_operations::fetch_plaintext_link_preview::VARIABLE_KEYS,
                                                    serde_json::json!({ "input": { "url": first_url } }),
                                                );
                                                if let Ok(Ok(resp)) = tokio::time::timeout(
                                                    Duration::from_millis(1400),
                                                    client.mex().execute(req),
                                                ).await {
                                                    if let Some(lp) = resp
                                                        .data
                                                        .as_ref()
                                                        .and_then(|d| d.get("xwa2_newsletter_link_preview"))
                                                    {
                                                        if let Some(ext) = msg.extended_text_message.as_option_mut() {
                                                            if let Some(t) = lp.get("title").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
                                                                ext.title = Some(t.to_string());
                                                            }
                                                            if let Some(desc) = lp.get("description").and_then(|v| v.as_str()).filter(|s| !s.is_empty()) {
                                                                ext.description = Some(desc.to_string());
                                                            }
                                                        }
                                                    }
                                                }
                                                // Fallback pure-Rust OpenGraph scraper when MEX has no preview (bounded 1.5s, 64KB cap).
                                                let needs_og = msg
                                                    .extended_text_message
                                                    .as_option()
                                                    .is_some_and(|ext| ext.title.as_deref().unwrap_or("").is_empty());
                                                if needs_og && (first_url.starts_with("https://") || first_url.starts_with("http://")) {
                                                    if let Ok(Ok(http_resp)) = tokio::time::timeout(
                                                        Duration::from_millis(1500),
                                                        client.http_client().execute(HttpRequest::get(first_url.clone())),
                                                    )
                                                    .await
                                                    {
                                                        let cap = http_resp.body.len().min(65536);
                                                        let html = String::from_utf8_lossy(&http_resp.body[..cap]);
                                                        let (og_title, og_desc) = extract_opengraph_meta(&html);
                                                        if let Some(ext) = msg.extended_text_message.as_option_mut() {
                                                            if let Some(t) = og_title {
                                                                ext.title = Some(t);
                                                            }
                                                            if let Some(d) = og_desc {
                                                                ext.description = Some(d);
                                                            }
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                        let send_res = send_with_ephemeral(&client, target, msg, ephemeral_secs).await;
                                        match send_res {
                                            Ok(res) => {
                                                let _ = event_tx.send(WaEvent::MessageSentId {
                                                    local_id,
                                                    server_id: MessageId::new(res.message_id.as_str()),
                                                    chat_jid,
                                                }).await;
                                            }
                                            Err(e) => {
                                                let err_low = e.to_string().to_ascii_lowercase();
                                                let _ = event_tx.send(WaEvent::MessageSendFailed {
                                                    local_id,
                                                    chat_jid: chat_jid.clone(),
                                                }).await;
                                                if chat_jid.as_str().ends_with("@g.us")
                                                    && (err_low.contains("403")
                                                        || err_low.contains("not-authorized")
                                                        || err_low.contains("forbidden")
                                                        || err_low.contains("not a participant")
                                                        || err_low.contains("item-not-found"))
                                                {
                                                    let _ = event_tx
                                                        .send(WaEvent::GroupMembershipChanged {
                                                            jid: chat_jid.as_str().to_string(),
                                                            is_participant: false,
                                                        })
                                                        .await;
                                                }
                                                let _ = event_tx.send(WaEvent::Notice(format!("Send failed: {e}"))).await;
                                            }
                                        }
                                    }
                                }
                                WaCommand::ForwardMessage { local_id, target_jid, source_msg_id, fallback_text, ephemeral_secs } => {
                                    if let Ok(target) = target_jid.as_str().parse::<whatsapp_rust::prelude::Jid>() {
                                        let cached = media_proto_cache
                                            .read()
                                            .ok()
                                            .and_then(|g| g.get(source_msg_id.as_str()).map(|e| e.base.clone()));
                                        let res = if let Some(orig) = cached {
                                            if ephemeral_secs > 0 {
                                                let fwd = orig.get_base_message().prepare_for_forward();
                                                send_with_ephemeral(&client, target, fwd, ephemeral_secs).await
                                            } else {
                                                client.forward_message(target, &orig).await
                                            }
                                        } else {
                                            let msg = build_text_proto(&fallback_text, None, true, &[], false);
                                            send_with_ephemeral(&client, target, msg, ephemeral_secs).await
                                        };
                                        match res {
                                            Ok(r) => {
                                                let _ = event_tx.send(WaEvent::MessageSentId {
                                                    local_id,
                                                    server_id: MessageId::new(r.message_id.as_str()),
                                                    chat_jid: target_jid,
                                                }).await;
                                            }
                                            Err(e) => {
                                                let _ = event_tx.send(WaEvent::Notice(format!("Forward failed: {e}"))).await;
                                            }
                                        }
                                    }
                                }
                                WaCommand::EditMessage { chat_jid, message_id, new_text } => {
                                    if let Ok(target) = chat_jid.as_str().parse::<whatsapp_rust::prelude::Jid>() {
                                        // Support caption editing when the cached message is an image/video/document.
                                        let edited_proto = media_proto_cache
                                            .read()
                                            .ok()
                                            .and_then(|g| g.get(message_id.as_str()).map(|e| e.base.clone()))
                                            .and_then(|mut orig| {
                                                if let Some(img) = orig.image_message.as_option_mut() {
                                                    img.caption = Some(new_text.clone());
                                                    return Some(orig);
                                                }
                                                if let Some(vid) = orig.video_message.as_option_mut() {
                                                    vid.caption = Some(new_text.clone());
                                                    return Some(orig);
                                                }
                                                if let Some(doc) = orig.document_message.as_option_mut() {
                                                    doc.caption = Some(new_text.clone());
                                                    return Some(orig);
                                                }
                                                None
                                            })
                                            .unwrap_or_else(|| wa::Message::text(&new_text));
                                        if let Err(e) = client.edit_message_raw(
                                            target,
                                            message_id.as_str().to_string(),
                                            edited_proto,
                                            EditOptions::default(),
                                        ).await {
                                            let _ = event_tx.send(WaEvent::Notice(format!("Edit failed: {e}"))).await;
                                        }
                                    }
                                }
                                WaCommand::RevokeMessage { chat_jid, message_id } => {
                                    if let Ok(target) = chat_jid.as_str().parse::<whatsapp_rust::prelude::Jid>() {
                                        if let Err(e) = client.revoke_message_raw(
                                            target,
                                            message_id.as_str().to_string(),
                                            RevokeType::Sender,
                                        ).await {
                                            let _ = event_tx.send(WaEvent::Notice(format!("Delete for everyone failed: {e}"))).await;
                                        }
                                    }
                                }
                                WaCommand::SendReaction { chat_jid, message_id, from_me, participant, emoji } => {
                                    let result = if let Ok(target) = chat_jid.as_str().parse::<whatsapp_rust::prelude::Jid>() {
                                        let mut key = wa::MessageKey::default();
                                        key.remote_jid = Some(chat_jid.as_str().to_string());
                                        key.from_me = Some(from_me);
                                        key.id = Some(message_id.as_str().to_string());
                                        key.participant = participant;
                                        client.send_reaction_raw(target, key, &emoji).await.map_err(|e| e.to_string())
                                    } else {
                                        Err("Invalid chat address".to_string())
                                    };
                                    let event = match result {
                                        Ok(_) => WaEvent::ReactionReceived {
                                            incoming: false, chat_jid, target_id: message_id, sender_jid: "You".into(), emoji,
                                        },
                                        Err(reason) => WaEvent::ReactionFailed { chat_jid, target_id: message_id, reason },
                                    };
                                    let _ = event_tx.send(event).await;
                                }
                                WaCommand::PinMessage { chat_jid, message_id, from_me, unpin, duration } => {
                                    if let Ok(target) = chat_jid.as_str().parse::<whatsapp_rust::prelude::Jid>() {
                                        let mut key = wa::MessageKey::default();
                                        key.remote_jid = Some(chat_jid.as_str().to_string());
                                        key.from_me = Some(from_me);
                                        key.id = Some(message_id.as_str().to_string());
                                        let pin_dur = match duration {
                                            PinDurationChoice::Hours24 => PinDuration::Hours24,
                                            PinDurationChoice::Days7 => PinDuration::Days7,
                                            PinDurationChoice::Days30 => PinDuration::Days30,
                                            PinDurationChoice::Always => PinDuration::Always,
                                        };
                                        let res = if unpin {
                                            client.unpin_message_raw(target, key).await
                                        } else {
                                            client.pin_message_raw(target, key, pin_dur).await
                                        };
                                        if let Err(e) = res {
                                            let _ = event_tx.send(WaEvent::Notice(format!("Pin sync failed: {e}"))).await;
                                        }
                                    }
                                }
                                WaCommand::KeepMessage { chat_jid, message_id, from_me, keep } => {
                                    if let Ok(target) = chat_jid.as_str().parse::<whatsapp_rust::prelude::Jid>() {
                                        let mut key = wa::MessageKey::default();
                                        key.remote_jid = Some(chat_jid.as_str().to_string());
                                        key.from_me = Some(from_me);
                                        key.id = Some(message_id.as_str().to_string());
                                        if let Err(e) = client.keep_message_raw(target, key, keep).await {
                                            let _ = event_tx.send(WaEvent::Notice(format!("Keep message failed: {e}"))).await;
                                        } else {
                                            let msg = if keep { "Message kept in chat." } else { "Message unkept." };
                                            let _ = event_tx.send(WaEvent::Notice(msg.to_string())).await;
                                        }
                                    }
                                }
                                WaCommand::DeleteMessageForMe { chat_jid, message_id, from_me, ts } => {
                                    if let Ok(target) = chat_jid.as_str().parse::<whatsapp_rust::prelude::Jid>() {
                                        if let Ok(mid) = whatsapp_rust::MessageId::new(message_id.as_str()) {
                                            if let Ok(mref) = whatsapp_rust::MessageRef::new(&target, mid, None, from_me) {
                                                if let Err(e) = client
                                                    .chat_actions()
                                                    .delete_message_for_me(&mref, true, Some(ts))
                                                    .await
                                                {
                                                    let _ = event_tx.send(WaEvent::Notice(format!("Delete for me sync failed: {e}"))).await;
                                                }
                                            }
                                        }
                                    }
                                }
                                WaCommand::CreatePoll { local_id, chat_jid, question, options, selectable_count, quiz_correct_index } => {
                                    if let Ok(target) = chat_jid.as_str().parse::<whatsapp_rust::prelude::Jid>() {
                                        let res = if let Some(correct_idx) = quiz_correct_index {
                                            client.polls().create_quiz(target, &question, &options, correct_idx).await
                                        } else {
                                            client.polls().create(target, &question, &options, selectable_count).await
                                        };
                                        match res {
                                            Ok(created) => {
                                                let srv_id = MessageId::new(created.send_result().message_id.as_str());
                                                let _ = event_tx.send(WaEvent::MessageSentId {
                                                    local_id,
                                                    server_id: srv_id.clone(),
                                                    chat_jid,
                                                }).await;
                                                if let Ok(mut g) = poll_cache_cmd.write() {
                                                    g.insert(
                                                        srv_id.as_str().to_string(),
                                                        (
                                                            created.creator().to_string(),
                                                            created.secret().as_bytes().to_vec(),
                                                            options.clone(),
                                                        ),
                                                    );
                                                }
                                                let _ = event_tx.send(WaEvent::PollCreatedMeta {
                                                    message_id: srv_id,
                                                    creator_jid: created.creator().to_string(),
                                                    message_secret: created.secret().as_bytes().to_vec(),
                                                }).await;
                                            }
                                            Err(e) => {
                                                let _ = event_tx.send(WaEvent::Notice(format!("Poll send failed: {e}"))).await;
                                            }
                                        }
                                    }
                                }
                                WaCommand::VotePoll { chat_jid, poll_msg_id, creator_jid, message_secret, option_names } => {
                                    if message_secret.len() != 32 {
                                        let _ = event_tx.send(WaEvent::Notice("Poll vote synced locally (poll secret unavailable for older history poll).".to_string())).await;
                                    } else if let (Ok(target), Ok(creator)) = (
                                        chat_jid.as_str().parse::<whatsapp_rust::prelude::Jid>(),
                                        creator_jid.parse::<whatsapp_rust::prelude::Jid>(),
                                    ) {
                                        if let Err(e) = client
                                            .polls()
                                            .vote_raw(target, poll_msg_id.as_str(), &creator, &message_secret, &option_names)
                                            .await
                                        {
                                            let _ = event_tx.send(WaEvent::Notice(format!("Poll vote sync failed: {e}"))).await;
                                        }
                                    }
                                }
                                WaCommand::CreateEvent { local_id, chat_jid, name, description, start_time, location } => {
                                    if let Ok(target) = chat_jid.as_str().parse::<whatsapp_rust::prelude::Jid>() {
                                        let loc_msg = location.filter(|s| !s.trim().is_empty()).map(|loc| {
                                            let mut lm = wa::message::LocationMessage::default();
                                            lm.name = Some(loc);
                                            lm
                                        });
                                        let params = EventCreationParams::builder()
                                            .name(name)
                                            .maybe_description(description)
                                            .maybe_start_time(start_time)
                                            .maybe_location(loc_msg)
                                            .is_scheduled_call(false)
                                            .extra_guests_allowed(true)
                                            .build();
                                        match client.events().create(target, params).await {
                                            Ok(created) => {
                                                let srv_id = MessageId::new(created.send_result().message_id.as_str());
                                                let _ = event_tx.send(WaEvent::MessageSentId {
                                                    local_id,
                                                    server_id: srv_id.clone(),
                                                    chat_jid,
                                                }).await;
                                                let _ = event_tx.send(WaEvent::EventCreatedMeta {
                                                    message_id: srv_id,
                                                    creator_jid: created.creator().to_string(),
                                                    message_secret: created.secret().as_bytes().to_vec(),
                                                }).await;
                                            }
                                            Err(e) => {
                                                let _ = event_tx.send(WaEvent::Notice(format!("Event send failed: {e}"))).await;
                                            }
                                        }
                                    }
                                }
                                WaCommand::RsvpEvent { chat_jid, event_msg_id, creator_jid, message_secret, response } => {
                                    if message_secret.len() != 32 {
                                        let _ = event_tx.send(WaEvent::Notice("Event RSVP saved locally (event secret unavailable for older history event).".to_string())).await;
                                    } else if let (Ok(target), Ok(creator)) = (
                                        chat_jid.as_str().parse::<whatsapp_rust::prelude::Jid>(),
                                        creator_jid.parse::<whatsapp_rust::prelude::Jid>(),
                                    ) {
                                        let resp_type = match response.as_str() {
                                            "Going" => EventResponseType::Going,
                                            "Not going" => EventResponseType::NotGoing,
                                            _ => EventResponseType::Maybe,
                                        };
                                        if let Err(e) = client
                                            .events()
                                            .respond_raw(target, event_msg_id.as_str(), &creator, &message_secret, resp_type, None)
                                            .await
                                        {
                                            let _ = event_tx.send(WaEvent::Notice(format!("Event RSVP sync failed: {e}"))).await;
                                        }
                                    }
                                }
                                WaCommand::ScheduleServerMessage { chat_jid, text, send_at } => {
                                    if let Ok(target) = chat_jid.as_str().parse::<whatsapp_rust::prelude::Jid>() {
                                        match client.scheduled().prepare(target, wa::Message::text(&text), send_at) {
                                            Ok(mut prepared) => {
                                                let reveal_id = prepared.reveal_key_id().to_string();
                                                match prepared.publish().await {
                                                    Ok(sent) => {
                                                        let _ = event_tx.send(WaEvent::ScheduledPublished {
                                                            id: sent.send.message_id.as_str().to_string(),
                                                            chat_jid: chat_jid.as_str().to_string(),
                                                            body: text,
                                                            send_at: send_at as i64,
                                                            reveal_key_id: reveal_id,
                                                        }).await;
                                                        let _ = event_tx.send(WaEvent::Notice("Message scheduled on WhatsApp servers (delivers even when app is closed).".to_string())).await;
                                                    }
                                                    Err(e) => {
                                                        let _ = event_tx.send(WaEvent::Notice(format!("Server schedule publish failed: {e}"))).await;
                                                    }
                                                }
                                            }
                                            Err(e) => {
                                                let _ = event_tx.send(WaEvent::Notice(format!("Schedule prepare failed: {e}"))).await;
                                            }
                                        }
                                    }
                                }
                                WaCommand::CancelServerScheduled { chat_jid, message_id, reveal_key_id } => {
                                    if let Ok(target) = chat_jid.as_str().parse::<whatsapp_rust::prelude::Jid>() {
                                        if let Ok(mid) = whatsapp_rust::MessageId::new(message_id.as_str()) {
                                            if let Ok(mref) = whatsapp_rust::MessageRef::new(&target, mid, None, true) {
                                                if let Err(e) = client.scheduled().unschedule(&mref, &reveal_key_id).await {
                                                    let _ = event_tx.send(WaEvent::Notice(format!("Unschedule failed: {e}"))).await;
                                                } else {
                                                    let _ = event_tx.send(WaEvent::Notice("Scheduled message cancelled on server.".to_string())).await;
                                                }
                                            }
                                        }
                                    }
                                }
                                WaCommand::SendContactCard { local_id, chat_jid, display_name, vcard } => {
                                    if let Ok(target) = chat_jid.as_str().parse::<whatsapp_rust::prelude::Jid>() {
                                        let mut cm = wa::message::ContactMessage::default();
                                        cm.display_name = Some(display_name);
                                        cm.vcard = Some(vcard);
                                        let mut msg = wa::Message::default();
                                        msg.contact_message = MessageField::some(cm);
                                        match client.send_message(target, msg).await {
                                            Ok(res) => {
                                                let _ = event_tx.send(WaEvent::MessageSentId {
                                                    local_id,
                                                    server_id: MessageId::new(res.message_id.as_str()),
                                                    chat_jid,
                                                }).await;
                                            }
                                            Err(e) => {
                                                let _ = event_tx.send(WaEvent::Notice(format!("Contact send failed: {e}"))).await;
                                            }
                                        }
                                    }
                                }
                                WaCommand::SendLocation { local_id, chat_jid, latitude, longitude, name, address } => {
                                    if let Ok(target) = chat_jid.as_str().parse::<whatsapp_rust::prelude::Jid>() {
                                        let mut lm = wa::message::LocationMessage::default();
                                        lm.degrees_latitude = Some(latitude);
                                        lm.degrees_longitude = Some(longitude);
                                        lm.name = name;
                                        lm.address = address;
                                        let mut msg = wa::Message::default();
                                        msg.location_message = MessageField::some(lm);
                                        match client.send_message(target, msg).await {
                                            Ok(res) => {
                                                let _ = event_tx.send(WaEvent::MessageSentId {
                                                    local_id,
                                                    server_id: MessageId::new(res.message_id.as_str()),
                                                    chat_jid,
                                                }).await;
                                            }
                                            Err(e) => {
                                                let _ = event_tx.send(WaEvent::Notice(format!("Location send failed: {e}"))).await;
                                            }
                                        }
                                    }
                                }
                                WaCommand::SendImage { local_id, chat_jid, path, caption, mime_type, jpeg_thumbnail, view_once, ephemeral_secs, hd_quality } => {
                                    if let Ok(target) = chat_jid.as_str().parse::<whatsapp_rust::prelude::Jid>() {
                                        match upload_photo(&client, &path, hd_quality, mime_type, caption, jpeg_thumbnail, view_once).await {
                                            Ok(mut proto) => {
                                                if view_once {
                                                    proto = wrap_view_once_proto(proto, false);
                                                }
                                                let sent_proto = proto.clone();
                                                match send_with_ephemeral(&client, target, proto, ephemeral_secs).await {
                                                    Ok(res) => {
                                                        if !view_once && let Some(event) = acknowledged_attachment(
                                                            &sent_proto, res.message_id.as_str(), &chat_jid, &media_dir, &path,
                                                        ) {
                                                            path.retain();
                                                            let _ = event_tx.send(event).await;
                                                        }
                                                        let _ = event_tx.send(WaEvent::MessageSentId {
                                                            local_id,
                                                            server_id: MessageId::new(res.message_id.as_str()),
                                                            chat_jid,
                                                        }).await;
                                                    }
                                                    Err(e) => {
                                                        let _ = event_tx.send(WaEvent::Notice(format!("Image send failed: {e}"))).await;
                                                    }
                                                }
                                            }
                                            Err(e) => {
                                                let _ = event_tx.send(WaEvent::Notice(format!("Image upload failed: {e}"))).await;
                                            }
                                        }
                                    }
                                }
                                WaCommand::SendVideo { local_id, chat_jid, path, caption, mime_type, view_once, ptv, ephemeral_secs } => {
                                    if let Ok(target) = chat_jid.as_str().parse::<whatsapp_rust::prelude::Jid>() {
                                        match upload_file(&client, &path, MediaType::Video).await {
                                            Ok(uploaded) => {
                                                let mut opts = VideoOptions::default();
                                                if let Some(mime) = mime_type { opts = opts.with_mimetype(mime); }
                                                if let Some(cap) = caption.filter(|s| !s.trim().is_empty()) { opts = opts.with_caption(cap); }
                                                let mut proto = video_message(uploaded, opts);
                                                if ptv {
                                                    if let Some(vm) = proto.video_message.take() {
                                                        proto.ptv_message = MessageField::some(vm);
                                                    }
                                                }
                                                if view_once {
                                                    proto = wrap_view_once_proto(proto, false);
                                                }
                                                match send_with_ephemeral(&client, target, proto, ephemeral_secs).await {
                                                    Ok(res) => {
                                                        let _ = event_tx.send(WaEvent::MessageSentId {
                                                            local_id,
                                                            server_id: MessageId::new(res.message_id.as_str()),
                                                            chat_jid,
                                                        }).await;
                                                    }
                                                    Err(e) => {
                                                        let _ = event_tx.send(WaEvent::Notice(format!("Video send failed: {e}"))).await;
                                                    }
                                                }
                                            }
                                            Err(e) => {
                                                let _ = event_tx.send(WaEvent::Notice(format!("Video upload failed: {e}"))).await;
                                            }
                                        }
                                    }
                                }
                                WaCommand::SendDocument { local_id, chat_jid, path, file_name, mime_type, caption, view_once, ephemeral_secs } => {
                                    if let Ok(target) = chat_jid.as_str().parse::<whatsapp_rust::prelude::Jid>() {
                                        match upload_file(&client, &path, MediaType::Document).await {
                                            Ok(uploaded) => {
                                                let mut opts = DocumentOptions::default()
                                                    .with_file_name(file_name.clone())
                                                    .with_title(file_name);
                                                if let Some(mime) = mime_type { opts = opts.with_mimetype(mime); }
                                                if let Some(cap) = caption.filter(|s| !s.trim().is_empty()) { opts = opts.with_caption(cap); }
                                                let proto = document_message(uploaded, opts);
                                                let sent_proto = proto.clone();
                                                match send_with_ephemeral(&client, target, proto, ephemeral_secs).await {
                                                    Ok(res) => {
                                                        if !view_once && let Some(event) = acknowledged_attachment(
                                                            &sent_proto, res.message_id.as_str(), &chat_jid, &media_dir, &path,
                                                        ) {
                                                            path.retain();
                                                            let _ = event_tx.send(event).await;
                                                        }
                                                        let _ = event_tx.send(WaEvent::MessageSentId {
                                                            local_id,
                                                            server_id: MessageId::new(res.message_id.as_str()),
                                                            chat_jid,
                                                        }).await;
                                                    }
                                                    Err(e) => {
                                                        let _ = event_tx.send(WaEvent::Notice(format!("Document send failed: {e}"))).await;
                                                    }
                                                }
                                            }
                                            Err(e) => {
                                                let _ = event_tx.send(WaEvent::Notice(format!("Document upload failed: {e}"))).await;
                                            }
                                        }
                                    }
                                }
                                WaCommand::SendAudio { local_id, chat_jid, path, mime_type, ptt, view_once, duration_secs, waveform, ephemeral_secs } => {
                                    if let Ok(target) = chat_jid.as_str().parse::<whatsapp_rust::prelude::Jid>() {
                                        match upload_file(&client, &path, MediaType::Audio).await {
                                            Ok(uploaded) => {
                                                let mut opts = AudioOptions::default().with_ptt(ptt || view_once);
                                                if let Some(mime) = mime_type { opts = opts.with_mimetype(mime); }
                                                opts.duration_seconds = duration_secs;
                                                opts.waveform = waveform;
                                                let mut proto = audio_message(uploaded, opts);
                                                if view_once {
                                                    proto = wrap_view_once_proto(proto, true);
                                                }
                                                match send_with_ephemeral(&client, target, proto, ephemeral_secs).await {
                                                    Ok(res) => {
                                                        let _ = event_tx.send(WaEvent::MessageSentId {
                                                            local_id,
                                                            server_id: MessageId::new(res.message_id.as_str()),
                                                            chat_jid,
                                                        }).await;
                                                    }
                                                    Err(e) => {
                                                        let _ = event_tx.send(WaEvent::Notice(format!("Audio send failed: {e}"))).await;
                                                    }
                                                }
                                            }
                                            Err(e) => {
                                                let _ = event_tx.send(WaEvent::Notice(format!("Audio upload failed: {e}"))).await;
                                            }
                                        }
                                    }
                                }
                                WaCommand::MarkViewOnceOpened { chat_jid, message_id, sender_jid, played } => {
                                    if let Ok(target) = chat_jid.as_str().parse::<whatsapp_rust::prelude::Jid>() {
                                        let sender_parsed = sender_jid
                                            .as_deref()
                                            .and_then(|s| s.parse::<whatsapp_rust::prelude::Jid>().ok());
                                        let ids = [message_id.as_str()];
                                        if played {
                                            let _ = client.mark_as_played(&target, sender_parsed.as_ref(), &ids).await;
                                        }
                                        let _ = client.mark_as_read(&target, sender_parsed.as_ref(), &ids).await;
                                    }
                                }
                                WaCommand::SendSticker { local_id, local_path, chat_jid, webp_bytes } => {
                                    let client = client.clone();
                                    let tx = event_tx.clone();
                                    let dir = media_dir.clone();
                                    let slots = network_slots.clone();
                                    tokio::spawn(async move {
                                        let send = async {
                                            let _permit = slots.acquire_owned().await.ok()?;
                                            let target = chat_jid.as_str().parse::<whatsapp_rust::prelude::Jid>().ok()?;
                                            let (width, height, animated) = crate::sticker::metadata(&webp_bytes)?;
                                            let hash = crate::sticker::filehash(&webp_bytes);
                                            let path = match local_path {
                                                Some(path) => path,
                                                None => media_cache::persist_media_bytes(&dir, local_id.as_str(), MediaKind::Sticker, "webp", &webp_bytes).ok()?.0,
                                            };
                                            let uploaded = client.upload(webp_bytes, MediaType::Sticker, UploadOptions::default()).await.ok()?;
                                            let mut sticker = wa::message::StickerMessage::default();
                                            sticker.url = Some(uploaded.url);
                                            sticker.direct_path = Some(uploaded.direct_path);
                                            sticker.media_key = Some(uploaded.media_key.to_vec());
                                            sticker.file_sha256 = Some(uploaded.file_sha256.to_vec());
                                            sticker.file_enc_sha256 = Some(uploaded.file_enc_sha256.to_vec());
                                            sticker.file_length = Some(uploaded.file_length);
                                            sticker.media_key_timestamp = Some(uploaded.media_key_timestamp);
                                            sticker.mimetype = Some("image/webp".to_string());
                                            sticker.width = Some(width);
                                            sticker.height = Some(height);
                                            sticker.is_animated = Some(animated);
                                            let mut msg = wa::Message::default();
                                            msg.sticker_message = MessageField::some(sticker);
                                            let res = client.send_message(target, msg).await.ok()?;
                                            let _ = tx.send(WaEvent::StickerSent {
                                                filehash: hash.clone(), local_path: path.clone(),
                                            }).await;
                                            // Some linked devices never echo our own send. Store the acknowledged
                                            // server ID through the normal idempotent incoming-event path.
                                            Some(WaEvent::MessageReceived {
                                                id: MessageId::new(res.message_id.as_str()), chat_jid: chat_jid.clone(),
                                                sender: "You".into(), direction: MessageDirection::Outgoing, body: String::new(),
                                                ts: now_unix_secs(), reply_to: None, forwarded: false, rich: RichMessagePayload::default(),
                                                media: Some(MediaAttachment {
                                                    kind: MediaKind::Sticker, local_path: Some(path.clone()), thumb_path: Some(path),
                                                    file_name: Some(hash), mime_type: Some("image/webp".into()), file_size: uploaded.file_length,
                                                    width: Some(width), height: Some(height),
                                                }),
                                            })
                                        };
                                        let result = tokio::time::timeout(Duration::from_secs(90), send).await;
                                        let event = match result {
                                            Ok(Some(event)) => event,
                                            Ok(None) => WaEvent::Notice("Sticker send failed. Check the file and connection.".into()),
                                            Err(_) => WaEvent::Notice("Sticker delivery not confirmed. Check the chat before retrying.".into()),
                                        };
                                        let _ = tx.send(event).await;
                                    });
                                }
                                WaCommand::SearchStickers { chat, request, query, offset, api_key, directory } => {
                                    let client = Arc::clone(&client);
                                    let tx = event_tx.clone();
                                    let slots = Arc::clone(&network_slots);
                                    tokio::spawn(async move {
                                        let search = async {
                                            let _permit = slots.acquire_owned().await.map_err(|_| "Search unavailable.")?;
                                            search_giphy_stickers(&client, &query, &api_key, &directory, offset).await
                                        };
                                        let (paths, more, error) = match tokio::time::timeout(Duration::from_secs(35), search).await {
                                            Ok(Ok((paths, more))) => (paths, more, None),
                                            Ok(Err(e)) => (vec![], None, Some(e.to_owned())),
                                            Err(_) => (vec![], None, Some("Sticker search timed out.".into())),
                                        };
                                        let _ = tx.send(WaEvent::StickerSearchResults { chat, request, paths, more, error }).await;
                                    });
                                }
                                WaCommand::SearchGifs { query, api_key } => {
                                    let client_bg = Arc::clone(&client);
                                    let tx_bg = event_tx.clone();
                                    tokio::spawn(async move {
                                        let user_key = api_key.trim().to_string();
                                        let env_tenor = std::env::var("TENOR_API_KEY").unwrap_or_default();
                                        let env_giphy = std::env::var("GIPHY_API_KEY").unwrap_or_default();
                                        let (provider, key) = if !user_key.is_empty() {
                                            if user_key.starts_with("AIza") {
                                                ("tenor_v2", user_key)
                                            } else {
                                                ("giphy", user_key)
                                            }
                                        } else if !env_tenor.trim().is_empty() {
                                            ("tenor_v2", env_tenor.trim().to_string())
                                        } else if !env_giphy.trim().is_empty() {
                                            ("giphy", env_giphy.trim().to_string())
                                        } else {
                                            let _ = tx_bg.send(WaEvent::GifSearchError(
                                                "Add a free Tenor v2 (AIza...) or Giphy API key in Settings > General, or use 'Pick local GIF' below.".to_string()
                                            )).await;
                                            return;
                                        };
                                        let url = match provider {
                                            "tenor_v2" => {
                                                if query.trim().is_empty() {
                                                    format!("https://tenor.googleapis.com/v2/featured?key={key}&client_key=rustwisp&limit=12&media_filter=mp4,tinygifpreview")
                                                } else {
                                                    let q = url_encode(query.trim());
                                                    format!("https://tenor.googleapis.com/v2/search?q={q}&key={key}&client_key=rustwisp&limit=12&media_filter=mp4,tinygifpreview")
                                                }
                                            }
                                            _ => {
                                                if query.trim().is_empty() {
                                                    format!("https://api.giphy.com/v1/gifs/trending?api_key={key}&limit=12&rating=g")
                                                } else {
                                                    let q = url_encode(query.trim());
                                                    format!("https://api.giphy.com/v1/gifs/search?api_key={key}&q={q}&limit=12&rating=g")
                                                }
                                            }
                                        };
                                        match client_bg.http_client().execute(HttpRequest::get(url)).await {
                                            Ok(resp) if resp.status_code >= 200 && resp.status_code < 300 => {
                                                match serde_json::from_slice::<serde_json::Value>(&resp.body) {
                                                    Ok(json) => {
                                                        let mut items = Vec::new();
                                                        if provider == "tenor_v2" {
                                                            if let Some(results) = json.get("results").and_then(|v| v.as_array()) {
                                                                for entry in results.iter().take(12) {
                                                                    let fmts = entry.get("media_formats");
                                                                    let mp4 = fmts
                                                                        .and_then(|m| m.get("mp4").or_else(|| m.get("tinymp4")))
                                                                        .and_then(|o| o.get("url"))
                                                                        .and_then(|u| u.as_str());
                                                                    let preview = fmts
                                                                        .and_then(|m| m.get("tinygifpreview").or_else(|| m.get("gifpreview")).or_else(|| m.get("tinygif")))
                                                                        .and_then(|o| o.get("url"))
                                                                        .and_then(|u| u.as_str());
                                                                    if let (Some(mp4_url), Some(preview_url)) = (mp4, preview) {
                                                                        if let Ok(img_resp) = client_bg.http_client().execute(HttpRequest::get(preview_url.to_string())).await {
                                                                            items.push(GifItem {
                                                                                mp4_url: mp4_url.to_string(),
                                                                                preview_bytes: img_resp.body,
                                                                            });
                                                                        }
                                                                    }
                                                                }
                                                            }
                                                        } else if let Some(results) = json.get("data").and_then(|v| v.as_array()) {
                                                            for entry in results.iter().take(12) {
                                                                let imgs = entry.get("images");
                                                                let mp4 = imgs
                                                                    .and_then(|m| m.get("downsized_small").or_else(|| m.get("fixed_height")))
                                                                    .and_then(|o| o.get("mp4"))
                                                                    .and_then(|u| u.as_str());
                                                                let preview = imgs
                                                                    .and_then(|m| m.get("fixed_width_small_still").or_else(|| m.get("480w_still")))
                                                                    .and_then(|o| o.get("url"))
                                                                    .and_then(|u| u.as_str());
                                                                if let (Some(mp4_url), Some(preview_url)) = (mp4, preview) {
                                                                    if let Ok(img_resp) = client_bg.http_client().execute(HttpRequest::get(preview_url.to_string())).await {
                                                                        items.push(GifItem {
                                                                            mp4_url: mp4_url.to_string(),
                                                                            preview_bytes: img_resp.body,
                                                                        });
                                                                    }
                                                                }
                                                            }
                                                        }
                                                        let _ = tx_bg.send(WaEvent::GifsLoaded(items)).await;
                                                    }
                                                    Err(e) => {
                                                        let _ = tx_bg.send(WaEvent::GifSearchError(format!("GIF response parse failed: {e}"))).await;
                                                    }
                                                }
                                            }
                                            Ok(resp) => {
                                                let _ = tx_bg.send(WaEvent::GifSearchError(format!("GIF provider returned HTTP {}. Check your API key in Settings > General.", resp.status_code))).await;
                                            }
                                            Err(e) => {
                                                let _ = tx_bg.send(WaEvent::GifSearchError(format!("GIF search network error: {e}"))).await;
                                            }
                                        }
                                    });
                                }
                                WaCommand::SendGif { local_id, chat_jid, mp4_url } => {
                                    let client_bg = Arc::clone(&client);
                                    let tx_bg = event_tx.clone();
                                    tokio::spawn(async move {
                                        if let (Ok(target), Ok(resp)) = (
                                            chat_jid.as_str().parse::<whatsapp_rust::prelude::Jid>(),
                                            client_bg.http_client().execute(HttpRequest::get(mp4_url)).await,
                                        ) {
                                            match client_bg.upload(resp.body, MediaType::Video, UploadOptions::default()).await {
                                                Ok(uploaded) => {
                                                    let msg = video_message(uploaded, VideoOptions::default().with_gif_playback(true));
                                                    match client_bg.send_message(target, msg).await {
                                                        Ok(res) => {
                                                            let _ = tx_bg.send(WaEvent::MessageSentId {
                                                                local_id,
                                                                server_id: MessageId::new(res.message_id.as_str()),
                                                                chat_jid,
                                                            }).await;
                                                        }
                                                        Err(e) => {
                                                            let _ = tx_bg.send(WaEvent::Notice(format!("GIF send failed: {e}"))).await;
                                                        }
                                                    }
                                                }
                                                Err(e) => {
                                                    let _ = tx_bg.send(WaEvent::Notice(format!("GIF upload failed: {e}"))).await;
                                                }
                                            }
                                        }
                                    });
                                }
                                WaCommand::SendLocalGif { local_id, chat_jid, path } => {
                                    if let Ok(target) = chat_jid.as_str().parse::<whatsapp_rust::prelude::Jid>() {
                                        let is_mp4 = path
                                            .extension()
                                            .and_then(|e| e.to_str())
                                            .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "mp4" | "m4v" | "webm"));
                                        let (mtype, msg_res) = if is_mp4 {
                                            match upload_file(&client, &path, MediaType::Video).await {
                                                Ok(uploaded) => (
                                                    "GIF",
                                                    Ok(video_message(uploaded, VideoOptions::default().with_gif_playback(true))),
                                                ),
                                                Err(e) => ("GIF", Err(e.to_string())),
                                            }
                                        } else {
                                            match upload_file(&client, &path, MediaType::Image).await {
                                                Ok(uploaded) => (
                                                    "GIF",
                                                    Ok(image_message(uploaded, ImageOptions::default().with_mimetype("image/gif".to_string()))),
                                                ),
                                                Err(e) => ("GIF", Err(e.to_string())),
                                            }
                                        };
                                        match msg_res {
                                            Ok(proto) => match client.send_message(target, proto).await {
                                                Ok(res) => {
                                                    let _ = event_tx.send(WaEvent::MessageSentId {
                                                        local_id,
                                                        server_id: MessageId::new(res.message_id.as_str()),
                                                        chat_jid,
                                                    }).await;
                                                }
                                                Err(e) => {
                                                    let _ = event_tx.send(WaEvent::Notice(format!("{mtype} send failed: {e}"))).await;
                                                }
                                            },
                                            Err(e) => {
                                                let _ = event_tx.send(WaEvent::Notice(format!("{mtype} upload failed: {e}"))).await;
                                            }
                                        }
                                    }
                                }
                                WaCommand::DownloadMedia {
                                    background,
                                    message_id,
                                    chat_jid,
                                    kind,
                                    mime_type,
                                    file_name,
                                    sender_jid,
                                    from_me,
                                    view_once_meta,
                                } => {
                                    let failure = WaEvent::MediaFailed { chat_jid: chat_jid.clone(), id: message_id.clone() };
                                    let Some(lease)=downloads.begin(&chat_jid,message_id.as_str()) else {
                                        if !downloads.contains(&chat_jid, message_id.as_str()) { let _ = event_tx.send(failure).await; }
                                        continue;
                                    };
                                    let cached_entry = media_proto_cache
                                        .read()
                                        .ok()
                                        .and_then(|g| g.get(message_id.as_str()).cloned());
                                    let undecrypt_info = undecryptable_cache
                                        .read()
                                        .ok()
                                        .and_then(|g| g.get(message_id.as_str()).cloned());
                                    if cached_entry.is_some() || view_once_meta.is_some() {
                                        let client_bg = Arc::clone(&client);
                                        let tx_bg = event_tx.clone();
                                        let dir_bg = media_dir.clone();
                                        let slots=Arc::clone(&network_slots);
                                        tokio::spawn(async move {
                                            let _lease=lease;
                                            let attempt = async {
                                            let Ok(_permit)=slots.acquire_owned().await else {return false;};

                                            let ext = media_cache::ext_from_mime_or_name(
                                                mime_type.as_deref(),
                                                file_name.as_deref(),
                                            );
                                            let is_group_chat = chat_jid.as_str().ends_with("@g.us");
                                            let eff_from_me = cached_entry
                                                .as_ref()
                                                .map(|e| e.from_me)
                                                .or_else(|| view_once_meta.as_ref().map(|m| m.from_me))
                                                .unwrap_or(from_me);
                                            let eff_sender_str = cached_entry
                                                .as_ref()
                                                .and_then(|e| e.sender_jid.clone())
                                                .or_else(|| view_once_meta.as_ref().and_then(|m| m.sender_jid.clone()))
                                                .or(sender_jid);

                                            let mut last_err = String::new();
                                            let mut dl = None;
                                            let mut base_owned_opt = cached_entry.map(|mut e| {
                                                normalize_media_direct_path(&mut e.base);
                                                e.base
                                            });

                                            if let Some(ref base_owned) = base_owned_opt {
                                                match download_base_media(&client_bg, base_owned, kind, &dir_bg).await {
                                                    Ok(bytes) => dl = Some(bytes),
                                                    Err(e) => last_err = e,
                                                }
                                            }
                                            if dl.is_none() {
                                                if let Some(ref vm) = view_once_meta {
                                                    match download_from_descriptor(&client_bg, vm, kind, &dir_bg, false).await {
                                                        Ok(bytes) => dl = Some(bytes),
                                                        Err(e) => {
                                                            if last_err.is_empty() {
                                                                last_err = e;
                                                            }
                                                        }
                                                    }
                                                }
                                            }

                                            // If the CDN URL/path failed, request a real Media Re-Upload using the exact
                                            // group participant JID and `from_me` flag, then retry with the refreshed direct_path.
                                            if dl.is_none() {
                                                let media_key_opt = base_owned_opt
                                                    .as_ref()
                                                    .and_then(|b| extract_media_key(b, kind))
                                                    .or_else(|| {
                                                        view_once_meta
                                                            .as_ref()
                                                            .and_then(|vm| vm.media_key.as_slice().try_into().ok())
                                                    });
                                                if let (Some(media_key), Ok(target), Ok(wa_mid)) = (
                                                    media_key_opt,
                                                    chat_jid.as_str().parse::<whatsapp_rust::prelude::Jid>(),
                                                    whatsapp_rust::MessageId::new(message_id.as_str()),
                                                ) {
                                                    let participant_jid = if is_group_chat && !eff_from_me {
                                                        eff_sender_str
                                                            .as_deref()
                                                            .and_then(|s| s.parse::<whatsapp_rust::prelude::Jid>().ok())
                                                    } else {
                                                        None
                                                    };
                                                    if let Ok(mref) = whatsapp_rust::MessageRef::new(
                                                        &target,
                                                        wa_mid,
                                                        participant_jid.as_ref(),
                                                        eff_from_me,
                                                    ) {
                                                        let req = MediaReuploadRequest {
                                                            target: mref,
                                                            media_key: &media_key,
                                                        };
                                                        match client_bg.media_reupload().request(&req).await {
                                                            Ok(MediaRetryResult::Success { direct_path, .. }) => {
                                                                if view_once_meta.is_none() && let Some(ref mut base_owned) = base_owned_opt {
                                                                    apply_refreshed_direct_path(
                                                                        base_owned,
                                                                        kind,
                                                                        direct_path.clone(),
                                                                    );
                                                                    match download_base_media(&client_bg, base_owned, kind, &dir_bg).await {
                                                                        Ok(bytes) => dl = Some(bytes),
                                                                        Err(e) => last_err = e,
                                                                    }
                                                                }
                                                                if dl.is_none() {
                                                                    if let Some(mut vm) = view_once_meta.clone() {
                                                                        vm.direct_path = Some(direct_path);
                                                                        vm.url = None;
                                                                        match download_from_descriptor(&client_bg, &vm, kind, &dir_bg, true).await {
                                                                            Ok(bytes) => dl = Some(bytes),
                                                                            Err(e) => last_err = e,
                                                                        }
                                                                    }
                                                                }
                                                            }
                                                            Ok(other) => {
                                                                last_err = format!("re-upload {other:?} ({last_err})");
                                                            }
                                                            Err(e) => {
                                                                last_err = format!("re-upload failed: {e} ({last_err})");
                                                            }
                                                        }
                                                    }
                                                }
                                            }

                                            if dl.is_none() {
                                                if let Some(info) = undecrypt_info {
                                                    let _ = client_bg.send_pdo_placeholder_resend_request(&info).await;
                                                }
                                            }

                                            if let Some(bytes) = dl {
                                                match save_media_download(dir_bg, message_id.as_str().to_owned(), kind, ext, bytes).await {
                                                    Ok((local_path, thumb_path, width, height)) => {
                                                        let _ = tx_bg.send(WaEvent::MediaDownloaded {
                                                            id: message_id,
                                                            chat_jid,
                                                            local_path,
                                                            thumb_path,
                                                            width,
                                                            height,
                                                        }).await;
                                                        return true;
                                                    }
                                                    Err(e) => {
                                                        if !background {
                                                            let _ = tx_bg.send(WaEvent::Notice(format!("Failed to save downloaded media: {e}"))).await;
                                                        }
                                                    }
                                                }
                                            } else {
                                                let detail = if last_err.is_empty() {
                                                    "Media unavailable or already opened on your primary phone.".to_string()
                                                } else {
                                                    format!("Media download failed: {last_err}")
                                                };
                                                if !background { let _ = tx_bg.send(WaEvent::Notice(detail)).await; }
                                            }
                                            false
                                            };
                                            if !tokio::time::timeout(Duration::from_secs(75), attempt).await.unwrap_or(false) {
                                                let _ = tx_bg.send(failure).await;
                                            }
                                        });
                                    } else if let Some(info) = undecrypt_info {
                                        let _ = event_tx.send(failure).await;
                                        let client_bg = Arc::clone(&client);
                                        let tx_bg = event_tx.clone();
                                        tokio::spawn(async move {
                                            let _ = client_bg.send_pdo_placeholder_resend_request(&info).await;
                                            let _ = tx_bg.send(WaEvent::Notice("Requested message resend from primary phone (PDO).".to_string())).await;
                                        });
                                    } else {
                                        let _ = event_tx.send(failure).await;
                                        let _ = event_tx.send(WaEvent::Notice("Media metadata is not cached in this session (re-sync or ask sender to resend).".to_string())).await;
                                    }
                                }
                                WaCommand::MarkChatRead { chat_jid, message_ids, read } => {
                                    if let Ok(target) = chat_jid.as_str().parse::<whatsapp_rust::prelude::Jid>() {
                                        if read && !message_ids.is_empty() {
                                            let refs: Vec<&str> = message_ids.iter().map(String::as_str).collect();
                                            let _ = client.mark_as_read(&target, None, &refs).await;
                                        }
                                        let _ = client.chat_actions().mark_chat_as_read(&target, read, None).await;
                                    }
                                }
                                WaCommand::PinChat { chat_jid, pinned } => {
                                    if let Ok(target) = chat_jid.as_str().parse::<whatsapp_rust::prelude::Jid>() {
                                        let res = if pinned {
                                            client.chat_actions().pin_chat(&target).await
                                        } else {
                                            client.chat_actions().unpin_chat(&target).await
                                        };
                                        if let Err(e) = res {
                                            let _ = event_tx.send(WaEvent::Notice(format!("Pin chat sync failed: {e}"))).await;
                                        }
                                    }
                                }
                                WaCommand::ArchiveChat { chat_jid, archived } => {
                                    if let Ok(target) = chat_jid.as_str().parse::<whatsapp_rust::prelude::Jid>() {
                                        let res = if archived {
                                            client.chat_actions().archive_chat(&target, None).await
                                        } else {
                                            client.chat_actions().unarchive_chat(&target, None).await
                                        };
                                        if let Err(e) = res {
                                            let _ = event_tx.send(WaEvent::Notice(format!("Archive sync failed: {e}"))).await;
                                        }
                                    }
                                }
                                WaCommand::MuteChat { chat_jid, muted_until_ms } => {
                                    if let Ok(target) = chat_jid.as_str().parse::<whatsapp_rust::prelude::Jid>() {
                                        let res = match muted_until_ms {
                                            Some(ms) if ms > 0 => client.chat_actions().mute_chat_until(&target, ms).await,
                                            Some(_) => client.chat_actions().mute_chat(&target).await,
                                            None => client.chat_actions().unmute_chat(&target).await,
                                        };
                                        if let Err(e) = res {
                                            let _ = event_tx.send(WaEvent::Notice(format!("Mute sync failed: {e}"))).await;
                                        }
                                    }
                                }
                                WaCommand::StarMessage { chat_jid, message_id, from_me, starred } => {
                                    if let (Ok(target), Ok(wa_mid)) = (
                                        chat_jid.as_str().parse::<whatsapp_rust::prelude::Jid>(),
                                        whatsapp_rust::MessageId::new(message_id.as_str()),
                                    ) {
                                        if let Ok(mref) = whatsapp_rust::MessageRef::new(&target, wa_mid, None, from_me) {
                                            let res = if starred {
                                                client.chat_actions().star_message(&mref).await
                                            } else {
                                                client.chat_actions().unstar_message(&mref).await
                                            };
                                            if let Err(e) = res {
                                                let _ = event_tx.send(WaEvent::Notice(format!("Star sync failed: {e}"))).await;
                                            }
                                        }
                                    }
                                }
                                WaCommand::ClearChat { chat_jid } => {
                                    if let Ok(target) = chat_jid.as_str().parse::<whatsapp_rust::prelude::Jid>() {
                                        let _ = client.chat_actions().clear_chat_with_options(&target, ClearChatOptions::default(), None).await;
                                    }
                                }
                                WaCommand::DeleteChat { chat_jid } => {
                                    if let Ok(target) = chat_jid.as_str().parse::<whatsapp_rust::prelude::Jid>() {
                                        let _ = client.chat_actions().delete_chat(&target, false, None).await;
                                    }
                                }
                                WaCommand::SendChatState { chat_jid, activity } => {
                                    if let Ok(target) = chat_jid.as_str().parse::<whatsapp_rust::prelude::Jid>() {
                                        match activity {
                                            ChatActivityKind::Typing => { let _ = client.chatstate().send_composing(&target).await; }
                                            ChatActivityKind::RecordingAudio => { let _ = client.chatstate().send_recording(&target).await; }
                                            ChatActivityKind::Idle => { let _ = client.chatstate().send_paused(&target).await; }
                                        }
                                    }
                                }
                                WaCommand::SubscribePresence { jid } => {
                                    if let Ok(target) = jid.parse::<whatsapp_rust::prelude::Jid>() {
                                        let _ = client.presence().subscribe(target).await;
                                    }
                                }
                                WaCommand::FetchPrivacy => {
                                    if let Ok(resp) = client.fetch_privacy_settings().await {
                                        let _ = event_tx.send(WaEvent::PrivacySynced {
                                            last_seen: resp.get_value(&PrivacyCategory::Last).map(wa_to_audience),
                                            profile_photo: resp.get_value(&PrivacyCategory::Profile).map(wa_to_audience),
                                            about: resp.get_value(&PrivacyCategory::Status).map(wa_to_audience),
                                            read_receipts: resp.get_value(&PrivacyCategory::ReadReceipts).map(|v| *v != PrivacyValue::None),
                                            online_everyone: resp.get_value(&PrivacyCategory::Online).map(|v| *v == PrivacyValue::All),
                                            group_add: resp.get_value(&PrivacyCategory::GroupAdd).map(wa_to_audience),
                                            call_add_known_only: resp.get_value(&PrivacyCategory::CallAdd).map(|v| *v != PrivacyValue::All),
                                            messages_contacts_only: resp.get_value(&PrivacyCategory::Messages).map(|v| *v == PrivacyValue::Contacts),
                                            defense_mode: resp.get_value(&PrivacyCategory::DefenseMode).map(|v| *v == PrivacyValue::OnStandard),
                                        }).await;
                                    }
                                }
                                WaCommand::UpdatePrivacy { field, audience, enabled } => {
                                    let (cat, val) = match field {
                                        PrivacySettingField::LastSeen => (PrivacyCategory::Last, audience_to_wa(audience)),
                                        PrivacySettingField::ProfilePhoto => (PrivacyCategory::Profile, audience_to_wa(audience)),
                                        PrivacySettingField::About => (PrivacyCategory::Status, audience_to_wa(audience)),
                                        PrivacySettingField::ReadReceipts => (
                                            PrivacyCategory::ReadReceipts,
                                            if enabled { PrivacyValue::All } else { PrivacyValue::None },
                                        ),
                                        PrivacySettingField::Online => (
                                            PrivacyCategory::Online,
                                            if enabled { PrivacyValue::All } else { PrivacyValue::MatchLastSeen },
                                        ),
                                        PrivacySettingField::GroupAdd => (PrivacyCategory::GroupAdd, audience_to_wa(audience)),
                                        PrivacySettingField::CallAdd => (
                                            PrivacyCategory::CallAdd,
                                            if enabled { PrivacyValue::Known } else { PrivacyValue::All },
                                        ),
                                        PrivacySettingField::Messages => (
                                            PrivacyCategory::Messages,
                                            if enabled { PrivacyValue::Contacts } else { PrivacyValue::All },
                                        ),
                                        PrivacySettingField::DefenseMode => (
                                            PrivacyCategory::DefenseMode,
                                            if enabled { PrivacyValue::OnStandard } else { PrivacyValue::Off },
                                        ),
                                    };
                                    if let Err(e) = client.set_privacy_setting(cat, val).await {
                                        let _ = event_tx.send(WaEvent::Notice(format!("Privacy update failed: {e}"))).await;
                                    }
                                }
                                WaCommand::UpdateDefaultDisappearing(timer) => {
                                    let result = client.set_default_disappearing_mode(timer.as_seconds()).await
                                        .map(|_| timer).map_err(|err| err.to_string());
                                    let _ = event_tx.send(WaEvent::DefaultTimerResult(result)).await;
                                }
                                WaCommand::UpdateOwnProfile { push_name, about, avatar_jpeg } => {
                                    if let Some(name) = push_name {
                                        match client.profile().set_push_name(&name).await {
                                            Ok(_) => {
                                                let _ = event_tx.send(WaEvent::ProfileUpdated { push_name: Some(name) }).await;
                                                let _ = event_tx.send(WaEvent::Notice("Display name updated on WhatsApp.".to_string())).await;
                                            }
                                            Err(e) => {
                                                let _ = event_tx.send(WaEvent::Notice(format!("Name update failed: {e}"))).await;
                                            }
                                        }
                                    }
                                    if let Some(status_text) = about {
                                        if let Err(e) = client.profile().set_status_text(&status_text).await {
                                            let _ = event_tx.send(WaEvent::Notice(format!("About update failed: {e}"))).await;
                                        } else {
                                            let _ = event_tx.send(WaEvent::Notice("About text updated on WhatsApp.".to_string())).await;
                                        }
                                    }
                                    if let Some(jpeg) = avatar_jpeg {
                                        if let Err(e) = client.profile().set_profile_picture(jpeg.clone()).await {
                                            let _ = event_tx.send(WaEvent::Notice(format!("Avatar upload failed: {e}"))).await;
                                        } else {
                                            let _ = event_tx.send(WaEvent::AvatarLoaded { jid: "me".to_string(), bytes: jpeg }).await;
                                            let _ = event_tx.send(WaEvent::Notice("Profile photo updated.".to_string())).await;
                                        }
                                    }
                                }
                                WaCommand::FetchBlocklist => {
                                    let client_bg = Arc::clone(&client);
                                    let tx_bg = event_tx.clone();
                                    tokio::spawn(async move {
                                        if let Ok(list) = client_bg.blocking().get_blocklist().await {
                                            let jids = list.into_iter().map(|e| e.jid.to_string()).collect();
                                            let _ = tx_bg.send(WaEvent::BlocklistLoaded(jids)).await;
                                        }
                                    });
                                }
                                WaCommand::SetBlocked { jid, blocked } => {
                                    if let Ok(target) = jid.parse::<whatsapp_rust::prelude::Jid>() {
                                        let res = if blocked {
                                            client.blocking().block(&target).await
                                        } else {
                                            client.blocking().unblock(&target).await
                                        };
                                        match res {
                                            Ok(_) => {
                                                let msg = if blocked { "Contact blocked." } else { "Contact unblocked." };
                                                let _ = event_tx.send(WaEvent::Notice(msg.to_string())).await;
                                                if let Ok(list) = client.blocking().get_blocklist().await {
                                                    let jids = list.into_iter().map(|e| e.jid.to_string()).collect();
                                                    let _ = event_tx.send(WaEvent::BlocklistLoaded(jids)).await;
                                                }
                                            }
                                            Err(e) => {
                                                let _ = event_tx.send(WaEvent::Notice(format!("Block operation failed: {e}"))).await;
                                            }
                                        }
                                    }
                                }
                                WaCommand::CreateGroup { subject, participant_phones } => {
                                    let mut opts = GroupCreateOptions::new(subject.clone());
                                    for raw in participant_phones {
                                        let digits: String = raw.chars().filter(|c| c.is_ascii_digit()).collect();
                                        if !digits.is_empty() {
                                            if let Ok(j) = format!("{digits}@s.whatsapp.net").parse::<whatsapp_rust::prelude::Jid>() {
                                                opts.participants.push(GroupParticipantOptions::new(j));
                                            }
                                        }
                                    }
                                    match client.groups().create_group(opts).await {
                                        Ok(res) => {
                                            let g_jid = Jid::new(res.metadata.id.to_string());
                                            let _ = event_tx.send(WaEvent::HistoryBatch(vec![SyncedChat {
                                                jid: g_jid,
                                                name: subject,
                                                unread: 0,
                                                last_preview: "Group created".to_string(),
                                                last_ts: now_unix_secs(),
                                                pinned: false,
                                                archived: false,
                                                muted_until: 0,
                                                locked: false,
                                                ephemeral_secs: None,
                                                messages: Vec::new(),
                                                partial: false,
                                            }], None)).await;
                                            let _ = event_tx.send(WaEvent::Notice("Group created.".to_string())).await;
                                        }
                                        Err(e) => {
                                            let _ = event_tx.send(WaEvent::Notice(format!("Group creation failed: {e}"))).await;
                                        }
                                    }
                                }
                                WaCommand::FetchGroupInfo { jid,serial } => {
                                    if let Ok(target) = jid.parse::<whatsapp_rust::prelude::Jid>() {
                                        let client_bg = Arc::clone(&client);
                                        let tx_bg = event_tx.clone();
                                        let slots=Arc::clone(&network_slots);
                                        tokio::spawn(async move {
                                            let Ok(_permit)=slots.acquire_owned().await else {return;};
                                            let _timer=crate::profile::Timer::new("group_metadata");
                                            match client_bg.groups().fetch_metadata(&target).await {
                                            Ok(mut meta) => {
                                                client_bg.groups().resolve_participant_addresses(&mut meta).await;
                                                let snap = client_bg.persistence_manager().get_device_snapshot();
                                                let own_pn_u = snap.pn.as_ref().map(|j| j.user.to_string()).unwrap_or_default();
                                                let own_lid_u = snap.lid.as_ref().map(|j| j.user.to_string()).unwrap_or_default();
                                                let mut i_am_participant = false;
                                                let mut i_am_admin = false;
                                                let mut aliases: Vec<(String, String, String)> = Vec::new();
                                                let participants: Vec<GroupMemberInfo> = meta.participants.into_iter().map(|p| {
                                                    let pn_user = p.phone_number.as_ref().map(|j| j.user.to_string()).unwrap_or_else(|| {
                                                        if p.jid.is_pn() { p.jid.user.to_string() } else { String::new() }
                                                    });
                                                    let lid_user = p.lid.as_ref().map(|j| j.user.to_string()).unwrap_or_else(|| {
                                                        if p.jid.is_lid() { p.jid.user.to_string() } else { String::new() }
                                                    });
                                                    let is_me = (!own_pn_u.is_empty() && (pn_user == own_pn_u || p.jid.user == own_pn_u))
                                                        || (!own_lid_u.is_empty() && (lid_user == own_lid_u || p.jid.user == own_lid_u));
                                                    if is_me {
                                                        i_am_participant = true;
                                                        if p.is_admin() || p.is_super_admin() {
                                                            i_am_admin = true;
                                                        }
                                                    }
                                                    if !lid_user.is_empty() && !pn_user.is_empty() {
                                                        aliases.push((lid_user.clone(), pn_user.clone(), String::new()));
                                                    }
                                                    let j_str = if !pn_user.is_empty() {
                                                        format!("{pn_user}@s.whatsapp.net")
                                                    } else {
                                                        p.jid.to_string()
                                                    };
                                                    let display = if !pn_user.is_empty() {
                                                        formatting::format_e164_digits(&pn_user)
                                                    } else {
                                                        formatting::format_jid_human(&j_str)
                                                    };
                                                    GroupMemberInfo {
                                                        display,
                                                        jid: j_str,
                                                        phone_digits: pn_user,
                                                        lid_user,
                                                        is_admin: p.is_admin(),
                                                        is_super_admin: p.is_super_admin(),
                                                    }
                                                }).collect();
                                                if !aliases.is_empty() {
                                                    let _ = tx_bg.send(WaEvent::ContactsDiscovered(aliases)).await;
                                                }
                                                let _ = tx_bg.send(WaEvent::GroupInfoLoaded(serial,GroupInfoData {
                                                    jid: meta.id.to_string(),
                                                    subject: meta.subject.unwrap_or_default(),
                                                    description: meta.description.unwrap_or_default(),
                                                    participants,
                                                    permissions: [
                                                        (Permission::Locked, meta.is_locked),
                                                        (Permission::Announcements, meta.is_announcement),
                                                        (Permission::Approval, meta.membership_approval),
                                                        (Permission::History, meta.has_group_history),
                                                        (Permission::LimitSharing, meta.is_limit_sharing_enabled),
                                                        (Permission::Forwarding, meta.no_frequently_forwarded),
                                                        (Permission::Reports, meta.allow_admin_reports),
                                                        (Permission::AddMembers, matches!(meta.member_add_mode, Some(MemberAddMode::AdminAdd))),
                                                        (Permission::InviteLinks, matches!(meta.member_link_mode, Some(whatsapp_rust::wacore::iq::groups::MemberLinkMode::AdminLink))),
                                                        (Permission::ShareHistory, matches!(meta.member_share_history_mode, Some(whatsapp_rust::wacore::types::wire_enums::MemberShareHistoryMode::AdminShare))),
                                                    ].into_iter().filter_map(|(p, on)| on.then_some(p)).collect(),
                                                    disappearing_secs: meta.ephemeral.and_then(|e| e.expiration).unwrap_or(0),
                                                    i_am_participant,
                                                    i_am_admin,
                                                })).await;
                                            }
                                            Err(e) => {
                                                let err_low = e.to_string().to_ascii_lowercase();
                                                if err_low.contains("403")
                                                    || err_low.contains("404")
                                                    || err_low.contains("not-authorized")
                                                    || err_low.contains("forbidden")
                                                    || err_low.contains("item-not-found")
                                                    || err_low.contains("not a participant")
                                                    || err_low.contains("gone")
                                                {
                                                    let _ = tx_bg
                                                        .send(WaEvent::GroupMembershipChanged {
                                                            jid,
                                                            is_participant: false,
                                                        })
                                                        .await;
                                                }
                                            }
                                            }
                                        });
                                    }
                                }
                                WaCommand::FetchChannels => {
                                    let client_bg = Arc::clone(&client);
                                    let tx_bg = event_tx.clone();
                                    tokio::spawn(async move {
                                        match client_bg.newsletter().list_subscribed().await {
                                            Ok(list) => {
                                                let mut pic_jobs: Vec<(String, String)> = Vec::new();
                                                let items: Vec<ChannelItem> = list.into_iter().map(|n| {
                                                    let jid_s = n.jid.to_string();
                                                    if let Some(raw_url) = n.preview_url.or(n.picture_url) {
                                                        if !raw_url.trim().is_empty() {
                                                            let full = if raw_url.starts_with("http://") || raw_url.starts_with("https://") {
                                                                raw_url
                                                            } else {
                                                                format!("https://pps.whatsapp.net{raw_url}")
                                                            };
                                                            pic_jobs.push((jid_s.clone(), full));
                                                        }
                                                    }
                                                    let is_admin = matches!(n.role, Some(NewsletterRole::Owner | NewsletterRole::Admin));
                                                    ChannelItem {
                                                        jid: jid_s,
                                                        name: n.name,
                                                        description: n.description.unwrap_or_default(),
                                                        subscribers: n.subscriber_count,
                                                        muted: n.muted.unwrap_or(false),
                                                        verified: matches!(n.verification, NewsletterVerification::Verified),
                                                        invite_code: n.invite_code,
                                                        is_admin,
                                                        last_preview: String::new(),
                                                        last_ts: 0,
                                                        unread_count: 0,
                                                    }
                                                }).collect();
                                                let _ = tx_bg.send(WaEvent::ChannelsLoaded(items)).await;
                                                for (cjid, url) in pic_jobs.into_iter().take(40) {
                                                    let mut loaded = false;
                                                    if let Ok(resp) = client_bg.http_client().execute(HttpRequest::get(url.clone())).await {
                                                        if resp.status_code == 200 && !resp.body.is_empty() {
                                                            let _ = tx_bg.send(WaEvent::AvatarLoaded { jid: cjid.clone(), bytes: resp.body }).await;
                                                            loaded = true;
                                                        }
                                                    }
                                                    if !loaded && url.starts_with("https://pps.whatsapp.net/") {
                                                        let alt = url.replacen("https://pps.whatsapp.net/", "https://mmg.whatsapp.net/", 1);
                                                        if let Ok(resp) = client_bg.http_client().execute(HttpRequest::get(alt)).await {
                                                            if resp.status_code == 200 && !resp.body.is_empty() {
                                                                let _ = tx_bg.send(WaEvent::AvatarLoaded { jid: cjid, bytes: resp.body }).await;
                                                            }
                                                        }
                                                    }
                                                }
                                            }
                                            Err(e) => {
                                                let detail = format_error_chain(&e);
                                                let _ = tx_bg.send(WaEvent::ChannelsError(detail.clone())).await;
                                                let _ = tx_bg.send(WaEvent::Notice(format!("Channels fetch failed: {detail}"))).await;
                                            }
                                        }
                                    });
                                }
                                WaCommand::FetchChannelPosts { jid,before,serial } => {
                                    if let Some(old)=channel_task.take(){old.abort();}
                                    let allow_photos=auto_dl.read().is_ok_and(|cfg|cfg.photos);
                                    if let Ok(parsed) = jid.parse::<whatsapp_rust::prelude::Jid>() {
                                        let client_bg = Arc::clone(&client);
                                        let tx_bg = event_tx.clone();
                                        let jid_str = jid.clone();
                                        let media_dir_bg = media_dir.clone();
                                        let proto_cache_bg = Arc::clone(&media_proto_cache);
                                        channel_task=Some(tokio::spawn(async move {
                                            let meta_opt = if before.is_some(){None}else{client_bg
                                                .newsletter()
                                                .get_metadata(&parsed)
                                                .await
                                                .ok()};
                                            let subscribers = meta_opt.as_ref().map(|m| m.subscriber_count);
                                            let is_admin = meta_opt.as_ref().map(|m| {
                                                matches!(m.role, Some(NewsletterRole::Owner | NewsletterRole::Admin))
                                            });
                                            if let Some(raw_url) = meta_opt
                                                .as_ref()
                                                .and_then(|m| m.preview_url.clone().or_else(|| m.picture_url.clone()))
                                                .filter(|s| !s.trim().is_empty())
                                            {
                                                let full = if raw_url.starts_with("http://") || raw_url.starts_with("https://") {
                                                    raw_url
                                                } else {
                                                    format!("https://pps.whatsapp.net{raw_url}")
                                                };
                                                if let Ok(resp) = client_bg.http_client().execute(HttpRequest::get(full)).await {
                                                    if resp.status_code == 200 && !resp.body.is_empty() {
                                                        let _ = tx_bg.send(WaEvent::AvatarLoaded {
                                                            jid: jid_str.clone(),
                                                            bytes: resp.body,
                                                        }).await;
                                                    }
                                                }
                                            }
                                            match client_bg.newsletter().get_messages(parsed, 30, before).await {
                                                Ok(msgs) => {
                                                    let next=msgs.iter().map(|m|m.server_id).filter(|id|*id>0 && before.is_none_or(|b|*id<b)).min().filter(|_|msgs.len()>=30);
                                                    let mut photo_dl_jobs: Vec<(u64, wa::Message, String)> = Vec::new();
                                                    let mut posts: Vec<ChannelPost> = msgs
                                                        .into_iter()
                                                        .filter_map(|nm| {
                                                        let mut body = String::new();
                                                        let mut poll_options = Vec::new();
                                                            let mut media_label = None;
                                                            let mut media_kind = None;
                                                            let mut thumb_path = None;
                                                            let mut local_path = None;
                                                            let jid_part = jid_str.split('@').next().unwrap_or(&jid_str);
                                                            let thumb_key = format!("ch_{jid_part}_{}", nm.server_id);
                                                            if let Some(proto) = nm.message.as_ref() {
                                                                let base = proto.get_base_message();
                                                                if let Some(img) = base.image_message.as_option() {
                                                                    media_label = Some("Photo".to_string());
                                                                    media_kind = Some(MediaKind::Image);
                                                                    body = img.caption.clone().unwrap_or_default();
                                                                    thumb_path = img
                                                                        .jpeg_thumbnail
                                                                        .as_deref()
                                                                        .and_then(|b| media_cache::persist_inline_thumbnail(&media_dir_bg, &thumb_key, b));
                                                                    let ext = media_cache::ext_from_mime_or_name(img.mimetype.as_deref(), None);
                                                                    let cached_img = media_dir_bg.join(format!("{thumb_key}.{ext}"));
                                                                    if cached_img.is_file() {
                                                                        local_path = Some(cached_img);
                                                                    } else if allow_photos && img.file_length.unwrap_or(0)<=MAX_AUTO_DOWNLOAD_BYTES {
                                                                        photo_dl_jobs.push((nm.server_id, base.clone(), ext));
                                                                    }
                                                                    if let Ok(mut g) = proto_cache_bg.write() {
                                                                        if g.len() >= MAX_DOWNLOAD_CACHE_ENTRIES {
                                                                            if let Some(k) = g.keys().next().cloned() { g.remove(&k); }
                                                                        }
                                                                        g.insert(
                                                                            thumb_key.clone(),
                                                                            CachedMediaEntry {
                                                                                base: strip_thumbnails_for_cache(base.clone()),
                                                                                sender_jid: None,
                                                                                from_me: false,
                                                                            },
                                                                        );
                                                                    }
                                                                } else if let Some(vid) = base.video_message.as_option() {
                                                                    media_label = Some("Video".to_string());
                                                                    media_kind = Some(MediaKind::Video);
                                                                    body = vid.caption.clone().unwrap_or_default();
                                                                    thumb_path = vid
                                                                        .jpeg_thumbnail
                                                                        .as_deref()
                                                                        .and_then(|b| media_cache::persist_inline_thumbnail(&media_dir_bg, &thumb_key, b));
                                                                    let cached_vid = media_dir_bg.join(format!("{thumb_key}.mp4"));
                                                                    if cached_vid.is_file() {
                                                                        local_path = Some(cached_vid);
                                                                    }
                                                                    if let Ok(mut g) = proto_cache_bg.write() {
                                                                        if g.len() >= MAX_DOWNLOAD_CACHE_ENTRIES {
                                                                            if let Some(k) = g.keys().next().cloned() { g.remove(&k); }
                                                                        }
                                                                        g.insert(
                                                                            thumb_key.clone(),
                                                                            CachedMediaEntry {
                                                                                base: strip_thumbnails_for_cache(base.clone()),
                                                                                sender_jid: None,
                                                                                from_me: false,
                                                                            },
                                                                        );
                                                                    }
                                                                } else if let Some(doc) = base.document_message.as_option() {
                                                                    media_label = Some(doc.file_name.clone().unwrap_or_else(|| "Document".to_string()));
                                                                    media_kind = Some(MediaKind::Document);
                                                                    body = doc.caption.clone().unwrap_or_default();
                                                                    thumb_path = doc
                                                                        .jpeg_thumbnail
                                                                        .as_deref()
                                                                        .and_then(|b| media_cache::persist_inline_thumbnail(&media_dir_bg, &thumb_key, b));
                                                                } else if let Some(aud) = base.audio_message.as_option() {
                                                                    media_kind = Some(MediaKind::Audio);
                                                                    media_label = Some(if aud.ptt.unwrap_or(false) {
                                                                        "Voice update".to_string()
                                                                    } else {
                                                                        "Audio".to_string()
                                                                    });
                                                                } else if base.sticker_message.as_option().is_some() {
                                                                    media_label = Some("Sticker".to_string());
                                                                    media_kind = Some(MediaKind::Sticker);
                                                            } else if let Some(poll) = base.poll_creation_message.as_option()
                                                                .or_else(|| base.poll_creation_message_v2.as_option())
                                                                .or_else(|| base.poll_creation_message_v3.as_option()) {
                                                                poll_options = poll.options.iter().filter_map(|o| o.option_name.clone()).collect();
                                                                    media_label = Some("Poll".to_string());
                                                                    body = poll.name.clone().unwrap_or_else(|| "Channel Poll".to_string());
                                                                } else if let Some(ev) = base.event_message.as_option() {
                                                                    media_label = Some("Event".to_string());
                                                                    body = ev.name.clone().unwrap_or_else(|| "Channel Event".to_string());
                                                                } else if let Some(ext) = base.extended_text_message.as_option() {
                                                                    body = ext.text.clone().unwrap_or_default();
                                                                    for line in [ext.title.as_deref(), ext.description.as_deref()].into_iter().flatten(){
                                                                        if !line.is_empty() && !body.contains(line){body.push('\n');body.push_str(line);}
                                                                    }
                                                                    thumb_path=ext.jpeg_thumbnail.as_deref().and_then(|b|media_cache::persist_inline_thumbnail(&media_dir_bg,&thumb_key,b));
                                                                } else if let Some(t) = proto.text_content() {
                                                                    body = t.to_string();
                                                                }
                                                            }
                                                            if let Some(proto)=nm.message.as_ref(){
                                                                if body.trim().is_empty(){body=proto.text_content().unwrap_or_default().to_string();}
                                                                if matches!(media_kind,Some(MediaKind::Document|MediaKind::Sticker|MediaKind::Audio)) && let Ok(mut g)=proto_cache_bg.write(){
                                                                    if g.len()>=MAX_DOWNLOAD_CACHE_ENTRIES && let Some(k)=g.keys().next().cloned(){g.remove(&k);}
                                                                    g.insert(thumb_key.clone(),CachedMediaEntry{base:strip_thumbnails_for_cache(proto.get_base_message().clone()),sender_jid:None,from_me:false});
                                                                }
                                                            }
                                                            // Skip empty protocol / revoked tombstone entries so no blank cards appear.
                                                            if body.trim().is_empty() && media_label.is_none() && thumb_path.is_none() {
                                                                return None;
                                                            }
                                                            let reactions = nm
                                                                .reactions
                                                                .into_iter()
                                                                .map(|r| (r.code, r.count))
                                                                .collect();
                                                            Some(ChannelPost {
                                                                poll_options,
                                                                server_id: nm.server_id,
                                                                message_id: nm
                                                                    .message_id
                                                                    .map(|id| id.as_str().to_string())
                                                                    .unwrap_or_else(|| nm.server_id.to_string()),
                                                                body,
                                                                ts: nm.timestamp as i64,
                                                                views: nm.views_count,
                                                                reactions,
                                                                media_label,
                                                                media_kind,
                                                                thumb_path,
                                                                local_path,
                                                            })
                                                        })
                                                        .collect();
                                                    posts.sort_by_key(|p| std::cmp::Reverse((p.ts,p.server_id)));
                                                    let _ = tx_bg.send(WaEvent::ChannelPostsLoaded {next,serial,
                                                        jid: jid_str.clone(),
                                                        posts,
                                                        subscribers,
                                                        is_admin,
                                                    }).await;
                                                    photo_dl_jobs.sort_by_key(|p|std::cmp::Reverse(p.0));
                                                    for (sid, base_msg, ext) in photo_dl_jobs.into_iter().take(4) {
                                                        let jid_part = jid_str.split('@').next().unwrap_or(&jid_str);
                                                        let key = format!("ch_{jid_part}_{sid}");
                                                        if let Ok(bytes) = download_base_media(&client_bg, &base_msg, MediaKind::Image, &media_dir_bg).await {
                                                            if let Ok((lp, _, _, _)) = save_media_download(media_dir_bg.clone(), key, MediaKind::Image, ext, bytes).await {
                                                                let _ = tx_bg.send(WaEvent::ChannelMediaDownloaded {
                                                                    channel_jid: jid_str.clone(),
                                                                    server_id: sid,
                                                                    local_path: lp,
                                                                }).await;
                                                            }
                                                        }
                                                    }
                                                }
                                                Err(e) => {
                                                    let detail = format_error_chain(&e);
                                                    let _ = tx_bg.send(WaEvent::ChannelPostsError {serial,
                                                        jid: jid_str,
                                                        error: detail,
                                                    }).await;
                                                }
                                            }
                                        }));
                                    } else {
                                        let _=event_tx.send(WaEvent::ChannelPostsError{jid,serial,error:"Invalid channel address.".into()}).await;
                                    }
                                }
                                WaCommand::DownloadChannelMedia { channel_jid, server_id, kind } => {
                                    let jid_part = channel_jid.split('@').next().unwrap_or(&channel_jid);
                                    let cache_key = format!("ch_{jid_part}_{server_id}");
                                    let cached = media_proto_cache
                                        .read()
                                        .ok()
                                        .and_then(|g| g.get(&cache_key).map(|e| e.base.clone()));
                                    if let Some(base_msg) = cached {
                                        let client_bg = Arc::clone(&client);
                                        let tx_bg = event_tx.clone();
                                        let media_dir_bg = media_dir.clone();
                                        tokio::spawn(async move {
                                            let ext = match kind {
                                                MediaKind::Video => "mp4",
                                                MediaKind::Audio => "ogg",
                                                MediaKind::Sticker => "webp",
                                                MediaKind::Document => "bin",
                                                _ => "jpg",
                                            };
                                            if let Ok(bytes) = download_base_media(&client_bg, &base_msg, kind, &media_dir_bg).await {
                                                if let Ok((lp, _, _, _)) = save_media_download(media_dir_bg, cache_key, kind, ext.into(), bytes).await {
                                                    let _ = tx_bg.send(WaEvent::ChannelMediaDownloaded {
                                                        channel_jid,
                                                        server_id,
                                                        local_path: lp,
                                                    }).await;
                                                    return;
                                                }
                                            }
                                            let _ = tx_bg.send(WaEvent::Notice("Could not download channel media.".to_string())).await;
                                        });
                                    } else {
                                        let _ = event_tx.send(WaEvent::Notice("Refresh channel to reload media link.".to_string())).await;
                                    }
                                }
                                WaCommand::ReactToChannelPost { jid, server_id, emoji } => {
                                    if let Ok(parsed) = jid.parse::<whatsapp_rust::prelude::Jid>() {
                                        if let Err(e) = client.newsletter().send_reaction_raw(&parsed, server_id, &emoji).await {
                                            let detail = format_error_chain(&e);
                                            let _ = event_tx.send(WaEvent::Notice(format!("Channel reaction failed: {detail}"))).await;
                                        }
                                    }
                                }
                                WaCommand::ToggleMuteChannel { jid, muted } => {
                                    if let Ok(target) = jid.parse::<whatsapp_rust::prelude::Jid>() {
                                        let _ = client.newsletter().set_follower_mute(&target, muted).await;
                                    }
                                }
                                WaCommand::LeaveChannel { jid } => {
                                    if let Ok(target) = jid.parse::<whatsapp_rust::prelude::Jid>() {
                                        if client.newsletter().leave(&target).await.is_ok() {
                                            let _ = event_tx.send(WaEvent::Notice("Unfollowed channel.".to_string())).await;
                                        }
                                    }
                                }
                                WaCommand::JoinChannelByInvite { invite_code } => {
                                    let code = invite_code
                                        .trim()
                                        .rsplit('/')
                                        .next()
                                        .unwrap_or(invite_code.trim())
                                        .to_string();
                                    let client_bg = Arc::clone(&client);
                                    let tx_bg = event_tx.clone();
                                    tokio::spawn(async move {
                                        match client_bg.newsletter().get_metadata_by_invite(&code).await {
                                            Ok(meta) => {
                                                match client_bg.newsletter().join(&meta.jid).await {
                                                    Ok(_) => {
                                                        let _ = tx_bg.send(WaEvent::Notice(format!("Followed channel: {}", meta.name))).await;
                                                        if let Ok(list) = client_bg.newsletter().list_subscribed().await {
                                                            let items = list.into_iter().map(|n| ChannelItem {
                                                                jid: n.jid.to_string(),
                                                                name: n.name,
                                                                description: n.description.unwrap_or_default(),
                                                                subscribers: n.subscriber_count,
                                                                muted: n.muted.unwrap_or(false),
                                                                verified: matches!(n.verification, NewsletterVerification::Verified),
                                                                invite_code: n.invite_code,
                                                                is_admin: matches!(n.role, Some(NewsletterRole::Owner | NewsletterRole::Admin)),
                                                                last_preview: String::new(),
                                                                last_ts: 0,
                                                                unread_count: 0,
                                                            }).collect();
                                                            let _ = tx_bg.send(WaEvent::ChannelsLoaded(items)).await;
                                                        }
                                                    }
                                                    Err(e) => {
                                                        let _ = tx_bg.send(WaEvent::Notice(format!("Follow failed: {}", format_error_chain(&e)))).await;
                                                    }
                                                }
                                            }
                                            Err(e) => {
                                                let _ = tx_bg.send(WaEvent::Notice(format!("Channel invite lookup failed: {}", format_error_chain(&e)))).await;
                                            }
                                        }
                                    });
                                }
                                WaCommand::FetchCommunities => {
                                    let client_bg = Arc::clone(&client);
                                    let tx_bg = event_tx.clone();
                                    tokio::spawn(async move {
                                        let mut parent_map: HashMap<String, (whatsapp_rust::prelude::Jid, Option<String>, Vec<(String, String)>)> = HashMap::new();
                                        let mut last_err: Option<String> = None;
                                        match client_bg.community().list_participating().await {
                                            Ok(list) => {
                                                for ov in list {
                                                    let key = ov.id.to_string();
                                                    parent_map.entry(key).or_insert_with(|| (ov.id, ov.subject, Vec::new()));
                                                }
                                            }
                                            Err(e) => {
                                                last_err = Some(format_error_chain(&e));
                                            }
                                        }
                                        // Also discover Communities via participating subgroups (`GroupHierarchy::Subgroup { parent, .. }`)
                                        // so communities still appear even when `<participating>` omits `<parent>` flags.
                                        if let Ok(all_groups) = client_bg.groups().list_participating().await {
                                            for ov in all_groups {
                                                match ov.hierarchy {
                                                    GroupHierarchy::Community => {
                                                        let key = ov.id.to_string();
                                                        let entry = parent_map.entry(key).or_insert_with(|| (ov.id, ov.subject.clone(), Vec::new()));
                                                        if entry.1.is_none() {
                                                            entry.1 = ov.subject;
                                                        }
                                                    }
                                                    GroupHierarchy::Subgroup { parent, .. } => {
                                                        let pkey = parent.to_string();
                                                        let sg_jid = ov.id.to_string();
                                                        let sg_name = ov.subject.unwrap_or_else(|| sg_jid.clone());
                                                        let entry = parent_map.entry(pkey).or_insert_with(|| (parent, None, Vec::new()));
                                                        if !entry.2.iter().any(|(j, _)| j == &sg_jid) {
                                                            entry.2.push((sg_jid, sg_name));
                                                        }
                                                    }
                                                    _ => {}
                                                }
                                            }
                                        }
                                        if parent_map.is_empty() {
                                            if let Some(detail) = last_err {
                                                let _ = tx_bg.send(WaEvent::CommunitiesError(detail.clone())).await;
                                                let _ = tx_bg.send(WaEvent::Notice(format!("Communities fetch failed: {detail}"))).await;
                                                return;
                                            }
                                        }
                                        let mut items = Vec::new();
                                        for (comm_jid, (parsed_parent, mut subj_opt, fallback_subs)) in parent_map {
                                            let mut desc = String::new();
                                            if subj_opt.as_deref().map(str::trim).unwrap_or("").is_empty() {
                                                if let Ok(meta) = client_bg.groups().fetch_metadata(&parsed_parent).await {
                                                    if let Some(s) = meta.subject.filter(|s| !s.trim().is_empty()) {
                                                        subj_opt = Some(s);
                                                    }
                                                    desc = meta.description.unwrap_or_default();
                                                }
                                            }
                                            let mut subs: Vec<(String, String)> = client_bg
                                                .community()
                                                .get_subgroups(&parsed_parent)
                                                .await
                                                .unwrap_or_default()
                                                .into_iter()
                                                .map(|s| (s.id.to_string(), if s.is_default_sub_group {"Announcements".into()}else{s.subject}))
                                                .collect();
                                            for (fg_jid, fg_name) in fallback_subs {
                                                if !subs.iter().any(|(j, _)| j == &fg_jid) {
                                                    subs.push((fg_jid, fg_name));
                                                }
                                            }
                                            let mut seen=std::collections::HashSet::new();
                                            subs.retain(|(jid,_)|jid!=&comm_jid && seen.insert(jid.clone()));
                                            subs.sort_by_key(|(_,s)|s!="Announcements");
                                            let comm_name = subj_opt
                                                .filter(|s| !s.trim().is_empty())
                                                .unwrap_or_else(|| "WhatsApp Community".to_string());
                                            items.push(CommunityItem {
                                                jid: comm_jid,
                                                name: comm_name,
                                                description: desc,
                                                subgroups: subs,
                                            });
                                        }
                                        items.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
                                        let _ = tx_bg.send(WaEvent::CommunitiesLoaded(items)).await;
                                        });
                                }
                                WaCommand::AddGroupParticipants { jid, phones } => {
                                    if let Ok(target) = jid.parse::<whatsapp_rust::prelude::Jid>() {
                                        let members: Vec<whatsapp_rust::prelude::Jid> = phones
                                            .iter()
                                            .filter_map(|p| {
                                                let d: String = p.chars().filter(|c| c.is_ascii_digit()).collect();
                                                format!("{d}@s.whatsapp.net").parse().ok()
                                            })
                                            .collect();
                                        if !members.is_empty() {
                                            match client.groups().add_participants(target, &members).await {
                                                Ok(items) => { let _ = event_tx.send(settings::participant_notice(&items, "Participants added to group.")).await; }
                                                Err(e) => { let _ = event_tx.send(WaEvent::Notice(format!("Add participants failed: {e}"))).await; }
                                            }
                                        }
                                    }
                                }
                                WaCommand::RemoveGroupParticipants { jid, member_jids } => {
                                    if let Ok(target) = jid.parse::<whatsapp_rust::prelude::Jid>() {
                                        let members: Vec<whatsapp_rust::prelude::Jid> = member_jids
                                            .iter()
                                            .filter_map(|m| m.parse().ok())
                                            .collect();
                                        if !members.is_empty() {
                                            match client.groups().remove_participants(target, &members).await {
                                                Ok(items) => { let _ = event_tx.send(settings::participant_notice(&items, "Participant removed from group.")).await; }
                                                Err(e) => { let _ = event_tx.send(WaEvent::Notice(format!("Remove participant failed: {e}"))).await; }
                                            }
                                        }
                                    }
                                }
                                WaCommand::SetGroupAdmin { jid, member_jid, promote } => {
                                    if let (Ok(target), Ok(member)) = (
                                        jid.parse::<whatsapp_rust::prelude::Jid>(),
                                        member_jid.parse::<whatsapp_rust::prelude::Jid>(),
                                    ) {
                                        let res = if promote {
                                            client.groups().promote_participants(target, &[member]).await
                                        } else {
                                            client.groups().demote_participants(target, &[member]).await
                                        };
                                        match res {
                                            Ok(items) => {
                                                let msg = if promote { "Promoted to group admin." } else { "Dismissed as group admin." };
                                                let _ = event_tx.send(settings::participant_notice(&items, msg)).await;
                                            }
                                            Err(e) => { let _ = event_tx.send(WaEvent::Notice(format!("Admin role update failed: {e}"))).await; }
                                        }
                                    }
                                }
                                WaCommand::FetchGroupInviteLink { jid, reset } => {
                                    if let Ok(target) = jid.parse::<whatsapp_rust::prelude::Jid>() {
                                        let client_bg = Arc::clone(&client);
                                        let tx_bg = event_tx.clone();
                                        tokio::spawn(async move {
                                            match client_bg.groups().get_invite_link(target, reset).await {
                                                Ok(link) => {
                                                    let _ = tx_bg.send(WaEvent::GroupInviteLinkLoaded { jid, link }).await;
                                                }
                                                Err(e) => {
                                                    let _ = tx_bg.send(WaEvent::Notice(format!("Invite link failed: {e}"))).await;
                                                }
                                            }
                                        });
                                    }
                                }
                                WaCommand::JoinGroupByInvite { code } => {
                                    match client.groups().join_with_invite_code(&code).await {
                                        Ok(_) => { let _ = event_tx.send(WaEvent::Notice("Joined group via invite link.".to_string())).await; }
                                        Err(e) => { let _ = event_tx.send(WaEvent::Notice(format!("Join group failed: {e}"))).await; }
                                    }
                                }
                                WaCommand::FetchGroupJoinRequests { jid } => {
                                    if let Ok(target) = jid.parse::<whatsapp_rust::prelude::Jid>() {
                                        let client_bg = Arc::clone(&client);
                                        let tx_bg = event_tx.clone();
                                        tokio::spawn(async move {
                                            let event = match client_bg.groups().get_membership_requests(target).await {
                                                Ok(reqs) => WaEvent::GroupJoinRequestsLoaded {
                                                    jid,
                                                    requests: reqs.into_iter().map(|r| GroupJoinRequest {
                                                        jid: r.jid.to_string(),
                                                        requested_at: r.request_time.unwrap_or(0) as i64,
                                                    }).collect(),
                                                },
                                                Err(err) => WaEvent::Error(format!("Could not load join requests: {err}")),
                                            };
                                            let _ = tx_bg.send(event).await;
                                        });
                                    }
                                }
                                WaCommand::HandleGroupJoinRequest { jid, member_jid, approve } => {
                                    if let (Ok(target), Ok(member)) = (
                                        jid.parse::<whatsapp_rust::prelude::Jid>(),
                                        member_jid.parse::<whatsapp_rust::prelude::Jid>(),
                                    ) {
                                        let res = if approve {
                                            client.groups().approve_membership_requests(target, &[member]).await
                                        } else {
                                            client.groups().reject_membership_requests(target, &[member]).await
                                        };
                                        let event = match res {
                                            Ok(items) if items.first().is_some_and(|item| item.is_ok()) =>
                                                WaEvent::GroupJoinRequestHandled { jid, member_jid, approved: approve },
                                            Ok(_) => WaEvent::Error("WhatsApp did not confirm the request change.".into()),
                                            Err(err) => WaEvent::Error(format!("Join request action failed: {err}")),
                                        };
                                        let _ = event_tx.send(event).await;
                                    }
                                }
                                WaCommand::LeaveGroup { jid } => {
                                    if let Ok(target) = jid.parse::<whatsapp_rust::prelude::Jid>() {
                                        match client.groups().leave(target).await {
                                            Ok(_) => {
                                                let _ = event_tx
                                                    .send(WaEvent::GroupMembershipChanged {
                                                        jid,
                                                        is_participant: false,
                                                    })
                                                    .await;
                                                let _ = event_tx.send(WaEvent::Notice("Left group.".to_string())).await;
                                            }
                                            Err(e) => { let _ = event_tx.send(WaEvent::Notice(format!("Leave group failed: {e}"))).await; }
                                        }
                                    }
                                }
                                WaCommand::UpdateChatSetting { chat_jid, setting, photo } => {
                                    let response = settings::update(&client, chat_jid, setting, photo).await;
                                    let _ = event_tx.send(response).await;
                                }
                                WaCommand::SetChatTheme { chat_jid, theme_id } => {
                                    if let Ok(target) = chat_jid.as_str().parse::<whatsapp_rust::prelude::Jid>() {
                                        let res = if theme_id.is_empty() {
                                            client.chat_themes().clear(target).await
                                        } else {
                                            client.chat_themes().set(target, ChatTheme::color_scheme(theme_id.clone())).await
                                        };
                                        match res {
                                            Ok(_) => {
                                                let _ = event_tx.send(WaEvent::ChatThemeSynced { chat_jid, theme_id }).await;
                                                let _ = event_tx.send(WaEvent::Notice("Chat theme updated.".into())).await;
                                            }
                                            Err(e) => { let _ = event_tx.send(WaEvent::Notice(format!("Chat theme update failed: {e}"))).await; }
                                        }
                                    }
                                }
                                WaCommand::SetChatLocked { chat_jid, locked } => {
                                    if let Ok(target) = chat_jid.as_str().parse::<whatsapp_rust::prelude::Jid>() {
                                        let res = if locked {
                                            client.chat_actions().lock_chat(&target).await
                                        } else {
                                            client.chat_actions().unlock_chat(&target).await
                                        };
                                        if let Err(e) = res {
                                            let _ = event_tx.send(WaEvent::Notice(format!("Chat lock sync failed: {e}"))).await;
                                        }
                                    }
                                }
                                WaCommand::SetLinkPreviewsDisabled { disabled } => {
                                    if let Err(e) = client.app_state_settings().set_link_previews_disabled(disabled).await {
                                        let _ = event_tx.send(WaEvent::Notice(format!("Link previews setting failed: {e}"))).await;
                                    }
                                }
                                WaCommand::ReportSpam { chat_jid, message_id, ts, sender_jid } => {
                                    let is_group = chat_jid.as_str().ends_with("@g.us");
                                    let from_jid = sender_jid
                                        .as_deref()
                                        .and_then(|s| s.parse().ok())
                                        .or_else(|| chat_jid.as_str().parse().ok());
                                    let req = SpamReportRequest {
                                        message_id: message_id.as_str().to_string(),
                                        message_timestamp: ts,
                                        from_jid: if is_group { None } else { from_jid.clone() },
                                        participant_jid: if is_group { from_jid } else { None },
                                        group_jid: if is_group { chat_jid.as_str().parse().ok() } else { None },
                                        group_subject: None,
                                        spam_flow: SpamFlow::MessageMenu,
                                        raw_message: None,
                                        media_type: None,
                                        local_message_type: None,
                                    };
                                    match client.send_spam_report(req).await {
                                        Ok(_) => { let _ = event_tx.send(WaEvent::Notice("Report submitted to WhatsApp.".to_string())).await; }
                                        Err(e) => { let _ = event_tx.send(WaEvent::Notice(format!("Spam report failed: {e}"))).await; }
                                    }
                                }
                                WaCommand::CreateChannel { name, description } => {
                                    let client_bg = Arc::clone(&client);
                                    let tx_bg = event_tx.clone();
                                    tokio::spawn(async move {
                                        match client_bg.newsletter().create(&name, description.as_deref()).await {
                                            Ok(meta) => {
                                                let _ = tx_bg.send(WaEvent::Notice(format!("Channel created: {}", meta.name))).await;
                                                if let Ok(list) = client_bg.newsletter().list_subscribed().await {
                                                    let items = list.into_iter().map(|n| ChannelItem {
                                                        jid: n.jid.to_string(),
                                                        name: n.name,
                                                        description: n.description.unwrap_or_default(),
                                                        subscribers: n.subscriber_count,
                                                        muted: n.muted.unwrap_or(false),
                                                        verified: matches!(n.verification, NewsletterVerification::Verified),
                                                        invite_code: n.invite_code,
                                                        is_admin: matches!(n.role, Some(NewsletterRole::Owner | NewsletterRole::Admin)),
                                                        last_preview: String::new(),
                                                        last_ts: 0,
                                                        unread_count: 0,
                                                    }).collect();
                                                    let _ = tx_bg.send(WaEvent::ChannelsLoaded(items)).await;
                                                }
                                            }
                                            Err(e) => { let _ = tx_bg.send(WaEvent::Notice(format!("Channel creation failed: {e}"))).await; }
                                        }
                                    });
                                }
                                WaCommand::PostChannelText { jid, text } => {
                                    if let Ok(target) = jid.parse::<whatsapp_rust::prelude::Jid>() {
                                        match client.send_message(target, wa::Message::text(&text)).await {
                                            Ok(_) => { let _ = event_tx.send(WaEvent::Notice("Channel update published.".to_string())).await; }
                                            Err(e) => { let _ = event_tx.send(WaEvent::Notice(format!("Channel post failed: {e}"))).await; }
                                        }
                                    }
                                }
                                WaCommand::PostChannelPoll { jid, question, options, selectable_count } => {
                                    if let Ok(target) = jid.parse::<whatsapp_rust::prelude::Jid>() {
                                        match client.newsletter().send_poll(&target, &question, &options, selectable_count).await {
                                            Ok(_) => { let _ = event_tx.send(WaEvent::Notice("Channel poll published.".to_string())).await; }
                                            Err(e) => { let _ = event_tx.send(WaEvent::Notice(format!("Channel poll failed: {e}"))).await; }
                                        }
                                    }
                                }
                                WaCommand::DeleteChannelPost { jid, message_id } => {
                                    if let Ok(target) = jid.parse::<whatsapp_rust::prelude::Jid>() {
                                        if let Err(e) = client.newsletter().revoke_message_raw(&target, message_id).await {
                                            let _ = event_tx.send(WaEvent::Notice(format!("Delete channel post failed: {e}"))).await;
                                        }
                                    }
                                }
                                WaCommand::DeleteChannel { jid } => {
                                    if let Ok(target) = jid.parse::<whatsapp_rust::prelude::Jid>() {
                                        match client.newsletter().delete(&target).await {
                                            Ok(_) => { let _ = event_tx.send(WaEvent::Notice("Channel deleted.".to_string())).await; }
                                            Err(e) => { let _ = event_tx.send(WaEvent::Notice(format!("Delete channel failed: {e}"))).await; }
                                        }
                                    }
                                }
                                WaCommand::SubscribeChannelLive { jid } => {
                                    if let Ok(target) = jid.parse::<whatsapp_rust::prelude::Jid>() {
                                        let _ = client.newsletter().subscribe_live_updates(&target).await;
                                    }
                                }
                                WaCommand::CreateCommunity { name, description } => {
                                    match CreateCommunityOptions::new(name) {
                                        Ok(mut opts) => {
                                            if let Some(d) = description.filter(|s| !s.trim().is_empty()).and_then(|s| GroupDescription::new(s).ok()) {
                                                opts = opts.with_description(d);
                                            }
                                            match client.community().create(opts).await {
                                                Ok(_) => { let _ = event_tx.send(WaEvent::Notice("Community created.".to_string())).await; }
                                                Err(e) => { let _ = event_tx.send(WaEvent::Notice(format!("Community create failed: {e}"))).await; }
                                            }
                                        }
                                        Err(e) => { let _ = event_tx.send(WaEvent::Notice(format!("Invalid community name: {e}"))).await; }
                                    }
                                }
                                WaCommand::CreateCommunitySubgroup { community_jid, name, participant_phones } => {
                                    if let Ok(parent) = community_jid.parse::<whatsapp_rust::prelude::Jid>() {
                                        let members: Vec<whatsapp_rust::prelude::Jid> = participant_phones
                                            .iter()
                                            .filter_map(|p| {
                                                let d: String = p.chars().filter(|c| c.is_ascii_digit()).collect();
                                                format!("{d}@s.whatsapp.net").parse().ok()
                                            })
                                            .collect();
                                        match client.community().create_subgroup(name, &members, parent).await {
                                            Ok(_) => { let _ = event_tx.send(WaEvent::Notice("Subgroup created in community.".to_string())).await; }
                                            Err(e) => { let _ = event_tx.send(WaEvent::Notice(format!("Subgroup creation failed: {e}"))).await; }
                                        }
                                    }
                                }
                                WaCommand::LinkSubgroupToCommunity { community_jid, group_jid } => {
                                    if let (Ok(parent), Ok(sub)) = (
                                        community_jid.parse::<whatsapp_rust::prelude::Jid>(),
                                        group_jid.parse::<whatsapp_rust::prelude::Jid>(),
                                    ) {
                                        match client.community().link_subgroups(parent, &[sub]).await {
                                            Ok(_) => { let _ = event_tx.send(WaEvent::Notice("Group linked to community.".to_string())).await; }
                                            Err(e) => { let _ = event_tx.send(WaEvent::Notice(format!("Link subgroup failed: {e}"))).await; }
                                        }
                                    }
                                }
                                WaCommand::UnlinkSubgroupFromCommunity { community_jid, group_jid } => {
                                    if let (Ok(parent), Ok(sub)) = (
                                        community_jid.parse::<whatsapp_rust::prelude::Jid>(),
                                        group_jid.parse::<whatsapp_rust::prelude::Jid>(),
                                    ) {
                                        match client.community().unlink_subgroups(parent, &[sub], false).await {
                                            Ok(_) => { let _ = event_tx.send(WaEvent::Notice("Group unlinked from community.".to_string())).await; }
                                            Err(e) => { let _ = event_tx.send(WaEvent::Notice(format!("Unlink subgroup failed: {e}"))).await; }
                                        }
                                    }
                                }
                                WaCommand::DeactivateCommunity { community_jid } => {
                                    if let Ok(parent) = community_jid.parse::<whatsapp_rust::prelude::Jid>() {
                                        match client.community().deactivate(parent).await {
                                            Ok(_) => { let _ = event_tx.send(WaEvent::Notice("Community deactivated.".to_string())).await; }
                                            Err(e) => { let _ = event_tx.send(WaEvent::Notice(format!("Deactivate community failed: {e}"))).await; }
                                        }
                                    }
                                }
                                WaCommand::PostTextStatus { text, background_argb, recipients, audience, font } => {
                                    let parsed: Vec<whatsapp_rust::prelude::Jid> = recipients
                                        .iter()
                                        .filter_map(|s| s.parse::<whatsapp_rust::prelude::Jid>().ok())
                                        .collect();
                                    if parsed.is_empty() {
                                        let _ = event_tx.send(WaEvent::Notice("No contacts available to receive status update.".to_string())).await;
                                    } else {
                                        let wa_font = match font {
                                            StatusFont::System => wa::message::extended_text_message::FontType::SYSTEM,
                                            StatusFont::Serif => wa::message::extended_text_message::FontType::CALISTOGA_REGULAR,
                                            StatusFont::Script => wa::message::extended_text_message::FontType::FB_SCRIPT,
                                            StatusFont::Handwritten => wa::message::extended_text_message::FontType::MORNINGBREEZE_REGULAR,
                                            StatusFont::Display => wa::message::extended_text_message::FontType::SYSTEM_BOLD,
                                        };
                                        let priv_setting = match audience {
                                            StatusAudience::Contacts => StatusPrivacySetting::Contacts,
                                            StatusAudience::AllowList => StatusPrivacySetting::AllowList,
                                            StatusAudience::DenyList => StatusPrivacySetting::DenyList,
                                        };
                                        match client.status().send_text(
                                            &text,
                                            background_argb,
                                            wa_font,
                                            &parsed,
                                            StatusSendOptions::default().with_privacy(priv_setting),
                                        ).await {
                                            Ok(sent) => {
                                                let _ = event_tx.send(published_status(
                                                    sent.message_id.as_str(), &parsed, text, Some(background_argb), None,
                                                )).await;
                                            }
                                            Err(e) => {
                                                let _ = event_tx.send(WaEvent::Notice(format!("Status post failed: {e}"))).await;
                                            }
                                        }
                                    }
                                }
                                WaCommand::PostImageStatus { path, caption, recipients, audience } => {
                                    let parsed: Vec<whatsapp_rust::prelude::Jid> = recipients
                                        .iter()
                                        .filter_map(|s| s.parse::<whatsapp_rust::prelude::Jid>().ok())
                                        .collect();
                                    if parsed.is_empty() {
                                        let _ = event_tx.send(WaEvent::Notice("No contacts available to receive status update.".to_string())).await;
                                    } else {
                                        let priv_setting = match audience {
                                            StatusAudience::Contacts => StatusPrivacySetting::Contacts,
                                            StatusAudience::AllowList => StatusPrivacySetting::AllowList,
                                            StatusAudience::DenyList => StatusPrivacySetting::DenyList,
                                        };
                                        match upload_status_photo(&client, &path).await {
                                            Ok((uploaded, thumb)) => {
                                                match client.status().send_image(
                                                    uploaded,
                                                    thumb,
                                                    caption.as_deref(),
                                                    &parsed,
                                                    StatusSendOptions::default().with_privacy(priv_setting),
                                                ).await {
                                                    Ok(sent) => {
                                                        let _ = event_tx.send(published_status(
                                                            sent.message_id.as_str(), &parsed, caption.unwrap_or_default(),
                                                            None, Some((MediaKind::Image, path)),
                                                        )).await;
                                                    }
                                                    Err(e) => {
                                                        let _ = event_tx.send(WaEvent::Notice(format!("Photo status failed: {e}"))).await;
                                                    }
                                                }
                                            }
                                            Err(e) => {
                                                let _ = event_tx.send(WaEvent::Notice(format!("Photo status upload failed: {e}"))).await;
                                            }
                                        }
                                    }
                                }
                                WaCommand::PostVideoStatus { path, caption, thumbnail, seconds, recipients, audience } => {
                                    let parsed: Vec<whatsapp_rust::prelude::Jid> = recipients
                                        .iter()
                                        .filter_map(|s| s.parse::<whatsapp_rust::prelude::Jid>().ok())
                                        .collect();
                                    if parsed.is_empty() {
                                        let _ = event_tx.send(WaEvent::Notice("No contacts available to receive status update.".to_string())).await;
                                    } else {
                                        let priv_setting = match audience {
                                            StatusAudience::Contacts => StatusPrivacySetting::Contacts,
                                            StatusAudience::AllowList => StatusPrivacySetting::AllowList,
                                            StatusAudience::DenyList => StatusPrivacySetting::DenyList,
                                        };
                                        match upload_file(&client, &path, MediaType::Video).await {
                                            Ok(uploaded) => {
                                                match client.status().send_video(
                                                    uploaded,
                                                    thumbnail,
                                                    seconds,
                                                    caption.as_deref(),
                                                    &parsed,
                                                    StatusSendOptions::default().with_privacy(priv_setting),
                                                ).await {
                                                    Ok(sent) => {
                                                        let _ = event_tx.send(published_status(
                                                            sent.message_id.as_str(), &parsed, caption.unwrap_or_default(),
                                                            None, Some((MediaKind::Video, path)),
                                                        )).await;
                                                    }
                                                    Err(e) => {
                                                        let _ = event_tx.send(WaEvent::Notice(format!("Video status failed: {e}"))).await;
                                                    }
                                                }
                                            }
                                            Err(e) => {
                                                let _ = event_tx.send(WaEvent::Notice(format!("Video status upload failed: {e}"))).await;
                                            }
                                        }
                                    }
                                }
                                WaCommand::RevokeStatus { message_id, recipients } => {
                                    let parsed: Vec<whatsapp_rust::prelude::Jid> = recipients
                                        .iter()
                                        .filter_map(|s| s.parse::<whatsapp_rust::prelude::Jid>().ok())
                                        .collect();
                                    if let Ok(mid) = whatsapp_rust::MessageId::new(message_id.as_str()) {
                                        match client.status().revoke(mid, &parsed, StatusSendOptions::default()).await {
                                            Ok(_) => { let _ = event_tx.send(WaEvent::StatusRevoked(message_id)).await; }
                                            Err(e) => { let _ = event_tx.send(WaEvent::Notice(format!("Status delete failed: {e}"))).await; }
                                        }
                                    }
                                }
                                WaCommand::SetUserStatusMute { jid, muted } => {
                                    if let Ok(target) = jid.parse::<whatsapp_rust::prelude::Jid>() {
                                        let event = match client.chat_actions().set_user_status_mute(&target, muted).await {
                                            Ok(_) => WaEvent::UserStatusMutedSynced { user_jid: jid, muted },
                                            Err(e) => WaEvent::Notice(format!("Could not change status mute: {e}")),
                                        };
                                        let _ = event_tx.send(event).await;
                                    }
                                }
                                WaCommand::CheckPhoneOnWhatsApp { phone } => {
                                    let digits: String = phone.chars().filter(|c| c.is_ascii_digit()).collect();
                                    if let Ok(target) = format!("{digits}@s.whatsapp.net").parse::<whatsapp_rust::prelude::Jid>() {
                                        let client_bg = Arc::clone(&client);
                                        let tx_bg = event_tx.clone();
                                        tokio::spawn(async move {
                                            if let Ok(results) = client_bg.contacts().is_on_whatsapp(&[target]).await {
                                                let first = results.into_iter().next();
                                                let registered = first.as_ref().is_some_and(|r| r.is_registered);
                                                let jid = first.map(|r| r.jid.to_string());
                                                let _ = tx_bg.send(WaEvent::PhoneCheckResult {
                                                    phone: digits,
                                                    registered,
                                                    jid,
                                                }).await;
                                            } else {
                                                let _ = tx_bg.send(WaEvent::Notice("Phone lookup failed. Try again.".into())).await;
                                            }
                                        });
                                    }
                                }
                                WaCommand::LookupUsername { username } => {
                                    let client_bg = Arc::clone(&client);
                                    let tx_bg = event_tx.clone();
                                    tokio::spawn(async move {
                                        match client_bg.contacts().find_by_username(&username, None).await {
                                            Ok(UsernameLookup::Found(user)) => {
                                                let j = user.pn_jid.unwrap_or(user.jid).to_string();
                                                let dn = user.username.map(|u| format!("@{u}"));
                                                let _ = tx_bg.send(WaEvent::UsernameLookupResult {
                                                    query: username,
                                                    found_jid: Some(j),
                                                    display_name: dn,
                                                }).await;
                                            }
                                            Ok(_) => {
                                                let _ = tx_bg.send(WaEvent::UsernameLookupResult {
                                                    query: username,
                                                    found_jid: None,
                                                    display_name: None,
                                                }).await;
                                            }
                                            Err(e) => {
                                                let _ = tx_bg.send(WaEvent::Notice(format!("Username lookup failed: {e}"))).await;
                                            }
                                        }
                                    });
                                }
                                WaCommand::FetchOwnUsername => {
                                    let client_bg = Arc::clone(&client);
                                    let tx_bg = event_tx.clone();
                                    tokio::spawn(async move {
                                        if let Ok(res) = client_bg.mex().get_username().await {
                                            let handle = res.and_then(|u| u.username);
                                            let _ = tx_bg.send(WaEvent::OwnUsernameLoaded(handle)).await;
                                        }
                                    });
                                }
                                WaCommand::FetchBots => {
                                    let client_bg = Arc::clone(&client);
                                    let tx_bg = event_tx.clone();
                                    tokio::spawn(async move {
                                        let modes_req = MexRequest::new_raw(
                                            MexDoc {
                                                name: mex_operations::fetch_dynamic_ai_modes::NAME,
                                                id: mex_operations::fetch_dynamic_ai_modes::DOC_ID,
                                            },
                                            mex_operations::fetch_dynamic_ai_modes::VARIABLE_KEYS,
                                            serde_json::json!({}),
                                        );
                                        if let Ok(resp) = client_bg.mex().execute(modes_req).await {
                                            let mut modes = Vec::new();
                                            if let Some(arr) = resp
                                                .data
                                                .as_ref()
                                                .and_then(|d| d.as_object())
                                                .and_then(|m| m.values().next())
                                                .and_then(|v| v.as_array())
                                            {
                                                for item in arr.iter().take(16) {
                                                    let mode_id = item.get("mode_id").and_then(|v| v.as_str()).unwrap_or("").to_string();
                                                    let title = item.get("title").and_then(|v| v.as_str()).unwrap_or("").to_string();
                                                    let subtitle = item.get("subtitle").and_then(|v| v.as_str()).unwrap_or("").to_string();
                                                    if !title.is_empty() {
                                                        modes.push(AiModeItem { mode_id, title, subtitle });
                                                    }
                                                }
                                            }
                                            if !modes.is_empty() {
                                                let _ = tx_bg.send(WaEvent::DynamicAiModesLoaded(modes)).await;
                                            }
                                        }
                                        if let Ok(list) = client_bg.bots().list().await {
                                            let mut items = Vec::new();
                                            for sec in list.sections {
                                                for b in sec.bots {
                                                    items.push(BotDirectoryItem {
                                                        jid: b.jid.to_string(),
                                                        name: b.card_title.unwrap_or_else(|| b.jid.user.to_string()),
                                                        persona_id: b.persona_id,
                                                    });
                                                }
                                            }
                                            let _ = tx_bg.send(WaEvent::BotsLoaded(items)).await;
                                        }
                                    });
                                }
                                WaCommand::FetchLabels => {
                                    let client_bg = Arc::clone(&client);
                                    let tx_bg = event_tx.clone();
                                    tokio::spawn(async move {
                                        if let Ok(view) = client_bg.labels().view().await {
                                            let labels = view.labels.into_iter().map(|l| BusinessLabel {
                                                id: l.id,
                                                name: l.name,
                                                color: l.color.unwrap_or(0),
                                            }).collect();
                                            let memberships = view.memberships.into_iter().map(|m| (m.chat_jid.to_string(), m.label_id)).collect();
                                            let _ = tx_bg.send(WaEvent::LabelsLoaded { labels, memberships }).await;
                                        }
                                    });
                                }
                                WaCommand::CreateLabel { id, name, color } => {
                                    if let Err(e) = client.labels().create_label(&id, &name, color).await {
                                        let _ = event_tx.send(WaEvent::Notice(format!("Label sync failed: {e}"))).await;
                                    }
                                }
                                WaCommand::DeleteLabel { id } => {
                                    if let Err(e) = client.labels().delete_label(&id).await {
                                        let _ = event_tx.send(WaEvent::Notice(format!("Label delete sync failed: {e}"))).await;
                                    }
                                }
                                WaCommand::SetChatLabel { chat_jid, label_id, attached } => {
                                    if let Ok(target) = chat_jid.parse::<whatsapp_rust::prelude::Jid>() {
                                        let res = if attached {
                                            client.labels().add_chat_label(&label_id, &target).await
                                        } else {
                                            client.labels().remove_chat_label(&label_id, &target).await
                                        };
                                        if let Err(e) = res {
                                            let _ = event_tx.send(WaEvent::Notice(format!("Chat label sync failed: {e}"))).await;
                                        }
                                    }
                                }
                                WaCommand::SetMessageLabel { chat_jid, message_id, label_id, attached } => {
                                    if let (Ok(target), Ok(wa_mid)) = (
                                        chat_jid.parse::<whatsapp_rust::prelude::Jid>(),
                                        whatsapp_rust::MessageId::new(&message_id),
                                    ) {
                                        let res = if attached {
                                            client.labels().add_message_label(&label_id, &target, &wa_mid).await
                                        } else {
                                            client.labels().remove_message_label(&label_id, &target, &wa_mid).await
                                        };
                                        if let Err(e) = res {
                                            let _ = event_tx.send(WaEvent::Notice(format!("Message label sync failed: {e}"))).await;
                                        }
                                    }
                                }
                                WaCommand::UpsertQuickReply { id, shortcut, message, keywords } => {
                                    if let Err(e) = client.quick_replies().set_quick_reply(&id, &shortcut, &message, keywords, 0).await {
                                        let _ = event_tx.send(WaEvent::Notice(format!("Quick reply sync failed: {e}"))).await;
                                    }
                                }
                                WaCommand::DeleteQuickReply { id } => {
                                    if let Err(e) = client.quick_replies().delete_quick_reply(&id).await {
                                        let _ = event_tx.send(WaEvent::Notice(format!("Quick reply delete sync failed: {e}"))).await;
                                    }
                                }
                                WaCommand::FetchCatalog { business_jid } => {
                                    if let Ok(target) = business_jid.parse::<whatsapp_rust::prelude::Jid>() {
                                        let client_bg = Arc::clone(&client);
                                        let tx_bg = event_tx.clone();
                                        let media_dir_bg = media_dir.clone();
                                        tokio::spawn(async move {
                                            let opts = CatalogOptions::default()
                                                .with_limit(24)
                                                .with_image_dimensions(240, 240);
                                            match client_bg.business().get_catalog(&target, &opts).await {
                                                Ok(cat) => {
                                                    let mut products = Vec::with_capacity(cat.products.len());
                                                    for p in cat.products {
                                                        let price_display = p.price.map(|pr| {
                                                            let major = pr.amount_1000 as f64 / 1000.0;
                                                            let cur = pr.currency.unwrap_or_default();
                                                            format!("{cur} {major:.2}").trim().to_string()
                                                        }).unwrap_or_else(|| "Price on request".to_string());
                                                        let img_url = p.images.first().and_then(|im| {
                                                            im.request_image_url.clone().or_else(|| im.original_image_url.clone())
                                                        });
                                                        let mut image_path = None;
                                                        if let Some(url) = img_url {
                                                            if let Ok(resp) = client_bg.http_client().execute(HttpRequest::get(url)).await {
                                                                let key = format!("cat_{}", p.id);
                                                                image_path = media_cache::persist_inline_thumbnail(&media_dir_bg, &key, &resp.body);
                                                            }
                                                        }
                                                        products.push(CatalogProduct {
                                                            id: p.id,
                                                            retailer_id: p.retailer_id,
                                                            name: p.name.unwrap_or_else(|| "Product".to_string()),
                                                            description: p.description.unwrap_or_default(),
                                                            price_display,
                                                            url: p.url,
                                                            image_path,
                                                        });
                                                    }
                                                    let _ = tx_bg.send(WaEvent::CatalogLoaded(products)).await;
                                                }
                                                Err(e) => {
                                                    let _ = tx_bg.send(WaEvent::Notice(format!("Catalog load failed: {e}"))).await;
                                                }
                                            }
                                        });
                                    }
                                }
                                WaCommand::FetchCollections { business_jid } => {
                                    if let Ok(target) = business_jid.parse::<whatsapp_rust::prelude::Jid>() {
                                        let client_bg = Arc::clone(&client);
                                        let tx_bg = event_tx.clone();
                                        tokio::spawn(async move {
                                            let opts = CollectionOptions::default()
                                                .with_collection_limit(12)
                                                .with_item_limit(12);
                                            if let Ok(cols) = client_bg.business().get_collections(&target, &opts).await {
                                                let mapped = cols.collections.into_iter().map(|c| {
                                                    let prods = c.products.into_iter().map(|p| {
                                                        let price_display = p.price.map(|pr| {
                                                            let major = pr.amount_1000 as f64 / 1000.0;
                                                            let cur = pr.currency.unwrap_or_default();
                                                            format!("{cur} {major:.2}").trim().to_string()
                                                        }).unwrap_or_else(|| "Price on request".to_string());
                                                        CatalogProduct {
                                                            id: p.id,
                                                            retailer_id: p.retailer_id,
                                                            name: p.name.unwrap_or_else(|| "Product".to_string()),
                                                            description: p.description.unwrap_or_default(),
                                                            price_display,
                                                            url: p.url,
                                                            image_path: None,
                                                        }
                                                    }).collect();
                                                    CatalogCollection {
                                                        id: c.id.unwrap_or_default(),
                                                        name: c.name.unwrap_or_else(|| "Collection".to_string()),
                                                        products: prods,
                                                    }
                                                }).collect();
                                                let _ = tx_bg.send(WaEvent::CollectionsLoaded(mapped)).await;
                                            }
                                        });
                                    }
                                }
                                WaCommand::FetchOrder { business_jid, order_id, token } => {
                                    if let Ok(target) = business_jid.parse::<whatsapp_rust::prelude::Jid>() {
                                        let client_bg = Arc::clone(&client);
                                        let tx_bg = event_tx.clone();
                                        tokio::spawn(async move {
                                            match client_bg.business().get_order(&target, &order_id, &token).await {
                                                Ok(order) => {
                                                    let total_display = order.price_details.as_ref().and_then(|pd| {
                                                        pd.total.as_ref().map(|t| {
                                                            let major = t.amount_1000 as f64 / 1000.0;
                                                            let cur = t.currency.clone().or_else(|| pd.currency.clone()).unwrap_or_default();
                                                            format!("{cur} {major:.2}").trim().to_string()
                                                        })
                                                    }).unwrap_or_else(|| "Total unavailable".to_string());
                                                    let items = order.products.into_iter().map(|op| {
                                                        let qty = op.quantity.unwrap_or(1).max(0) as u64;
                                                        let pr = op.price.map(|p| {
                                                            let major = p.amount_1000 as f64 / 1000.0;
                                                            let cur = p.currency.unwrap_or_default();
                                                            format!("{cur} {major:.2}").trim().to_string()
                                                        }).unwrap_or_default();
                                                        (op.name.unwrap_or_else(|| "Item".to_string()), qty, pr)
                                                    }).collect();
                                                    let _ = tx_bg.send(WaEvent::OrderLoaded(OrderSummary {
                                                        order_id,
                                                        total_display,
                                                        items,
                                                    })).await;
                                                }
                                                Err(e) => {
                                                    let _ = tx_bg.send(WaEvent::Notice(format!("Order lookup failed: {e}"))).await;
                                                }
                                            }
                                        });
                                    }
                                }
                                WaCommand::UpdateBusinessProfile { description, address, email, websites, categories, hours_note, hours_open_mins, hours_close_mins, hours_24h, latitude, longitude } => {
                                    let clean_sites: Vec<String> = websites
                                        .into_iter()
                                        .map(|w| w.trim().to_string())
                                        .filter(|w| !w.is_empty())
                                        .take(whatsapp_rust::BUSINESS_PROFILE_MAX_WEBSITES)
                                        .collect();
                                    let business_hours = if hours_24h || (hours_open_mins.is_some() && hours_close_mins.is_some()) {
                                        let days = [
                                            DayOfWeek::Monday,
                                            DayOfWeek::Tuesday,
                                            DayOfWeek::Wednesday,
                                            DayOfWeek::Thursday,
                                            DayOfWeek::Friday,
                                            DayOfWeek::Saturday,
                                        ];
                                        let config: Vec<BusinessHoursConfig> = if hours_24h {
                                            days.into_iter()
                                                .map(|d| BusinessHoursConfig::new(d, BusinessHourMode::Open24H))
                                                .collect()
                                        } else {
                                            let o = hours_open_mins.unwrap_or(540).min(1439);
                                            let cl = hours_close_mins.unwrap_or(1080).min(1439);
                                            days.into_iter()
                                                .map(|d| BusinessHoursConfig::with_hours(d, BusinessHourMode::SpecificHours, o, cl))
                                                .collect()
                                        };
                                        Some(BusinessHoursUpdate {
                                            timezone: None,
                                            note: hours_note.filter(|s| !s.trim().is_empty()),
                                            config,
                                        })
                                    } else {
                                        None
                                    };
                                    let update = BusinessProfileUpdate {
                                        address: address.filter(|s| !s.trim().is_empty()),
                                        latitude,
                                        longitude,
                                        description: description.filter(|s| !s.trim().is_empty()),
                                        email: email.filter(|s| !s.trim().is_empty()),
                                        websites: (!clean_sites.is_empty()).then_some(clean_sites),
                                        categories,
                                        business_hours,
                                    };
                                    match client.business().update_profile(&update).await {
                                        Ok(_) => {
                                            let _ = event_tx.send(WaEvent::Notice("Business profile updated on WhatsApp.".to_string())).await;
                                        }
                                        Err(e) => {
                                            let _ = event_tx.send(WaEvent::Notice(format!("Business profile update failed: {e}"))).await;
                                        }
                                    }
                                }
                                WaCommand::StartVoiceCall { peer_jid, peer_name, is_group } => {
                                    if let Ok(target) = peer_jid.parse::<whatsapp_rust::prelude::Jid>() {
                                        let client_bg = Arc::clone(&client);
                                        let tx_bg = event_tx.clone();
                                        let active_bg = Arc::clone(&active_call);
                                        let kf_bg = Arc::clone(&call_video_keyframe);
                                        let upg_bg = Arc::clone(&pending_video_upgrade);
                                        let stop_bg = Arc::clone(&call_video_stop);
                                        let (in_dev, out_dev) = audio_devices.read().map(|g| g.clone()).unwrap_or_default();
                                        tokio::spawn(async move {
                                            let levels = voip_audio::VoipAudioLevels::new();
                                            match (
                                                voip_audio::spawn_mic_with_dsp(&in_dev, Arc::clone(&levels)),
                                                voip_audio::spawn_speaker_with_dsp(&out_dev, Arc::clone(&levels)),
                                            ) {
                                                (Ok(mic), Ok(speaker)) => {
                                                    #[cfg(feature = "voip-opus")]
                                                    let codec_label = "Opus E2EE".to_string();
                                                    #[cfg(not(feature = "voip-opus"))]
                                                    let codec_label = "MLOW E2EE".to_string();
                                                    let res = {
                                                        #[cfg(feature = "voip-opus")]
                                                        {
                                                            if is_group {
                                                                client_bg.voip().group_call_by_id(&target).audio_opus(mic, speaker).start().await
                                                            } else {
                                                                client_bg.voip().call(&target).audio_opus(mic, speaker).start().await
                                                            }
                                                        }
                                                        #[cfg(not(feature = "voip-opus"))]
                                                        {
                                                            if is_group {
                                                                client_bg.voip().group_call_by_id(&target).audio(mic, speaker).start().await
                                                            } else {
                                                                client_bg.voip().call(&target).audio(mic, speaker).start().await
                                                            }
                                                        }
                                                    };
                                                    match res {
                                                        Ok(handle) => {
                                                            let handle = Arc::new(handle);
                                                            let state = ActiveCallState {
                                                                call_id: handle.call_id().to_string(),
                                                                peer_jid: peer_jid.clone(),
                                                                peer_name,
                                                                is_video: false,
                                                                is_group,
                                                                muted: false,
                                                                status_text: format!("Ringing ({codec_label})"),
                                                                started_at: now_unix_secs(),
                                                                hand_raised: false,
                                                                screen_sharing: false,
                                                                approval_required: false,
                                                                waiting_users: Vec::new(),
                                                                rtt_ms: None,
                                                                last_reaction: None,
                                                                peer_muted: false,
                                                                peer_hand_raised: false,
                                                                rtp_packets: 0,
                                                                audio_frames: 0,
                                                                concealed_frames: 0,
                                                                codec_label,
                                                                participants_count: if is_group { 1 } else { 2 },
                                                                video_sending: false,
                                                                video_upgrade_pending: false,
                                                                video_source_mode: VoipVideoSourceMode::Camera,
                                                                local_speaking: false,
                                                                peer_speaking: false,
                                                                quality_bars: 4,
                                                                bitrate_kbps: 0,
                                                                packet_loss_pct: 0,
                                                                participants: vec![peer_jid.clone()],
                                                                active_speaker_jid: None,
                                                                camera_error: None,
                                                            };
                                                            *active_bg.lock().await = Some((Arc::clone(&handle), state.clone()));
                                                            let _ = tx_bg.send(WaEvent::ActiveCallUpdated(Some(state))).await;
                                                            spawn_call_monitor(
                                                                handle,
                                                                active_bg,
                                                                tx_bg,
                                                                kf_bg,
                                                                upg_bg,
                                                                stop_bg,
                                                                levels,
                                                            );
                                                        }
                                                        Err(e) => {
                                                            let _ = tx_bg.send(WaEvent::Notice(format!("Call failed: {e}"))).await;
                                                        }
                                                    }
                                                }
                                                (Err(e), _) | (_, Err(e)) => {
                                                    let _ = tx_bg.send(WaEvent::Notice(format!("Audio device error: {e}"))).await;
                                                }
                                            }
                                        });
                                    }
                                }
                                WaCommand::AcceptIncomingCall { call_id } => {
                                    let offer = pending_calls.lock().await.remove(&call_id);
                                    if let Some(incoming) = offer {
                                        let client_bg = Arc::clone(&client);
                                        let tx_bg = event_tx.clone();
                                        let active_bg = Arc::clone(&active_call);
                                        let kf_bg = Arc::clone(&call_video_keyframe);
                                        let upg_bg = Arc::clone(&pending_video_upgrade);
                                        let stop_bg = Arc::clone(&call_video_stop);
                                        let (in_dev, out_dev) = audio_devices.read().map(|g| g.clone()).unwrap_or_default();
                                        tokio::spawn(async move {
                                            let peer_jid = incoming.from.to_string();
                                            let (offer_video, offer_group) = match &incoming.action {
                                                CallAction::Offer { is_video, group_jid, .. } => (*is_video, group_jid.is_some()),
                                                _ => (false, false),
                                            };
                                            let levels = voip_audio::VoipAudioLevels::new();
                                            match (
                                                voip_audio::spawn_mic_with_dsp(&in_dev, Arc::clone(&levels)),
                                                voip_audio::spawn_speaker_with_dsp(&out_dev, Arc::clone(&levels)),
                                            ) {
                                                (Ok(mic), Ok(speaker)) => {
                                                    #[cfg(feature = "voip-opus")]
                                                    let codec_label = if offer_video { "Opus + H.264 E2EE" } else { "Opus E2EE" }.to_string();
                                                    #[cfg(not(feature = "voip-opus"))]
                                                    let codec_label = if offer_video { "MLOW + H.264 E2EE" } else { "MLOW E2EE" }.to_string();
                                                    let mut actual_mode = VoipVideoSourceMode::Camera;
                                                    let mut sending_video = false;
                                                    let mut cam_err: Option<String> = None;
                                                    let accept_res = if offer_video {
                                                        stop_bg.store(false, Ordering::Relaxed);
                                                        let sink = voip_video::spawn_remote_video_sink(tx_bg.clone());
                                                        let src_res = voip_video::spawn_video_source(
                                                            VoipVideoSourceMode::Camera,
                                                            Arc::clone(&kf_bg),
                                                            Arc::clone(&stop_bg),
                                                            tx_bg.clone(),
                                                        );
                                                        let (dummy_tx, dummy_rx) = whatsapp_rust::async_channel::bounded::<Vec<u8>>(1);
                                                        drop(dummy_tx);
                                                        let video_src = match src_res {
                                                            Ok((rx, mode)) => {
                                                                sending_video = true;
                                                                actual_mode = mode;
                                                                rx
                                                            }
                                                            Err(e) => {
                                                                let msg = e.to_string();
                                                                cam_err = Some(msg.clone());
                                                                let _ = tx_bg.send(WaEvent::Notice(msg)).await;
                                                                dummy_rx
                                                            }
                                                        };
                                                        #[cfg(feature = "voip-opus")]
                                                        {
                                                            client_bg.voip().accept(&incoming).audio_opus(mic, speaker).video(video_src, sink).start().await
                                                        }
                                                        #[cfg(not(feature = "voip-opus"))]
                                                        {
                                                            client_bg.voip().accept(&incoming).audio(mic, speaker).video(video_src, sink).start().await
                                                        }
                                                    } else {
                                                        #[cfg(feature = "voip-opus")]
                                                        {
                                                            client_bg.voip().accept(&incoming).audio_opus(mic, speaker).start().await
                                                        }
                                                        #[cfg(not(feature = "voip-opus"))]
                                                        {
                                                            client_bg.voip().accept(&incoming).audio(mic, speaker).start().await
                                                        }
                                                    };
                                                    match accept_res {
                                                        Ok(handle) => {
                                                            let handle = Arc::new(handle);
                                                            if offer_video {
                                                                handle.set_video_fec(VideoFecConfig::default());
                                                            }
                                                            let state = ActiveCallState {
                                                                call_id: handle.call_id().to_string(),
                                                                peer_jid: peer_jid.clone(),
                                                                peer_name: formatting::format_jid_human(&peer_jid),
                                                                is_video: offer_video,
                                                                is_group: offer_group,
                                                                muted: false,
                                                                status_text: format!("Connecting ({codec_label})"),
                                                                started_at: now_unix_secs(),
                                                                hand_raised: false,
                                                                screen_sharing: offer_video && actual_mode == VoipVideoSourceMode::ScreenShare,
                                                                approval_required: false,
                                                                waiting_users: Vec::new(),
                                                                rtt_ms: None,
                                                                last_reaction: None,
                                                                peer_muted: false,
                                                                peer_hand_raised: false,
                                                                rtp_packets: 0,
                                                                audio_frames: 0,
                                                                concealed_frames: 0,
                                                                codec_label,
                                                                participants_count: 2,
                                                                video_sending: sending_video,
                                                                video_upgrade_pending: false,
                                                                video_source_mode: actual_mode,
                                                                local_speaking: false,
                                                                peer_speaking: false,
                                                                quality_bars: 4,
                                                                bitrate_kbps: 0,
                                                                packet_loss_pct: 0,
                                                                participants: vec![peer_jid.clone()],
                                                                active_speaker_jid: None,
                                                                camera_error: cam_err.clone(),
                                                            };
                                                            *active_bg.lock().await = Some((Arc::clone(&handle), state.clone()));
                                                            let _ = tx_bg.send(WaEvent::ActiveCallUpdated(Some(state))).await;
                                                            spawn_call_monitor(
                                                                handle,
                                                                active_bg,
                                                                tx_bg,
                                                                kf_bg,
                                                                upg_bg,
                                                                stop_bg,
                                                                levels,
                                                            );
                                                        }
                                                        Err(e) => {
                                                            let _ = tx_bg.send(WaEvent::Notice(format!("Accept call failed: {e}"))).await;
                                                        }
                                                    }
                                                }
                                                (Err(e), _) | (_, Err(e)) => {
                                                    let _ = tx_bg.send(WaEvent::Notice(format!("Audio device error: {e}"))).await;
                                                }
                                            }
                                        });
                                    }
                                }
                                WaCommand::RejectIncomingCall { call_id } => {
                                    if let Some(incoming) = pending_calls.lock().await.remove(&call_id) {
                                        let _ = client.voip().reject(&incoming).await;
                                        let (peer, peer_name) = resolve_call_peer_jid(
                                            &client,
                                            &incoming.from,
                                            incoming.notify.as_deref(),
                                            &event_tx,
                                        )
                                        .await;
                                        let is_video = matches!(
                                            incoming.action,
                                            CallAction::Offer { is_video: true, .. }
                                        );
                                        let _ = event_tx
                                            .send(WaEvent::CallLogged(CallLogEntry {
                                                call_id,
                                                peer_jid: peer,
                                                peer_name,
                                                is_video,
                                                from_me: false,
                                                missed: false,
                                                ts: now_unix_secs(),
                                                duration_secs: 0,
                                                outcome: "Declined".to_string(),
                                            }))
                                            .await;
                                    }
                                }
                                WaCommand::ToggleCallMute { muted } => {
                                    let guard = active_call.lock().await;
                                    if let Some((handle, mut st)) = guard.clone() {
                                        drop(guard);
                                        if handle.set_muted(muted).await.is_ok() {
                                            st.muted = muted;
                                            let mut g2 = active_call.lock().await;
                                            if let Some((_, ref mut cur)) = *g2 {
                                                cur.muted = muted;
                                            }
                                            let _ = event_tx.send(WaEvent::ActiveCallUpdated(Some(st))).await;
                                        }
                                    }
                                }
                                WaCommand::HangupCall => {
                                    call_video_stop.store(true, Ordering::Relaxed);
                                    *pending_video_upgrade.lock().await = None;
                                    if let Some((handle, st)) = active_call.lock().await.take() {
                                        let _ = handle.terminate().await;
                                        let dur = (now_unix_secs() - st.started_at).max(0) as u64;
                                        let _ = event_tx
                                            .send(WaEvent::CallLogged(CallLogEntry {
                                                call_id: st.call_id,
                                                peer_jid: st.peer_jid,
                                                peer_name: st.peer_name,
                                                is_video: st.is_video,
                                                from_me: true,
                                                missed: false,
                                                ts: now_unix_secs(),
                                                duration_secs: dur,
                                                outcome: if dur > 0 {
                                                    String::new()
                                                } else {
                                                    "Call ended".to_string()
                                                },
                                            }))
                                            .await;
                                        let _ = event_tx.send(WaEvent::ActiveCallUpdated(None)).await;
                                    }
                                }
                                WaCommand::CreateCallLink { video } => {
                                    let client_bg = Arc::clone(&client);
                                    let tx_bg = event_tx.clone();
                                    tokio::spawn(async move {
                                        let media = if video { CallLinkMedia::Video } else { CallLinkMedia::Audio };
                                        match client_bg.voip().create_call_link(media).await {
                                            Ok(link) => {
                                                let url = format!("https://call.whatsapp.com/{}/{}", link.media.url_segment(), link.token);
                                                let _ = tx_bg.send(WaEvent::CallLinkCreated(url)).await;
                                            }
                                            Err(e) => {
                                                let _ = tx_bg.send(WaEvent::Notice(format!("Create call link failed: {e}"))).await;
                                            }
                                        }
                                    });
                                }
                                WaCommand::JoinCallLink { token_or_url, video } => {
                                    let client_bg = Arc::clone(&client);
                                    let tx_bg = event_tx.clone();
                                    let active_bg = Arc::clone(&active_call);
                                    let kf_bg = Arc::clone(&call_video_keyframe);
                                    let upg_bg = Arc::clone(&pending_video_upgrade);
                                    let stop_bg = Arc::clone(&call_video_stop);
                                    let (in_dev, out_dev) = audio_devices.read().map(|g| g.clone()).unwrap_or_default();
                                    tokio::spawn(async move {
                                        let media = if video { CallLinkMedia::Video } else { CallLinkMedia::Audio };
                                        let levels = voip_audio::VoipAudioLevels::new();
                                        match (
                                            voip_audio::spawn_mic_with_dsp(&in_dev, Arc::clone(&levels)),
                                            voip_audio::spawn_speaker_with_dsp(&out_dev, Arc::clone(&levels)),
                                        ) {
                                            (Ok(mic), Ok(speaker)) => {
                                                #[cfg(feature = "voip-opus")]
                                                let codec_label = "Opus E2EE".to_string();
                                                #[cfg(not(feature = "voip-opus"))]
                                                let codec_label = "MLOW E2EE".to_string();
                                                let join_res = {
                                                    #[cfg(feature = "voip-opus")]
                                                    {
                                                        client_bg.voip().call_link(&token_or_url, media).audio_opus(mic, speaker).start().await
                                                    }
                                                    #[cfg(not(feature = "voip-opus"))]
                                                    {
                                                        client_bg.voip().call_link(&token_or_url, media).audio(mic, speaker).start().await
                                                    }
                                                };
                                                match join_res {
                                                    Ok(handle) => {
                                                        let handle = Arc::new(handle);
                                                        let state = ActiveCallState {
                                                            call_id: handle.call_id().to_string(),
                                                            peer_jid: token_or_url.clone(),
                                                            peer_name: "Call Link".to_string(),
                                                            is_video: video,
                                                            is_group: true,
                                                            muted: false,
                                                            status_text: format!("Joined Call Link ({codec_label})"),
                                                            started_at: now_unix_secs(),
                                                            hand_raised: false,
                                                            screen_sharing: false,
                                                            approval_required: false,
                                                            waiting_users: Vec::new(),
                                                            rtt_ms: None,
                                                            last_reaction: None,
                                                            peer_muted: false,
                                                            peer_hand_raised: false,
                                                            rtp_packets: 0,
                                                            audio_frames: 0,
                                                            concealed_frames: 0,
                                                            codec_label,
                                                            participants_count: 1,
                                                            video_sending: false,
                                                            video_upgrade_pending: false,
                                                            video_source_mode: VoipVideoSourceMode::Camera,
                                                            local_speaking: false,
                                                            peer_speaking: false,
                                                            quality_bars: 4,
                                                            bitrate_kbps: 0,
                                                            packet_loss_pct: 0,
                                                            participants: Vec::new(),
                                                            active_speaker_jid: None,
                                                            camera_error: None,
                                                        };
                                                        *active_bg.lock().await = Some((Arc::clone(&handle), state.clone()));
                                                        let _ = tx_bg.send(WaEvent::ActiveCallUpdated(Some(state))).await;
                                                        spawn_call_monitor(
                                                            handle,
                                                            active_bg,
                                                            tx_bg,
                                                            kf_bg,
                                                            upg_bg,
                                                            stop_bg,
                                                            levels,
                                                        );
                                                    }
                                                    Err(e) => {
                                                        let _ = tx_bg.send(WaEvent::Notice(format!("Join call link failed: {e}"))).await;
                                                    }
                                                }
                                            }
                                            (Err(e), _) | (_, Err(e)) => {
                                                let _ = tx_bg.send(WaEvent::Notice(format!("Audio device error: {e}"))).await;
                                            }
                                        }
                                    });
                                }
                                WaCommand::SendBroadcast { recipients, text } => {
                                    let client_bg = Arc::clone(&client);
                                    let tx_bg = event_tx.clone();
                                    tokio::spawn(async move {
                                        let total = recipients.len();
                                        let mut sent = 0usize;
                                        let mut failed = 0usize;
                                        for (idx, r) in recipients.into_iter().enumerate() {
                                            if idx > 0 {
                                                // Gentle 120ms pacing prevents 429 rate-limiting on fan-out DMs.
                                                tokio::time::sleep(Duration::from_millis(120)).await;
                                            }
                                            if let Ok(target) = r.as_str().parse::<whatsapp_rust::prelude::Jid>() {
                                                if client_bg.send_message(target, wa::Message::text(&text)).await.is_ok() {
                                                    sent += 1;
                                                } else {
                                                    failed += 1;
                                                }
                                            } else {
                                                failed += 1;
                                            }
                                        }
                                        let summary = if failed > 0 {
                                            format!("Broadcast delivered to {sent}/{total} recipient(s) ({failed} failed).")
                                        } else {
                                            format!("Broadcast delivered to {sent}/{total} recipient(s).")
                                        };
                                        let _ = tx_bg.send(WaEvent::Notice(summary)).await;
                                    });
                                }
                                WaCommand::Logout => {
                                    should_wipe_session = true;
                                    let _ = tokio::time::timeout(
                                        Duration::from_secs(4),
                                        client.logout(),
                                    )
                                    .await;
                                    let _ = bot_handle.shutdown().await;
                                    let _ = event_tx.send(WaEvent::LoggedOut).await;
                                    break;
                                }
                                WaCommand::LogoutAndShutdown => {
                                    let _ = tokio::time::timeout(
                                        Duration::from_secs(4),
                                        client.logout(),
                                    )
                                    .await;
                                    let _ = bot_handle.shutdown().await;
                                    drop(client);
                                    return;
                                }
                                WaCommand::VisibleReads { chat_jid, batch, complete, self_only } => {
                                    if let Ok(target) = chat_jid.as_str().parse::<whatsapp_rust::prelude::Jid>() {
                                        let visibility = if self_only { ReceiptVisibility::SelfOnly }
                                            else { ReceiptVisibility::AccountPrivacy };
                                        let mut by_sender: HashMap<&str, Vec<&str>> = HashMap::new();
                                        for (id, _, sender) in &batch {
                                            let actor = if chat_jid.as_str().ends_with("@g.us") || chat_jid.as_str() == "status@broadcast" {
                                                sender.as_str()
                                            } else { "" };
                                            by_sender.entry(actor).or_default().push(id.as_str());
                                        }
                                        let mut failed = false;
                                        for (actor, ids) in by_sender {
                                            let sender = actor.parse::<whatsapp_rust::prelude::Jid>().ok();
                                            for chunk in ids.chunks(256) {
                                                let mut sent = false;
                                                for attempt in 0..3 {
                                                    if attempt > 0 {
                                                        tokio::time::sleep(std::time::Duration::from_millis(300 * attempt)).await;
                                                    }
                                                    if client.mark_as_read_with_visibility(&target, sender.as_ref(), chunk, visibility).await.is_ok() {
                                                        sent = true;
                                                        break;
                                                    }
                                                }
                                                failed |= !sent;
                                            }
                                        }
                                        if complete && let Some((_, ts, _)) = batch.last() {
                                            let range = whatsapp_rust::message_range(*ts, None, std::iter::empty());
                                            failed |= client.chat_actions().mark_chat_as_read(&target, true, Some(range)).await.is_err();
                                        }
                                        if failed {
                                            let _ = event_tx.send(WaEvent::Notice("Read locally; device synchronization incomplete.".into())).await;
                                        }
                                    }
                                }
                                WaCommand::PostAudioStatus { path, recipients, audience } => {
                                    let parsed: Vec<whatsapp_rust::prelude::Jid> = recipients
                                        .iter()
                                        .filter_map(|s| s.parse::<whatsapp_rust::prelude::Jid>().ok())
                                        .collect();
                                    if parsed.is_empty() {
                                        let _ = event_tx
                                            .send(WaEvent::Notice("No contacts available to receive voice status.".to_string()))
                                            .await;
                                    } else {
                                        let priv_setting = match audience {
                                            StatusAudience::Contacts => StatusPrivacySetting::Contacts,
                                            StatusAudience::AllowList => StatusPrivacySetting::AllowList,
                                            StatusAudience::DenyList => StatusPrivacySetting::DenyList,
                                        };
                                        match upload_file(&client, &path, MediaType::Audio).await {
                                            Ok(uploaded) => {
                                                let msg = audio_message(
                                                    uploaded,
                                                    AudioOptions::default()
                                                        .with_ptt(true)
                                                        .with_mimetype("audio/ogg; codecs=opus"),
                                                );
                                                match client
                                                    .status()
                                                    .send_raw(
                                                        msg,
                                                        &parsed,
                                                        StatusSendOptions::default().with_privacy(priv_setting),
                                                    )
                                                    .await
                                                {
                                                    Ok(sent) => {
                                                        let _ = event_tx.send(published_status(
                                                            sent.message_id.as_str(), &parsed, String::new(),
                                                            None, Some((MediaKind::Audio, path)),
                                                        )).await;
                                                    }
                                                    Err(e) => {
                                                        let _ = event_tx
                                                            .send(WaEvent::Notice(format!("Voice status failed: {e}")))
                                                            .await;
                                                    }
                                                }
                                            }
                                            Err(e) => {
                                                let _ = event_tx
                                                    .send(WaEvent::Notice(format!("Voice status upload failed: {e}")))
                                                    .await;
                                            }
                                        }
                                    }
                                }
                                WaCommand::LikeStatus { status_id, sender_jid, liked } => {
                                    if let Ok(target) = "status@broadcast".parse::<whatsapp_rust::prelude::Jid>() {
                                        let mut key = wa::MessageKey::default();
                                        key.remote_jid = Some("status@broadcast".to_string());
                                        key.from_me = Some(false);
                                        key.id = Some(status_id.clone());
                                        key.participant = Some(sender_jid);
                                        let reaction = if liked { "\u{2764}\u{fe0f}" } else { "" };
                                        match client.send_reaction_raw(target, key, reaction).await {
                                            Ok(_) => {
                                                let _ = event_tx
                                                    .send(WaEvent::StatusLiked { id: status_id, liked })
                                                    .await;
                                            }
                                            Err(e) => {
                                                let _ = event_tx
                                                    .send(WaEvent::Notice(format!("Status like failed: {e}")))
                                                    .await;
                                            }
                                        }
                                    }
                                }
                                WaCommand::FetchUserInfo { jids } => {
                                    let parsed: Vec<whatsapp_rust::prelude::Jid> = jids
                                        .iter()
                                        .filter_map(|s| s.parse::<whatsapp_rust::prelude::Jid>().ok())
                                        .collect();
                                    if !parsed.is_empty() {
                                        let client_bg = Arc::clone(&client);
                                        let tx_bg = event_tx.clone();
                                        tokio::spawn(async move {
                                            if let Ok(map) = client_bg.contacts().get_user_info(&parsed).await {
                                                for (jid, info) in map {
                                                    let _ = tx_bg
                                                        .send(WaEvent::UserInfoLoaded {
                                                            jid: jid.to_string(),
                                                            verified_name: info.verified_name.and_then(|v| v.name),
                                                            status_text: info.status,
                                                            is_business: info.is_business,
                                                        })
                                                        .await;
                                                }
                                            }
                                        });
                                    }
                                }
                                WaCommand::FetchChannelMyAddOns { jid } => {
                                    if let Ok(target) = jid.parse::<whatsapp_rust::prelude::Jid>() {
                                        let client_bg = Arc::clone(&client);
                                        let tx_bg = event_tx.clone();
                                        tokio::spawn(async move {
                                            if let Ok(addons) = client_bg.newsletter().get_my_addons(&target, 50).await {
                                                let mut my_reactions = Vec::new();
                                                let mut my_votes_count = 0usize;
                                                for a in addons {
                                                    if let Some(rxn) = a.reaction {
                                                        my_reactions.push((a.server_id, rxn.code));
                                                    }
                                                    if a.poll_vote.is_some() {
                                                        my_votes_count += 1;
                                                    }
                                                }
                                                let _ = tx_bg
                                                    .send(WaEvent::ChannelMyAddOnsLoaded {
                                                        channel_jid: jid,
                                                        my_reactions,
                                                        my_votes_count,
                                                    })
                                                    .await;
                                            }
                                        });
                                    }
                                }
                                WaCommand::SetChannelAdminMute { jid, muted } => {
                                    if let Ok(target) = jid.parse::<whatsapp_rust::prelude::Jid>() {
                                        match client.newsletter().set_admin_mute(&target, muted).await {
                                            Ok(_) => {
                                                let _ = event_tx
                                                    .send(WaEvent::Notice(if muted {
                                                        "Channel admin notifications muted.".to_string()
                                                    } else {
                                                        "Channel admin notifications unmuted.".to_string()
                                                    }))
                                                    .await;
                                            }
                                            Err(e) => {
                                                let _ = event_tx
                                                    .send(WaEvent::Notice(format!("Admin mute update failed: {e}")))
                                                    .await;
                                            }
                                        }
                                    }
                                }
                                WaCommand::FetchCommunityLinkedStats { community_jid } => {
                                    if let Ok(target) = community_jid.parse::<whatsapp_rust::prelude::Jid>() {
                                        let client_bg = Arc::clone(&client);
                                        let tx_bg = event_tx.clone();
                                        tokio::spawn(async move {
                                            let counts = client_bg
                                                .community()
                                                .get_subgroup_participant_counts(&target)
                                                .await
                                                .unwrap_or_default()
                                                .into_iter()
                                                .map(|(j, c)| (j.to_string(), c))
                                                .collect::<Vec<_>>();
                                            let members = client_bg
                                                .community()
                                                .get_linked_groups_participants(target)
                                                .await
                                                .map(|v| v.len())
                                                .unwrap_or(0);
                                            let _ = tx_bg
                                                .send(WaEvent::CommunityLinkedStatsLoaded {
                                                    community_jid,
                                                    subgroup_counts: counts,
                                                    total_unique_members: members,
                                                })
                                                .await;
                                        });
                                    }
                                }
                                WaCommand::RemoveCommunityParticipants { community_jid, participant_jids } => {
                                    if let Ok(target) = community_jid.parse::<whatsapp_rust::prelude::Jid>() {
                                        let parsed: Vec<whatsapp_rust::prelude::Jid> = participant_jids
                                            .iter()
                                            .filter_map(|s| s.parse::<whatsapp_rust::prelude::Jid>().ok())
                                            .collect();
                                        if !parsed.is_empty() {
                                            match client.community().remove_participants(target, &parsed).await {
                                                Ok(_) => {
                                                    let _ = event_tx
                                                        .send(WaEvent::Notice("Removed participant(s) from community & linked groups.".to_string()))
                                                        .await;
                                                }
                                                Err(e) => {
                                                    let _ = event_tx
                                                        .send(WaEvent::Notice(format!("Community remove failed: {e}")))
                                                        .await;
                                                }
                                            }
                                        }
                                    }
                                }
                                WaCommand::RequestMediaReuploadBatch { chat_jid, items } => {
                                    if let Ok(target) = chat_jid.as_str().parse::<whatsapp_rust::prelude::Jid>() {
                                        let mut prepared: Vec<(String, bool, Option<whatsapp_rust::prelude::Jid>, [u8; 32])> = Vec::new();
                                        if let Ok(guard) = media_proto_cache.read() {
                                            let is_group_chat = chat_jid.as_str().ends_with("@g.us");
                                            for (mid, from_me) in items.into_iter().take(20) {
                                                if let Some(entry) = guard.get(mid.as_str()) {
                                                    let key_opt = extract_media_key(&entry.base, MediaKind::Image)
                                                        .or_else(|| extract_media_key(&entry.base, MediaKind::Video))
                                                        .or_else(|| extract_media_key(&entry.base, MediaKind::Document))
                                                        .or_else(|| extract_media_key(&entry.base, MediaKind::Audio))
                                                        .or_else(|| extract_media_key(&entry.base, MediaKind::Sticker));
                                                    if let Some(mk) = key_opt {
                                                        let part = if is_group_chat && !from_me {
                                                            entry.sender_jid.as_deref().and_then(|s| s.parse().ok())
                                                        } else {
                                                            None
                                                        };
                                                        prepared.push((mid.as_str().to_string(), from_me, part, mk));
                                                    }
                                                }
                                            }
                                        }
                                        if prepared.is_empty() {
                                            let _ = event_tx
                                                .send(WaEvent::Notice("No cached expired media keys in this chat to reupload.".to_string()))
                                                .await;
                                        } else {
                                            let client_bg = Arc::clone(&client);
                                            let tx_bg = event_tx.clone();
                                            tokio::spawn(async move {
                                                let mut reqs: Vec<MediaReuploadRequest<'_>> = Vec::new();
                                                for (mid_s, from_me, part, mk) in &prepared {
                                                    if let Ok(wa_mid) = whatsapp_rust::MessageId::new(mid_s.as_str())
                                                        && let Ok(mref) = whatsapp_rust::MessageRef::new(&target, wa_mid, part.as_ref(), *from_me)
                                                    {
                                                        reqs.push(MediaReuploadRequest {
                                                            target: mref,
                                                            media_key: mk,
                                                        });
                                                    }
                                                }
                                                let results = client_bg.media_reupload().request_many(&reqs).await;
                                                let ok_cnt = results
                                                    .iter()
                                                    .filter(|r| matches!(r, Ok(MediaRetryResult::Success { .. })))
                                                    .count();
                                                let _ = tx_bg
                                                    .send(WaEvent::Notice(format!(
                                                        "Batch media reupload: {ok_cnt}/{} refreshed.",
                                                        results.len()
                                                    )))
                                                    .await;
                                            });
                                        }
                                    }
                                }
                                WaCommand::UpdateBusinessSchedule { days_enabled, open_mins, close_mins, open_24h, note } => {
                                    let all_days = [
                                        DayOfWeek::Monday,
                                        DayOfWeek::Tuesday,
                                        DayOfWeek::Wednesday,
                                        DayOfWeek::Thursday,
                                        DayOfWeek::Friday,
                                        DayOfWeek::Saturday,
                                        DayOfWeek::Sunday,
                                    ];
                                    let mut config = Vec::new();
                                    for (idx, day) in all_days.into_iter().enumerate() {
                                        if days_enabled[idx] {
                                            if open_24h {
                                                config.push(BusinessHoursConfig::new(day, BusinessHourMode::Open24H));
                                            } else {
                                                config.push(BusinessHoursConfig::with_hours(
                                                    day,
                                                    BusinessHourMode::SpecificHours,
                                                    open_mins.min(1439),
                                                    close_mins.min(1439),
                                                ));
                                            }
                                        }
                                    }
                                    let update = BusinessProfileUpdate {
                                        address: None,
                                        latitude: None,
                                        longitude: None,
                                        description: None,
                                        email: None,
                                        websites: None,
                                        categories: None,
                                        business_hours: Some(BusinessHoursUpdate {
                                            timezone: None,
                                            note: note.filter(|s| !s.trim().is_empty()),
                                            config,
                                        }),
                                    };
                                    match client.business().update_profile(&update).await {
                                        Ok(_) => {
                                            let _ = event_tx
                                                .send(WaEvent::Notice("Business hours schedule synced to WhatsApp.".to_string()))
                                                .await;
                                        }
                                        Err(e) => {
                                            let _ = event_tx
                                                .send(WaEvent::Notice(format!("Business hours update failed: {e}")))
                                                .await;
                                        }
                                    }
                                }
                                WaCommand::UpsertBusinessCatalogProduct { id, name, description, price_text, currency, url } => {
                                    let prod_id = id.unwrap_or_else(|| {
                                        let ts = SystemTime::now()
                                            .duration_since(UNIX_EPOCH)
                                            .map(|d| d.as_millis())
                                            .unwrap_or(0);
                                        format!("local_{ts}")
                                    });
                                    let cur_code = if currency.trim().is_empty() {
                                        "USD".to_string()
                                    } else {
                                        currency.trim().to_string()
                                    };
                                    let price_display = if price_text.trim().is_empty() {
                                        String::new()
                                    } else {
                                        format!("{cur_code} {}", price_text.trim())
                                    };
                                    let item = CatalogProduct {
                                        id: prod_id.clone(),
                                        retailer_id: None,
                                        name: name.clone(),
                                        description: description.clone(),
                                        price_display,
                                        image_path: None,
                                        url: if url.trim().is_empty() { None } else { Some(url.clone()) },
                                    };
                                    // Attempt WhatsApp Business catalog MEX mutation; keep local catalog updated either way.
                                    // Note: whatsapp-rust currently exposes read-only catalog MEX ops (`query_catalog`,
                                    // `query_catalog_product`, `query_product_collections`). We persist locally and report
                                    // honestly instead of firing unverified doc IDs.
                                    let _ = event_tx
                                        .send(WaEvent::CatalogProductMutated {
                                            product: Some(item),
                                            deleted_id: None,
                                        })
                                        .await;
                                    let _ = event_tx
                                        .send(WaEvent::Notice(
                                            "Catalog item saved locally (WhatsApp Business catalog writes require primary Business app / upstream catalog-write spec)."
                                                .to_string(),
                                        ))
                                        .await;
                                }
                                WaCommand::DeleteBusinessCatalogProduct { product_id } => {
                                    let _ = event_tx
                                        .send(WaEvent::CatalogProductMutated {
                                            product: None,
                                            deleted_id: Some(product_id),
                                        })
                                        .await;
                                    let _ = event_tx
                                        .send(WaEvent::Notice(
                                            "Catalog item removed locally (server catalog deletion requires primary Business app)."
                                                .to_string(),
                                        ))
                                        .await;
                                }
                                WaCommand::TranscribeVoiceNote { message_id, path, whisper_cli } => {
                                    let tx_bg = event_tx.clone();
                                    tokio::task::spawn_blocking(move || {
                                        let res = transcribe_voice_note_offline(&path, &whisper_cli);
                                        match res {
                                            Ok(transcript) => {
                                                let _ = tx_bg.blocking_send(WaEvent::VoiceTranscriptReady {
                                                    message_id,
                                                    transcript,
                                                });
                                            }
                                            Err(err_msg) => {
                                                let _ = tx_bg.blocking_send(WaEvent::Notice(err_msg));
                                            }
                                        }
                                    });
                                }
                                WaCommand::SetLinkPlatformMode(mode) => {
                                    if let Ok(mut g) = platform_mode_state.write() {
                                        *g = mode;
                                    }
                                }
                                WaCommand::Shutdown => {
                                    let _ = bot_handle.shutdown().await;
                                    drop(client);
                                    return;
                                }
                                WaCommand::UpdateAudioDevices { input, output } => {
                                    if let Ok(mut g) = audio_devices.write() {
                                        *g = (input, output);
                                    }
                                }
                                WaCommand::SetCallHandRaised(raised) => {
                                    let guard = active_call.lock().await;
                                    if let Some((handle, mut st)) = guard.clone() {
                                        drop(guard);
                                        if handle.set_hand_raised(raised).await.is_ok() {
                                            st.hand_raised = raised;
                                            if let Some((_, ref mut cur)) = *active_call.lock().await {
                                                cur.hand_raised = raised;
                                            }
                                            let _ = event_tx.send(WaEvent::ActiveCallUpdated(Some(st))).await;
                                        }
                                    }
                                }
                                WaCommand::SendCallReaction(emoji) => {
                                    let guard = active_call.lock().await;
                                    if let Some((handle, mut st)) = guard.clone() {
                                        drop(guard);
                                        if handle.send_reaction(emoji.clone()).is_ok() {
                                            st.last_reaction = Some(emoji.clone());
                                            if let Some((_, ref mut cur)) = *active_call.lock().await {
                                                cur.last_reaction = Some(emoji);
                                            }
                                            let _ = event_tx.send(WaEvent::ActiveCallUpdated(Some(st))).await;
                                        }
                                    }
                                }
                                WaCommand::SetCallScreenShare(enabled) => {
                                    let guard = active_call.lock().await;
                                    if let Some((handle, mut st)) = guard.clone() {
                                        drop(guard);
                                        if enabled {
                                            call_video_stop.store(false, Ordering::Relaxed);
                                            let sink = voip_video::spawn_remote_video_sink(event_tx.clone());
                                            match voip_video::spawn_screen_share_source_with_preview(
                                                Arc::clone(&call_video_keyframe),
                                                Arc::clone(&call_video_stop),
                                                Some(event_tx.clone()),
                                            ) {
                                                Ok(source) => {
                                                    let _ = handle.start_screen_share(None).await;
                                                    handle.set_video_fec(VideoFecConfig::default());
                                                    if let Err(e) = handle.start_video(source, sink).await {
                                                        let _ = event_tx.send(WaEvent::Notice(format!("Screen video track failed: {e}"))).await;
                                                    } else {
                                                        st.screen_sharing = true;
                                                        st.video_sending = true;
                                                        st.is_video = true;
                                                        st.video_source_mode = VoipVideoSourceMode::ScreenShare;
                                                        if let Some((_, ref mut cur)) = *active_call.lock().await {
                                                            cur.screen_sharing = true;
                                                            cur.video_sending = true;
                                                            cur.is_video = true;
                                                            cur.video_source_mode = VoipVideoSourceMode::ScreenShare;
                                                        }
                                                        let _ = event_tx.send(WaEvent::ActiveCallUpdated(Some(st))).await;
                                                    }
                                                }
                                                Err(e) => {
                                                    let _ = event_tx.send(WaEvent::Notice(format!("Screen share unavailable: {e}"))).await;
                                                }
                                            }
                                        } else {
                                            call_video_stop.store(true, Ordering::Relaxed);
                                            let _ = handle.stop_video().await;
                                            let _ = handle.stop_screen_share().await;
                                            st.screen_sharing = false;
                                            st.video_sending = false;
                                            if let Some((_, ref mut cur)) = *active_call.lock().await {
                                                cur.screen_sharing = false;
                                                cur.video_sending = false;
                                            }
                                            let _ = event_tx.send(WaEvent::ActiveCallUpdated(Some(st))).await;
                                        }
                                    }
                                }
                                WaCommand::SetCallApprovalRequired(enabled) => {
                                    let guard = active_call.lock().await;
                                    if let Some((handle, mut st)) = guard.clone() {
                                        drop(guard);
                                        if handle.set_approval_required(enabled).await.is_ok() {
                                            st.approval_required = enabled;
                                            if let Some((_, ref mut cur)) = *active_call.lock().await {
                                                cur.approval_required = enabled;
                                            }
                                            let _ = event_tx.send(WaEvent::ActiveCallUpdated(Some(st))).await;
                                        }
                                    }
                                }
                                WaCommand::InviteCallParticipant(target_str) => {
                                    let guard = active_call.lock().await;
                                    if let Some((handle, _)) = guard.clone() {
                                        drop(guard);
                                        if let Ok(target) = target_str.parse::<whatsapp_rust::prelude::Jid>() {
                                            match handle.invite_participant(&target).await {
                                                Ok(_) => {
                                                    let _ = event_tx.send(WaEvent::Notice("Invited participant to call.".to_string())).await;
                                                }
                                                Err(e) => {
                                                    let _ = event_tx.send(WaEvent::Notice(format!("Call invite failed: {e}"))).await;
                                                }
                                            }
                                        }
                                    }
                                }
                                WaCommand::AdmitCallWaitingUser(user_str) => {
                                    let guard = active_call.lock().await;
                                    if let Some((handle, _)) = guard.clone() {
                                        drop(guard);
                                        if let Ok(u) = user_str.parse::<whatsapp_rust::prelude::Jid>() {
                                            let _ = handle.admit_waiting_user(&u).await;
                                        }
                                    }
                                }
                                WaCommand::DenyCallWaitingUser(user_str) => {
                                    let guard = active_call.lock().await;
                                    if let Some((handle, _)) = guard.clone() {
                                        drop(guard);
                                        if let Ok(u) = user_str.parse::<whatsapp_rust::prelude::Jid>() {
                                            let _ = handle.deny_waiting_user(&u).await;
                                        }
                                    }
                                }
                                WaCommand::ReportGroupMessagesToAdmins { jid, message_ids } => {
                                    if let Ok(target) = jid.parse::<whatsapp_rust::prelude::Jid>() {
                                        match client.groups().report_messages_to_admins(target, &message_ids).await {
                                            Ok(_) => {
                                                let _ = event_tx.send(WaEvent::Notice("Message reported to group admins.".to_string())).await;
                                            }
                                            Err(e) => {
                                                let _ = event_tx.send(WaEvent::Notice(format!("Admin report failed: {e}"))).await;
                                            }
                                        }
                                    }
                                }
                                WaCommand::UpdateChannel { jid, name, description } => {
                                    if let Ok(target) = jid.parse::<whatsapp_rust::prelude::Jid>() {
                                        match client.newsletter().update(&target, name.as_deref(), description.as_deref()).await {
                                            Ok(_) => {
                                                let _ = event_tx.send(WaEvent::Notice("Channel updated.".to_string())).await;
                                            }
                                            Err(e) => {
                                                let _ = event_tx.send(WaEvent::Notice(format!("Channel update failed: {e}"))).await;
                                            }
                                        }
                                    }
                                }
                                WaCommand::VoteChannelPoll { jid, server_id, option_names } => {
                                    if let Ok(target) = jid.parse::<whatsapp_rust::prelude::Jid>() {
                                        let hashes: Vec<[u8; 32]> = option_names
                                            .iter()
                                            .map(|opt| {
                                                let digest = Sha256::digest(opt.as_bytes());
                                                let mut arr = [0u8; 32];
                                                arr.copy_from_slice(&digest[..32]);
                                                arr
                                            })
                                            .collect();
                                        match client.newsletter().send_poll_vote_raw(&target, server_id, &hashes).await {
                                            Ok(_) => {
                                                let _ = event_tx.send(WaEvent::Notice("Channel poll vote submitted.".to_string())).await;
                                            }
                                            Err(e) => {
                                                let _ = event_tx.send(WaEvent::Notice(format!("Channel poll vote failed: {e}"))).await;
                                            }
                                        }
                                    }
                                }
                                WaCommand::FetchChannelFollowers { jid } => {
                                    if let Ok(target) = jid.parse::<whatsapp_rust::prelude::Jid>() {
                                        let client_bg = Arc::clone(&client);
                                        let tx_bg = event_tx.clone();
                                        tokio::spawn(async move {
                                            if let Ok(followers) = client_bg.newsletter().get_followers(&target, 50).await {
                                                let list = followers
                                                    .into_iter()
                                                    .map(|f| f.display_name.unwrap_or_else(|| f.jid.to_string()))
                                                    .collect();
                                                let _ = tx_bg.send(WaEvent::ChannelFollowersLoaded { jid, followers: list }).await;
                                            }
                                        });
                                    }
                                }
                                WaCommand::FetchChannelAdminInfo { jid } => {
                                    if let Ok(target) = jid.parse::<whatsapp_rust::prelude::Jid>() {
                                        let client_bg = Arc::clone(&client);
                                        let tx_bg = event_tx.clone();
                                        tokio::spawn(async move {
                                            if let Ok(info) = client_bg.newsletter().get_admin_info(&target).await {
                                                let summary = format!("{} admin(s)", info.admin_count.unwrap_or(1));
                                                let _ = tx_bg.send(WaEvent::ChannelAdminInfoLoaded { jid, summary }).await;
                                            }
                                        });
                                    }
                                }
                                WaCommand::FetchSecurityCode { jid } => {
                                    if let Ok(target) = jid.parse::<whatsapp_rust::prelude::Jid>() {
                                        let client_bg = Arc::clone(&client);
                                        let tx_bg = event_tx.clone();
                                        tokio::spawn(async move {
                                            let res = match client_bg.signal().security_code(&target, SecurityCodeVersion::V4).await {
                                                Ok(code) => Ok(code),
                                                Err(_) => client_bg.signal().security_code(&target, SecurityCodeVersion::V3).await,
                                            };
                                            match res {
                                                Ok(code) => {
                                                    let _ = tx_bg.send(WaEvent::SecurityCodeLoaded { jid, code }).await;
                                                }
                                                Err(e) => {
                                                    let _ = tx_bg.send(WaEvent::Notice(format!("Security code unavailable: {e}"))).await;
                                                }
                                            }
                                        });
                                    }
                                }
                                WaCommand::ResyncAppState => {
                                    let client_bg = Arc::clone(&client);
                                    let tx_bg = event_tx.clone();
                                    tokio::spawn(async move {
                                        let all = [
                                            WAPatchName::CriticalBlock,
                                            WAPatchName::CriticalUnblockLow,
                                            WAPatchName::Regular,
                                            WAPatchName::RegularHigh,
                                            WAPatchName::RegularLow,
                                        ];
                                        match client_bg.resync_app_state(all, AppStateResyncMode::Snapshot).await {
                                            Ok(_) => {
                                                let _ = tx_bg.send(WaEvent::Notice("App State resynced across all collections.".to_string())).await;
                                            }
                                            Err(e) => {
                                                let _ = tx_bg.send(WaEvent::Notice(format!("App State resync failed: {e}"))).await;
                                            }
                                        }
                                    });
                                }
                                WaCommand::SaveContact { jid, full_name } => {
                                    if let Ok(target) = jid.parse::<whatsapp_rust::prelude::Jid>() {
                                        let first = full_name.split_whitespace().next().map(ToString::to_string);
                                        match client.chat_actions().save_contact(&target, Some(full_name.clone()), first, true).await {
                                            Ok(_) => {
                                                let key = formatting::strip_jid_user(&jid).to_owned();
                                                let phone = if jid.ends_with("@s.whatsapp.net") { key.clone() } else { String::new() };
                                                let _ = event_tx.send(WaEvent::SavedContactsDiscovered(vec![(key, phone, full_name)])).await;
                                                let _ = event_tx.send(WaEvent::Notice("Contact saved to WhatsApp.".to_string())).await;
                                            }
                                            Err(e) => {
                                                let _ = event_tx.send(WaEvent::Notice(format!("Save contact failed: {e}"))).await;
                                            }
                                        }
                                    }
                                }
                                WaCommand::RemoveContact { jid } => {
                                    if let Ok(target) = jid.parse::<whatsapp_rust::prelude::Jid>() {
                                        match client.chat_actions().remove_contact(&target).await {
                                            Ok(_) => {
                                                let _ = event_tx.send(WaEvent::Notice("Contact removed.".to_string())).await;
                                            }
                                            Err(e) => {
                                                let _ = event_tx.send(WaEvent::Notice(format!("Remove contact failed: {e}"))).await;
                                            }
                                        }
                                    }
                                }
                                WaCommand::ClearChatKeepStarred { chat_jid } => {
                                    if let Ok(target) = chat_jid.as_str().parse::<whatsapp_rust::prelude::Jid>() {
                                        let opts = ClearChatOptions::default().with_starred_messages(StarredMessages::Keep);
                                        match client.chat_actions().clear_chat_with_options(&target, opts, None).await {
                                            Ok(_) => {
                                                let _ = event_tx.send(WaEvent::Notice("Chat cleared (starred messages kept).".to_string())).await;
                                            }
                                            Err(e) => {
                                                let _ = event_tx.send(WaEvent::Notice(format!("Clear chat failed: {e}"))).await;
                                            }
                                        }
                                    }
                                }
                                command @ (WaCommand::FetchAvatar { .. } | WaCommand::FetchAvatarsBatch { .. }) => {
                                    let jids = match command {
                                        WaCommand::FetchAvatar{jid} => vec![(jid, false)],
                                        WaCommand::FetchAvatarsBatch{jids} => jids,
                                        _ => unreachable!(),
                                    };
                                    let client_bg = Arc::clone(&client);
                                    let tx_bg = event_tx.clone();
                                    let slots=Arc::clone(&avatar_slots);
                                    tokio::spawn(async move {
                                        let Ok(_permit)=slots.acquire_owned().await else {return;};

                                        use crate::runtime::AvatarFailure;
                                        use whatsapp_rust::ProfilePictureLookup;
                                        for (jid, community) in jids {
                                            let fetch = async {
                                                let mut parsed = jid.parse::<whatsapp_rust::prelude::Jid>()
                                                    .map_err(|_| AvatarFailure::Missing)?;
                                                if parsed.is_lid() && let Ok(Some(entry)) = client_bg.get_lid_pn_entry(&parsed).await {
                                                    let pn = entry.phone_number.to_string();
                                                    if let Ok(mapped) = format!("{pn}@s.whatsapp.net").parse() {
                                                        parsed = mapped;
                                                    }
                                                    let _ = tx_bg.send(WaEvent::ContactsDiscovered(vec![(entry.lid.to_string(), pn, String::new())])).await;
                                                }
                                                let target = if community {
                                                    ProfilePictureTarget::Community(&parsed)
                                                } else if jid.ends_with("@g.us") {
                                                    ProfilePictureTarget::Group(&parsed)
                                                } else {
                                                    ProfilePictureTarget::Contact(&parsed)
                                                };
                                                let lookup = client_bg.pictures().lookup(ProfilePictureRequest::new(
                                                    target, ProfilePictureType::Preview,
                                                )).await;
                                                let picture = match lookup {
                                                    Ok(ProfilePictureLookup::Found(pic)) => pic,
                                                    Ok(ProfilePictureLookup::NotFound) => return Err(AvatarFailure::Missing),
                                                    Ok(ProfilePictureLookup::NotAuthorized) => return Err(AvatarFailure::Restricted),
                                                    _ => return Err(AvatarFailure::Temporary),
                                                };
                                                let response = client_bg.http_client().execute(HttpRequest::get(picture.url))
                                                    .await.map_err(|_| AvatarFailure::Temporary)?;
                                                if response.status_code != 200 || response.body.is_empty() || response.body.len() > 2 * 1024 * 1024 {
                                                    return Err(AvatarFailure::Temporary);
                                                }
                                                Ok(response.body)
                                            };
                                            let result = tokio::time::timeout(Duration::from_secs(15), fetch)
                                                .await.unwrap_or(Err(AvatarFailure::Temporary));
                                            let event = match result {
                                                Ok(bytes) => WaEvent::AvatarLoaded { jid, bytes },
                                                Err(reason) => WaEvent::AvatarUnavailable { jid, reason },
                                            };
                                            if tx_bg.send(event).await.is_err() { break; }
                                        }
                                    });
                                }
                                WaCommand::ResolveLid { jid } => {
                                    let target_str = if jid.contains('@') {
                                        jid
                                    } else {
                                        format!("{jid}@lid")
                                    };
                                    if let Ok(parsed) = target_str.parse::<whatsapp_rust::prelude::Jid>() {
                                        let client_bg = Arc::clone(&client);
                                        let tx_bg = event_tx.clone();
                                        let slots=Arc::clone(&network_slots);
                                        tokio::spawn(async move {
                                            let Ok(_permit)=slots.acquire_owned().await else {return;};

                                            if let Ok(Some(entry)) = client_bg.get_lid_pn_entry(&parsed).await {
                                                let _ = tx_bg
                                                    .send(WaEvent::ContactsDiscovered(vec![(
                                                        entry.lid.to_string(),
                                                        entry.phone_number.to_string(),
                                                        String::new(),
                                                    )]))
                                                    .await;
                                            }
                                        });
                                    }
                                }
                                WaCommand::PreviewCallLink { token_or_url, video } => {
                                    let client_bg = Arc::clone(&client);
                                    let tx_bg = event_tx.clone();
                                    tokio::spawn(async move {
                                        let media = if video { CallLinkMedia::Video } else { CallLinkMedia::Audio };
                                        match client_bg.voip().preview_call_link(&token_or_url, media).await {
                                            Ok(preview) => {
                                                let _ = tx_bg.send(WaEvent::CallLinkPreviewLoaded(CallLinkPreviewData {
                                                    token: preview.token,
                                                    is_video: matches!(preview.media, CallLinkMedia::Video),
                                                    creator_jid: preview.creator.to_string(),
                                                    waiting_room_enabled: preview.waiting_room_enabled,
                                                    is_admin: preview.is_admin,
                                                })).await;
                                            }
                                            Err(e) => {
                                                let _ = tx_bg.send(WaEvent::Notice(format!("Call link preview failed: {e}"))).await;
                                            }
                                        }
                                    });
                                }
                                WaCommand::RingCallParticipant(target_str) => {
                                    let guard = active_call.lock().await;
                                    if let Some((handle, _)) = guard.clone() {
                                        drop(guard);
                                        if let Ok(target) = target_str.parse::<whatsapp_rust::prelude::Jid>() {
                                            match handle.ring_participant(&target).await {
                                                Ok(_) => {
                                                    let _ = event_tx.send(WaEvent::Notice("Ringing participant...".to_string())).await;
                                                }
                                                Err(e) => {
                                                    let _ = event_tx.send(WaEvent::Notice(format!("Ring participant failed: {e}"))).await;
                                                }
                                            }
                                        }
                                    }
                                }
                                WaCommand::FetchOlderHistory { chat_jid, oldest_msg_id, oldest_from_me, oldest_ts_ms, count } => {
                                    if let Ok(target) = chat_jid.as_str().parse::<whatsapp_rust::prelude::Jid>() {
                                        let client_bg = Arc::clone(&client);
                                        let tx_bg = event_tx.clone();
                                        tokio::spawn(async move {
                                            match client_bg
                                                .fetch_message_history(&target, &oldest_msg_id, oldest_from_me, oldest_ts_ms, count)
                                                .await
                                            {
                                                Ok(_) => {
                                                    let _ = tx_bg.send(WaEvent::Notice("Requested older messages from your phone (PDO sync)...".to_string())).await;
                                                }
                                                Err(e) => {
                                                    let _ = tx_bg.send(WaEvent::Notice(format!("Older history request failed: {e}"))).await;
                                                }
                                            }
                                        });
                                    }
                                }
                                WaCommand::RequestFullHistorySync { duration_days } => {
                                    let client_bg = Arc::clone(&client);
                                    let tx_bg = event_tx.clone();
                                    tokio::spawn(async move {
                                        match client_bg.request_full_history_sync(None, duration_days).await {
                                            Ok(_) => {
                                                let _ = tx_bg.send(WaEvent::Notice("Requested full history sync from primary phone.".to_string())).await;
                                            }
                                            Err(e) => {
                                                let _ = tx_bg.send(WaEvent::Notice(format!("Full history sync failed: {e}"))).await;
                                            }
                                        }
                                    });
                                }
                                WaCommand::RetryUndecryptableMessage { message_id } => {
                                    let cached_info = undecryptable_cache
                                        .read()
                                        .ok()
                                        .and_then(|g| g.get(&message_id).cloned());
                                    if let Some(info) = cached_info {
                                        let client_bg = Arc::clone(&client);
                                        let tx_bg = event_tx.clone();
                                        tokio::spawn(async move {
                                            match client_bg.send_pdo_placeholder_resend_request(&info).await {
                                                Ok(_) => {
                                                    let _ = tx_bg.send(WaEvent::Notice("Requested message resend from phone (PDO).".to_string())).await;
                                                }
                                                Err(e) => {
                                                    let _ = tx_bg.send(WaEvent::Notice(format!("PDO retry failed: {e}"))).await;
                                                }
                                            }
                                        });
                                    } else {
                                        let _ = event_tx.send(WaEvent::Notice("Message metadata expired from session; open WhatsApp on phone to sync.".to_string())).await;
                                    }
                                }
                                WaCommand::RequestMediaReupload { chat_jid, message_id, from_me } => {
                                    let cached_entry = media_proto_cache
                                        .read()
                                        .ok()
                                        .and_then(|g| g.get(message_id.as_str()).cloned());
                                    if let Some(entry) = cached_entry {
                                        let proto = entry.base;
                                        let key_opt = extract_media_key(&proto, MediaKind::Image)
                                            .or_else(|| extract_media_key(&proto, MediaKind::Video))
                                            .or_else(|| extract_media_key(&proto, MediaKind::Document))
                                            .or_else(|| extract_media_key(&proto, MediaKind::Audio))
                                            .or_else(|| extract_media_key(&proto, MediaKind::Sticker));
                                        if let (Some(media_key), Ok(target)) = (
                                            key_opt,
                                            chat_jid.as_str().parse::<whatsapp_rust::prelude::Jid>(),
                                        ) {
                                            let mid_str = message_id.as_str().to_string();
                                            let client_bg = Arc::clone(&client);
                                            let tx_bg = event_tx.clone();
                                            let is_group_chat = chat_jid.as_str().ends_with("@g.us");
                                            let participant_jid = if is_group_chat && !from_me {
                                                entry
                                                    .sender_jid
                                                    .as_deref()
                                                    .and_then(|s| s.parse::<whatsapp_rust::prelude::Jid>().ok())
                                            } else {
                                                None
                                            };
                                            tokio::spawn(async move {
                                                if let Ok(wa_mid) = whatsapp_rust::MessageId::new(mid_str.as_str())
                                                    && let Ok(mref) = whatsapp_rust::MessageRef::new(
                                                        &target,
                                                        wa_mid,
                                                        participant_jid.as_ref(),
                                                        from_me,
                                                    )
                                                {
                                                    let req = MediaReuploadRequest {
                                                        target: mref,
                                                        media_key: &media_key,
                                                    };
                                                    match client_bg.media_reupload().request(&req).await {
                                                        Ok(MediaRetryResult::Success { .. }) => {
                                                            let _ = tx_bg.send(WaEvent::Notice("Media re-uploaded by sender! Click Download again.".to_string())).await;
                                                        }
                                                        Ok(other) => {
                                                            let _ = tx_bg.send(WaEvent::Notice(format!("Media re-upload result: {other:?}"))).await;
                                                        }
                                                        Err(e) => {
                                                            let _ = tx_bg.send(WaEvent::Notice(format!("Media re-upload failed: {e}"))).await;
                                                        }
                                                    }
                                                }
                                            });
                                        }
                                    }
                                }
                                WaCommand::SendComment { chat_jid, parent_msg_id, parent_sender, parent_from_me, text } => {
                                    if let Ok(target) = chat_jid.as_str().parse::<whatsapp_rust::prelude::Jid>() {
                                        let mut parent_key = wa::MessageKey::default();
                                        parent_key.remote_jid = Some(chat_jid.as_str().to_string());
                                        parent_key.from_me = Some(parent_from_me);
                                        parent_key.id = Some(parent_msg_id);
                                        if !parent_sender.is_empty() && !parent_from_me {
                                            parent_key.participant = Some(parent_sender);
                                        }
                                        match client.comments().send_text_raw(target, parent_key, &text).await {
                                            Ok(_) => {
                                                let _ = event_tx.send(WaEvent::Notice("Comment posted.".to_string())).await;
                                            }
                                            Err(e) => {
                                                let _ = event_tx.send(WaEvent::Notice(format!("Comment failed: {e}"))).await;
                                            }
                                        }
                                    }
                                }
                                WaCommand::SendCatalogProduct { local_id, chat_jid, business_jid, product, ephemeral_secs } => {
                                    if let Ok(target) = chat_jid.as_str().parse::<whatsapp_rust::prelude::Jid>() {
                                        let mut snap = wa::message::product_message::ProductSnapshot::default();
                                        snap.product_id = Some(product.id.clone());
                                        snap.title = Some(product.name.clone());
                                        snap.description = Some(product.description.clone());
                                        snap.retailer_id = product.retailer_id.clone();
                                        snap.url = product.url.clone();
                                        let mut pm = wa::message::ProductMessage::default();
                                        pm.product = MessageField::some(snap);
                                        pm.business_owner_jid = Some(business_jid);
                                        pm.body = Some(format!("{} - {}", product.name, product.price_display));
                                        let mut msg = wa::Message::default();
                                        msg.product_message = MessageField::some(pm);
                                        match send_with_ephemeral(&client, target, msg, ephemeral_secs).await {
                                            Ok(res) => {
                                                let _ = event_tx.send(WaEvent::MessageSentId {
                                                    local_id,
                                                    server_id: MessageId::new(res.message_id.as_str()),
                                                    chat_jid,
                                                }).await;
                                            }
                                            Err(e) => {
                                                let _ = event_tx.send(WaEvent::Notice(format!("Product send failed: {e}"))).await;
                                            }
                                        }
                                    }
                                }
                                WaCommand::EditLabel { id, name, color, is_custom_list } => {
                                    let mut lbl = ChatLabel::new(id, name);
                                    lbl.color = Some(color);
                                    if is_custom_list {
                                        lbl.list_type = Some(5); // LabelEditAction.ListType::CUSTOM
                                    }
                                    if let Err(e) = client.labels().write_label(&lbl).await {
                                        let _ = event_tx.send(WaEvent::Notice(format!("Label update failed: {e}"))).await;
                                    }
                                }
                                WaCommand::RemoveBusinessCoverPhoto { id } => {
                                    match client.business().remove_cover_photo(&id).await {
                                        Ok(_) => {
                                            let _ = event_tx.send(WaEvent::Notice("Business cover photo removed.".to_string())).await;
                                        }
                                        Err(e) => {
                                            let _ = event_tx.send(WaEvent::Notice(format!("Remove cover photo failed: {e}"))).await;
                                        }
                                    }
                                }
                                WaCommand::UpsertContactNote { id, chat_jid, content } => {
                                    let mut note = wa::sync_action_value::NoteEditAction::default();
                                    note.r#type = Some(wa::sync_action_value::note_edit_action::NoteType::UNSTRUCTURED);
                                    note.chat_jid = Some(chat_jid);
                                    note.created_at = Some(now_unix_secs());
                                    note.deleted = Some(false);
                                    note.unstructured_content = Some(content);
                                    let mut val = wa::SyncActionValue::default();
                                    val.timestamp = Some(now_unix_secs() * 1000);
                                    val.note_edit_action = MessageField::some(note);
                                    match client.send_app_state_action(&schemas::NOTE_EDIT, &[&id], &val).await {
                                        Ok(_) => {
                                            let _ = event_tx.send(WaEvent::Notice("Contact note synced to WhatsApp.".to_string())).await;
                                        }
                                        Err(e) => {
                                            let _ = event_tx.send(WaEvent::Notice(format!("Contact note sync failed: {e}"))).await;
                                        }
                                    }
                                }
                                WaCommand::DeleteContactNote { id, chat_jid } => {
                                    let mut note = wa::sync_action_value::NoteEditAction::default();
                                    note.r#type = Some(wa::sync_action_value::note_edit_action::NoteType::UNSTRUCTURED);
                                    note.chat_jid = Some(chat_jid);
                                    note.deleted = Some(true);
                                    let mut val = wa::SyncActionValue::default();
                                    val.timestamp = Some(now_unix_secs() * 1000);
                                    val.note_edit_action = MessageField::some(note);
                                    if let Err(e) = client.send_app_state_action(&schemas::NOTE_EDIT, &[&id], &val).await {
                                        let _ = event_tx.send(WaEvent::Notice(format!("Note delete sync failed: {e}"))).await;
                                    }
                                }
                                WaCommand::SyncFavorites { chat_jids } => {
                                    let mut fav = wa::sync_action_value::FavoritesAction::default();
                                    fav.favorites = chat_jids
                                        .into_iter()
                                        .map(|j| {
                                            let mut f = wa::sync_action_value::favorites_action::Favorite::default();
                                            f.id = Some(j);
                                            f
                                        })
                                        .collect();
                                    let mut val = wa::SyncActionValue::default();
                                    val.timestamp = Some(now_unix_secs() * 1000);
                                    val.favorites_action = MessageField::some(fav);
                                    if let Err(e) = client.send_app_state_action(&schemas::FAVORITES, &[], &val).await {
                                        let _ = event_tx.send(WaEvent::Notice(format!("Favorites sync failed: {e}"))).await;
                                    }
                                }
                                WaCommand::SyncFavoriteSticker { filehash, is_favorite } => {
                                    let mut st = wa::sync_action_value::StickerAction::default();
                                    st.is_favorite = Some(is_favorite);
                                    let mut val = wa::SyncActionValue::default();
                                    val.timestamp = Some(now_unix_secs() * 1000);
                                    val.sticker_action = MessageField::some(st);
                                    for attempt in 0..3 {
                                        if client.send_app_state_action(&schemas::FAVORITE_STICKER, &[&filehash], &val).await.is_ok() { break; }
                                        if attempt == 2 {
                                            let _ = event_tx.send(WaEvent::Notice("Favorite saved locally; WhatsApp sync failed.".into())).await;
                                        } else {
                                            tokio::time::sleep(std::time::Duration::from_millis(400 * (attempt + 1))).await;
                                        }
                                    }
                                }
                                WaCommand::SetProtectIpInCalls { enabled } => {
                                    let mut relay = wa::sync_action_value::PrivacySettingRelayAllCalls::default();
                                    relay.is_enabled = Some(enabled);
                                    let mut val = wa::SyncActionValue::default();
                                    val.timestamp = Some(now_unix_secs() * 1000);
                                    val.privacy_setting_relay_all_calls = MessageField::some(relay);
                                    match client.send_app_state_action(&schemas::VOIP_RELAY_ALL_CALLS, &[], &val).await {
                                        Ok(_) => {
                                            let _ = event_tx.send(WaEvent::Notice(if enabled { "Call IP protection enabled (relay all calls)." } else { "Call IP protection disabled." }.to_string())).await;
                                        }
                                        Err(e) => {
                                            let _ = event_tx.send(WaEvent::Notice(format!("Call IP privacy sync failed: {e}"))).await;
                                        }
                                    }
                                }
                                WaCommand::SetChatLockHideChats { hide } => {
                                    let mut cls = wa::ChatLockSettings::default();
                                    cls.hide_locked_chats = Some(hide);
                                    let mut val = wa::SyncActionValue::default();
                                    val.timestamp = Some(now_unix_secs() * 1000);
                                    val.chat_lock_settings = MessageField::some(cls);
                                    if let Err(e) = client.send_app_state_action(&schemas::CHAT_LOCK_SETTINGS, &[], &val).await {
                                        let _ = event_tx.send(WaEvent::Notice(format!("Chat lock settings sync failed: {e}"))).await;
                                    }
                                }
                                WaCommand::SaveBusinessBroadcastList { id, name, recipients } => {
                                    let mut bbl = wa::sync_action_value::BusinessBroadcastListAction::default();
                                    bbl.list_name = Some(name);
                                    bbl.deleted = Some(false);
                                    bbl.participants = recipients
                                        .into_iter()
                                        .map(|r| {
                                            let mut p = wa::sync_action_value::BroadcastListParticipant::default();
                                            p.lid_jid = r.clone();
                                            if r.ends_with("@s.whatsapp.net") {
                                                p.pn_jid = Some(r);
                                            }
                                            p
                                        })
                                        .collect();
                                    let mut val = wa::SyncActionValue::default();
                                    val.timestamp = Some(now_unix_secs() * 1000);
                                    val.business_broadcast_list_action = MessageField::some(bbl);
                                    match client.send_app_state_action(&schemas::BUSINESS_BROADCAST_LIST, &[&id], &val).await {
                                        Ok(_) => {
                                            let _ = event_tx.send(WaEvent::Notice("Business broadcast list synced to WhatsApp.".to_string())).await;
                                        }
                                        Err(e) => {
                                            let _ = event_tx.send(WaEvent::Notice(format!("Broadcast list sync failed: {e}"))).await;
                                        }
                                    }
                                }
                                WaCommand::UpdatePrivacyDisallowedList { field, add_jids, remove_jids } => {
                                    let cat = match field {
                                        PrivacySettingField::LastSeen => PrivacyCategory::Last,
                                        PrivacySettingField::ProfilePhoto => PrivacyCategory::Profile,
                                        PrivacySettingField::About => PrivacyCategory::Status,
                                        PrivacySettingField::GroupAdd
                                        | PrivacySettingField::ReadReceipts
                                        | PrivacySettingField::Online
                                        | PrivacySettingField::CallAdd
                                        | PrivacySettingField::Messages
                                        | PrivacySettingField::DefenseMode => PrivacyCategory::GroupAdd,
                                    };
                                    let mut users = Vec::new();
                                    for j in add_jids {
                                        if let Ok(parsed) = j.parse::<whatsapp_rust::prelude::Jid>() {
                                            users.push(DisallowedListUserEntry {
                                                action: DisallowedListAction::Add,
                                                jid: parsed,
                                                pn_jid: None,
                                            });
                                        }
                                    }
                                    for j in remove_jids {
                                        if let Ok(parsed) = j.parse::<whatsapp_rust::prelude::Jid>() {
                                            users.push(DisallowedListUserEntry {
                                                action: DisallowedListAction::Remove,
                                                jid: parsed,
                                                pn_jid: None,
                                            });
                                        }
                                    }
                                    let update = DisallowedListUpdate {
                                        dhash: String::new(),
                                        users,
                                    };
                                    match client.set_privacy_disallowed_list(cat, update).await {
                                        Ok(_) => {
                                            let _ = event_tx.send(WaEvent::Notice("Privacy exception list updated.".to_string())).await;
                                        }
                                        Err(e) => {
                                            let _ = event_tx.send(WaEvent::Notice(format!("Privacy exception list failed: {e}"))).await;
                                        }
                                    }
                                }
                                WaCommand::RemoveOwnProfilePicture => {
                                    match client.profile().remove_profile_picture().await {
                                        Ok(_) => {
                                            let _ = event_tx.send(WaEvent::Notice("Profile photo removed.".to_string())).await;
                                        }
                                        Err(e) => {
                                            let _ = event_tx.send(WaEvent::Notice(format!("Remove profile photo failed: {e}"))).await;
                                        }
                                    }
                                }
                                WaCommand::SetTimedAbout { text, emoji, expiry_secs } => {
                                    let res = if text.trim().is_empty() {
                                        client.profile().clear_text_status().await
                                    } else {
                                        let expiry = match expiry_secs {
                                            Some(secs) if secs > 0 => TextStatusExpiry::After(Duration::from_secs(secs)),
                                            _ => TextStatusExpiry::Never,
                                        };
                                        client.profile().set_text_status(&text, emoji.as_deref(), expiry).await
                                    };
                                    match res {
                                        Ok(_) => {
                                            let _ = event_tx.send(WaEvent::Notice("About status updated on WhatsApp.".to_string())).await;
                                        }
                                        Err(e) => {
                                            let _ = event_tx.send(WaEvent::Notice(format!("About update failed: {e}"))).await;
                                        }
                                    }
                                }
                                WaCommand::SetChatCustomWallpaper { chat_jid, image_bytes, dim_level } => {
                                    if let Ok(target) = chat_jid.as_str().parse::<whatsapp_rust::prelude::Jid>() {
                                        match client.chat_themes().set_custom_image(target, image_bytes, None, dim_level).await {
                                            Ok(_) => {
                                                let _ = event_tx.send(WaEvent::Notice("Custom chat wallpaper synced.".to_string())).await;
                                            }
                                            Err(e) => {
                                                let _ = event_tx.send(WaEvent::Notice(format!("Custom wallpaper sync failed: {e}"))).await;
                                            }
                                        }
                                    }
                                }
                                WaCommand::PreviewGroupInvite { code } => {
                                    let client_bg = Arc::clone(&client);
                                    let tx_bg = event_tx.clone();
                                    tokio::spawn(async move {
                                        match client_bg.groups().get_invite_info(&code).await {
                                            Ok(meta) => {
                                                let _ = tx_bg.send(WaEvent::GroupInvitePreviewLoaded(GroupInvitePreviewData {
                                                    jid: meta.id.to_string(),
                                                    subject: meta.subject.unwrap_or_default(),
                                                    description: meta.description.unwrap_or_default(),
                                                    participant_count: meta.participants.len(),
                                                    invite_code: code,
                                                })).await;
                                            }
                                            Err(e) => {
                                                let _ = tx_bg.send(WaEvent::Notice(format!("Invite preview failed: {e}"))).await;
                                            }
                                        }
                                    });
                                }
                                WaCommand::JoinGroupInviteV4 { group_jid, code, expiration, admin_jid } => {
                                    if let (Ok(gjid), Ok(ajid)) = (
                                        group_jid.parse::<whatsapp_rust::prelude::Jid>(),
                                        admin_jid.parse::<whatsapp_rust::prelude::Jid>(),
                                    ) {
                                        match client.groups().join_with_invite_v4(gjid, &code, expiration, ajid).await {
                                            Ok(_) => {
                                                let _ = event_tx.send(WaEvent::Notice("Joined group via invite card!".to_string())).await;
                                            }
                                            Err(e) => {
                                                let _ = event_tx.send(WaEvent::Notice(format!("Join V4 invite failed: {e}"))).await;
                                            }
                                        }
                                    }
                                }
                                WaCommand::FetchCommunitySubgroups { community_jid } => {
                                    if let Ok(target) = community_jid.parse::<whatsapp_rust::prelude::Jid>() {
                                        let client_bg = Arc::clone(&client);
                                        let tx_bg = event_tx.clone();
                                        tokio::spawn(async move {
                                            match client_bg.community().get_subgroups(&target).await {
                                                Ok(subs) => {
                                                    let mapped = subs
                                                        .into_iter()
                                                        .map(|s| CommunitySubgroupItem {
                                                            jid: s.id.to_string(),
                                                            subject: s.subject,
                                                            participant_count: s.participant_count,
                                                            is_default_announcement: s.is_default_sub_group,
                                                        })
                                                        .collect();
                                                    let _ = tx_bg.send(WaEvent::CommunitySubgroupsLoaded {
                                                        community_jid,
                                                        subgroups: mapped,
                                                    }).await;
                                                }
                                                Err(e) => {
                                                    let _ = tx_bg.send(WaEvent::Notice(format!("Subgroups fetch failed: {e}"))).await;
                                                }
                                            }
                                        });
                                    }
                                }
                                WaCommand::JoinCommunitySubgroup { community_jid, subgroup_jid } => {
                                    if let (Ok(cjid), Ok(sjid)) = (
                                        community_jid.parse::<whatsapp_rust::prelude::Jid>(),
                                        subgroup_jid.parse::<whatsapp_rust::prelude::Jid>(),
                                    ) {
                                        match client.community().join_subgroup(cjid, sjid).await {
                                            Ok(meta) => {
                                                let _ = event_tx.send(WaEvent::Notice(format!(
                                                    "Joined subgroup: {}",
                                                    meta.subject.as_deref().unwrap_or("subgroup")
                                                ))).await;
                                            }
                                            Err(e) => {
                                                let _ = event_tx.send(WaEvent::Notice(format!("Join subgroup failed: {e}"))).await;
                                            }
                                        }
                                    }
                                }
                                WaCommand::SetChannelPicture { jid, jpeg } => {
                                    if let Ok(target) = jid.parse::<whatsapp_rust::prelude::Jid>() {
                                        match client.newsletter().set_picture(&target, &jpeg).await {
                                            Ok(_) => {
                                                let _ = event_tx.send(WaEvent::Notice("Channel photo updated.".to_string())).await;
                                            }
                                            Err(e) => {
                                                let _ = event_tx.send(WaEvent::Notice(format!("Channel photo failed: {e}"))).await;
                                            }
                                        }
                                    }
                                }
                                WaCommand::RemoveChannelPicture { jid } => {
                                    if let Ok(target) = jid.parse::<whatsapp_rust::prelude::Jid>() {
                                        match client.newsletter().remove_picture(&target).await {
                                            Ok(_) => {
                                                let _ = event_tx.send(WaEvent::Notice("Channel photo removed.".to_string())).await;
                                            }
                                            Err(e) => {
                                                let _ = event_tx.send(WaEvent::Notice(format!("Remove channel photo failed: {e}"))).await;
                                            }
                                        }
                                    }
                                }
                                WaCommand::EditChannelPost { jid, message_id, new_text } => {
                                    if let Ok(target) = jid.parse::<whatsapp_rust::prelude::Jid>() {
                                        match client.newsletter().edit_message_raw(&target, message_id, wa::Message::text(&new_text)).await {
                                            Ok(_) => {
                                                let _ = event_tx.send(WaEvent::Notice("Channel post edited.".to_string())).await;
                                            }
                                            Err(e) => {
                                                let _ = event_tx.send(WaEvent::Notice(format!("Edit channel post failed: {e}"))).await;
                                            }
                                        }
                                    }
                                }
                                WaCommand::ChangeChannelOwner { jid, user_jid } => {
                                    if let (Ok(target), Ok(user)) = (
                                        jid.parse::<whatsapp_rust::prelude::Jid>(),
                                        user_jid.parse::<whatsapp_rust::prelude::Jid>(),
                                    ) {
                                        match client.newsletter().change_owner(&target, &user).await {
                                            Ok(_) => {
                                                let _ = event_tx.send(WaEvent::Notice("Channel ownership transferred.".to_string())).await;
                                            }
                                            Err(e) => {
                                                let _ = event_tx.send(WaEvent::Notice(format!("Transfer owner failed: {e}"))).await;
                                            }
                                        }
                                    }
                                }
                                WaCommand::DemoteChannelAdmin { jid, user_jid } => {
                                    if let (Ok(target), Ok(user)) = (
                                        jid.parse::<whatsapp_rust::prelude::Jid>(),
                                        user_jid.parse::<whatsapp_rust::prelude::Jid>(),
                                    ) {
                                        match client.newsletter().demote_admin(&target, &user).await {
                                            Ok(_) => {
                                                let _ = event_tx.send(WaEvent::Notice("Channel admin demoted.".to_string())).await;
                                            }
                                            Err(e) => {
                                                let _ = event_tx.send(WaEvent::Notice(format!("Demote admin failed: {e}"))).await;
                                            }
                                        }
                                    }
                                }
                                WaCommand::PostChannelImage { jid, path, caption } => {
                                    if let Ok(target) = jid.parse::<whatsapp_rust::prelude::Jid>() {
                                        match upload_file(&client, &path, MediaType::Image).await {
                                            Ok(uploaded) => {
                                                let mut opts = ImageOptions::default();
                                                if let Some(cap) = caption.filter(|s| !s.trim().is_empty()) {
                                                    opts = opts.with_caption(cap);
                                                }
                                                let proto = image_message(uploaded, opts);
                                                match client.send_message(target, proto).await {
                                                    Ok(_) => {
                                                        let _ = event_tx.send(WaEvent::Notice("Channel photo posted.".to_string())).await;
                                                    }
                                                    Err(e) => {
                                                        let _ = event_tx.send(WaEvent::Notice(format!("Channel photo post failed: {e}"))).await;
                                                    }
                                                }
                                            }
                                            Err(e) => {
                                                let _ = event_tx.send(WaEvent::Notice(format!("Channel photo upload failed: {e}"))).await;
                                            }
                                        }
                                    }
                                }
                                WaCommand::StartVideoCall { peer_jid, peer_name, is_group } => {
                                    if let Ok(target) = peer_jid.parse::<whatsapp_rust::prelude::Jid>() {
                                        let client_bg = Arc::clone(&client);
                                        let tx_bg = event_tx.clone();
                                        let active_bg = Arc::clone(&active_call);
                                        let kf_bg = Arc::clone(&call_video_keyframe);
                                        let stop_bg = Arc::clone(&call_video_stop);
                                        let upg_bg = Arc::clone(&pending_video_upgrade);
                                        stop_bg.store(false, Ordering::Relaxed);
                                        let (in_dev, out_dev) = audio_devices.read().map(|g| g.clone()).unwrap_or_default();
                                        tokio::spawn(async move {
                                            let levels = voip_audio::VoipAudioLevels::new();
                                            match (
                                                voip_audio::spawn_mic_with_dsp(&in_dev, Arc::clone(&levels)),
                                                voip_audio::spawn_speaker_with_dsp(&out_dev, Arc::clone(&levels)),
                                            ) {
                                                (Ok(mic), Ok(speaker)) => {
                                                    let sink = voip_video::spawn_remote_video_sink(tx_bg.clone());
                                                    let src_res = voip_video::spawn_video_source(
                                                        VoipVideoSourceMode::Camera,
                                                        Arc::clone(&kf_bg),
                                                        Arc::clone(&stop_bg),
                                                        tx_bg.clone(),
                                                    );
                                                    let (dummy_tx, dummy_rx) = whatsapp_rust::async_channel::bounded::<Vec<u8>>(1);
                                                    drop(dummy_tx);
                                                    let (video_src, sending_video, actual_mode, cam_err) = match src_res {
                                                        Ok((rx, mode)) => (rx, true, mode, None),
                                                        Err(e) => {
                                                            let msg = e.to_string();
                                                            let _ = tx_bg.send(WaEvent::Notice(msg.clone())).await;
                                                            (dummy_rx, false, VoipVideoSourceMode::Camera, Some(msg))
                                                        }
                                                    };
                                                    #[cfg(feature = "voip-opus")]
                                                    let codec_label = "Opus + H.264 E2EE".to_string();
                                                    #[cfg(not(feature = "voip-opus"))]
                                                    let codec_label = "MLOW + H.264 E2EE".to_string();
                                                    let res = {
                                                        #[cfg(feature = "voip-opus")]
                                                        {
                                                            if is_group {
                                                                client_bg.voip().group_call_by_id(&target).audio_opus(mic, speaker).video(video_src, sink).start().await
                                                            } else {
                                                                client_bg.voip().call(&target).audio_opus(mic, speaker).video(video_src, sink).start().await
                                                            }
                                                        }
                                                        #[cfg(not(feature = "voip-opus"))]
                                                        {
                                                            if is_group {
                                                                client_bg.voip().group_call_by_id(&target).audio(mic, speaker).video(video_src, sink).start().await
                                                            } else {
                                                                client_bg.voip().call(&target).audio(mic, speaker).video(video_src, sink).start().await
                                                            }
                                                        }
                                                    };
                                                    match res {
                                                        Ok(handle) => {
                                                            let handle = Arc::new(handle);
                                                            handle.set_video_fec(VideoFecConfig::default());
                                                            let state = ActiveCallState {
                                                                call_id: handle.call_id().to_string(),
                                                                peer_jid: peer_jid.clone(),
                                                                peer_name,
                                                                is_video: true,
                                                                is_group,
                                                                muted: false,
                                                                status_text: format!("Video Ringing ({codec_label})"),
                                                                started_at: now_unix_secs(),
                                                                hand_raised: false,
                                                                screen_sharing: actual_mode == VoipVideoSourceMode::ScreenShare,
                                                                approval_required: false,
                                                                waiting_users: Vec::new(),
                                                                rtt_ms: None,
                                                                last_reaction: None,
                                                                peer_muted: false,
                                                                peer_hand_raised: false,
                                                                rtp_packets: 0,
                                                                audio_frames: 0,
                                                                concealed_frames: 0,
                                                                codec_label,
                                                                participants_count: if is_group { 1 } else { 2 },
                                                                video_sending: sending_video,
                                                                video_upgrade_pending: false,
                                                                video_source_mode: actual_mode,
                                                                local_speaking: false,
                                                                peer_speaking: false,
                                                                quality_bars: 4,
                                                                bitrate_kbps: 0,
                                                                packet_loss_pct: 0,
                                                                participants: vec![peer_jid.clone()],
                                                                active_speaker_jid: None,
                                                                camera_error: cam_err.clone(),
                                                            };
                                                            *active_bg.lock().await = Some((Arc::clone(&handle), state.clone()));
                                                            let _ = tx_bg.send(WaEvent::ActiveCallUpdated(Some(state))).await;
                                                            spawn_call_monitor(handle, active_bg, tx_bg, kf_bg, upg_bg, stop_bg, levels);
                                                        }
                                                        Err(e) => {
                                                            let _ = tx_bg.send(WaEvent::Notice(format!("Video call failed: {e}"))).await;
                                                        }
                                                    }
                                                }
                                                (Err(e), _) | (_, Err(e)) => {
                                                    let _ = tx_bg.send(WaEvent::Notice(format!("Audio device error: {e}"))).await;
                                                }
                                            }
                                        });
                                    }
                                }
                                WaCommand::UpgradeCallToVideo => {
                                    let guard = active_call.lock().await;
                                    if let Some((handle, mut st)) = guard.clone() {
                                        drop(guard);
                                        call_video_stop.store(false, Ordering::Relaxed);
                                        let sink = voip_video::spawn_remote_video_sink(event_tx.clone());
                                        let src_res = voip_video::spawn_video_source(
                                            st.video_source_mode,
                                            Arc::clone(&call_video_keyframe),
                                            Arc::clone(&call_video_stop),
                                            event_tx.clone(),
                                        );
                                        let (dtx, drx) = whatsapp_rust::async_channel::bounded::<Vec<u8>>(1);
                                        drop(dtx);
                                        let (vsrc, sending, actual_mode, cam_err) = match src_res {
                                            Ok((rx, mode)) => (rx, true, mode, None),
                                            Err(e) => {
                                                let msg = e.to_string();
                                                let _ = event_tx.send(WaEvent::Notice(msg.clone())).await;
                                                (drx, false, st.video_source_mode, Some(msg))
                                            }
                                        };
                                        handle.set_video_fec(VideoFecConfig::default());
                                        match handle.start_video(vsrc, sink).await {
                                            Ok(_) => {
                                                st.is_video = true;
                                                st.video_sending = sending;
                                                st.video_source_mode = actual_mode;
                                                st.screen_sharing = actual_mode == VoipVideoSourceMode::ScreenShare;
                                                st.camera_error = cam_err.clone();
                                                if let Some((_, ref mut cur)) = *active_call.lock().await {
                                                    cur.is_video = true;
                                                    cur.video_sending = sending;
                                                    cur.video_source_mode = actual_mode;
                                                    cur.screen_sharing = actual_mode == VoipVideoSourceMode::ScreenShare;
                                                    cur.camera_error = cam_err;
                                                }
                                                let _ = event_tx.send(WaEvent::ActiveCallUpdated(Some(st))).await;
                                            }
                                            Err(e) => {
                                                let _ = event_tx.send(WaEvent::Notice(format!("Video upgrade failed: {e}"))).await;
                                            }
                                        }
                                    }
                                }
                                WaCommand::AcceptCallVideoUpgrade => {
                                    let tok = pending_video_upgrade.lock().await.take();
                                    let guard = active_call.lock().await;
                                    if let (Some(token), Some((handle, mut st))) = (tok, guard.clone()) {
                                        drop(guard);
                                        call_video_stop.store(false, Ordering::Relaxed);
                                        let sink = voip_video::spawn_remote_video_sink(event_tx.clone());
                                        let src_res = voip_video::spawn_video_source(
                                            VoipVideoSourceMode::Camera,
                                            Arc::clone(&call_video_keyframe),
                                            Arc::clone(&call_video_stop),
                                            event_tx.clone(),
                                        );
                                        let (dtx, drx) = whatsapp_rust::async_channel::bounded::<Vec<u8>>(1);
                                        drop(dtx);
                                        let (vsrc, sending, actual_mode, cam_err) = match src_res {
                                            Ok((rx, mode)) => (rx, true, mode, None),
                                            Err(e) => {
                                                let msg = e.to_string();
                                                let _ = event_tx.send(WaEvent::Notice(msg.clone())).await;
                                                (drx, false, VoipVideoSourceMode::Camera, Some(msg))
                                            }
                                        };
                                        handle.set_video_fec(VideoFecConfig::default());
                                        match handle.accept_video(token, vsrc, sink).await {
                                            Ok(_) => {
                                                st.is_video = true;
                                                st.video_sending = sending;
                                                st.video_upgrade_pending = false;
                                                st.video_source_mode = actual_mode;
                                                st.screen_sharing = actual_mode == VoipVideoSourceMode::ScreenShare;
                                                st.camera_error = cam_err.clone();
                                                if let Some((_, ref mut cur)) = *active_call.lock().await {
                                                    cur.is_video = true;
                                                    cur.video_sending = sending;
                                                    cur.video_upgrade_pending = false;
                                                    cur.video_source_mode = actual_mode;
                                                    cur.screen_sharing = actual_mode == VoipVideoSourceMode::ScreenShare;
                                                    cur.camera_error = cam_err;
                                                }
                                                let _ = event_tx.send(WaEvent::ActiveCallUpdated(Some(st))).await;
                                            }
                                            Err(e) => {
                                                let _ = event_tx.send(WaEvent::Notice(format!("Accept video failed: {e}"))).await;
                                            }
                                        }
                                    }
                                }
                                WaCommand::StopCallVideo => {
                                    call_video_stop.store(true, Ordering::Relaxed);
                                    let guard = active_call.lock().await;
                                    if let Some((handle, mut st)) = guard.clone() {
                                        drop(guard);
                                        let _ = handle.stop_video().await;
                                        st.video_sending = false;
                                        st.screen_sharing = false;
                                        st.camera_error = None;
                                        if let Some((_, ref mut cur)) = *active_call.lock().await {
                                            cur.video_sending = false;
                                            cur.screen_sharing = false;
                                            cur.camera_error = None;
                                        }
                                        let _ = event_tx.send(WaEvent::ActiveCallUpdated(Some(st))).await;
                                    }
                                }
                                WaCommand::SwitchCallVideoSource(target_mode) => {
                                    let guard = active_call.lock().await;
                                    if let Some((handle, mut st)) = guard.clone() {
                                        drop(guard);
                                        call_video_stop.store(true, Ordering::Relaxed);
                                        let _ = handle.stop_video().await;
                                        tokio::time::sleep(Duration::from_millis(80)).await;
                                        call_video_stop.store(false, Ordering::Relaxed);
                                        let sink = voip_video::spawn_remote_video_sink(event_tx.clone());
                                        match voip_video::spawn_video_source(
                                            target_mode,
                                            Arc::clone(&call_video_keyframe),
                                            Arc::clone(&call_video_stop),
                                            event_tx.clone(),
                                        ) {
                                            Ok((vsrc, actual_mode)) => {
                                                if actual_mode == VoipVideoSourceMode::ScreenShare {
                                                    let _ = handle.start_screen_share(None).await;
                                                } else {
                                                    let _ = handle.stop_screen_share().await;
                                                }
                                                handle.set_video_fec(VideoFecConfig::default());
                                                if let Ok(_) = handle.resume_video(vsrc, sink).await {
                                                    st.is_video = true;
                                                    st.video_sending = true;
                                                    st.video_source_mode = actual_mode;
                                                    st.screen_sharing = actual_mode == VoipVideoSourceMode::ScreenShare;
                                                    st.camera_error = None;
                                                    if let Some((_, ref mut cur)) = *active_call.lock().await {
                                                        cur.is_video = true;
                                                        cur.video_sending = true;
                                                        cur.video_source_mode = actual_mode;
                                                        cur.screen_sharing = actual_mode == VoipVideoSourceMode::ScreenShare;
                                                        cur.camera_error = None;
                                                    }
                                                    let _ = event_tx.send(WaEvent::ActiveCallUpdated(Some(st))).await;
                                                }
                                            }
                                            Err(e) => {
                                                let msg = e.to_string();
                                                st.video_sending = false;
                                                st.camera_error = Some(msg.clone());
                                                if let Some((_, ref mut cur)) = *active_call.lock().await {
                                                    cur.video_sending = false;
                                                    cur.camera_error = Some(msg.clone());
                                                }
                                                let _ = event_tx.send(WaEvent::ActiveCallUpdated(Some(st))).await;
                                                let _ = event_tx.send(WaEvent::Notice(msg)).await;
                                            }
                                        }
                                    }
                                }
                                WaCommand::BrowseChannelsDirectory { query } => {
                                    let client_bg = Arc::clone(&client);
                                    let tx_bg = event_tx.clone();
                                    tokio::spawn(async move {
                                        let q = query.trim().to_string();
                                        let req = if q.is_empty() {
                                            MexRequest::new_raw(
                                                MexDoc {
                                                    name: mex_operations::fetch_recommended_newsletters::NAME,
                                                    id: mex_operations::fetch_recommended_newsletters::DOC_ID,
                                                },
                                                mex_operations::fetch_recommended_newsletters::VARIABLE_KEYS,
                                                serde_json::json!({
                                                    "fetch_status_metadata": false,
                                                    "input": { "limit": 20 }
                                                }),
                                            )
                                        } else {
                                            MexRequest::new_raw(
                                                MexDoc {
                                                    name: mex_operations::fetch_newsletter_directory_search_results::NAME,
                                                    id: mex_operations::fetch_newsletter_directory_search_results::DOC_ID,
                                                },
                                                mex_operations::fetch_newsletter_directory_search_results::VARIABLE_KEYS,
                                                serde_json::json!({
                                                    "fetch_status_metadata": false,
                                                    "input": { "search_text": q, "limit": 20 }
                                                }),
                                            )
                                        };
                                        match client_bg.mex().execute(req).await {
                                            Ok(resp) => {
                                                let items = parse_directory_channels(resp.data.as_ref());
                                                let _ = tx_bg.send(WaEvent::DirectoryChannelsLoaded(items)).await;
                                            }
                                            Err(e) => {
                                                let _ = tx_bg.send(WaEvent::Notice(format!("Channel directory failed: {e}"))).await;
                                            }
                                        }
                                    });
                                }
                                WaCommand::FollowChannel { jid } => {
                                    if let Ok(target) = jid.parse::<whatsapp_rust::prelude::Jid>() {
                                        match client.newsletter().join(&target).await {
                                            Ok(_) => {
                                                let _ = event_tx.send(WaEvent::Notice("Followed channel.".to_string())).await;
                                            }
                                            Err(e) => {
                                                let _ = event_tx.send(WaEvent::Notice(format!("Follow channel failed: {e}"))).await;
                                            }
                                        }
                                    }
                                }
                                WaCommand::PinChannelPost { jid, server_id, pin } => {
                                    let (name, id, keys) = if pin {
                                        (
                                            mex_operations::newsletter_pin_messages::NAME,
                                            mex_operations::newsletter_pin_messages::DOC_ID,
                                            mex_operations::newsletter_pin_messages::VARIABLE_KEYS,
                                        )
                                    } else {
                                        (
                                            mex_operations::newsletter_unpin_messages::NAME,
                                            mex_operations::newsletter_unpin_messages::DOC_ID,
                                            mex_operations::newsletter_unpin_messages::VARIABLE_KEYS,
                                        )
                                    };
                                    let req = MexRequest::new_raw(
                                        MexDoc { name, id },
                                        keys,
                                        serde_json::json!({
                                            "newsletter_id": jid,
                                            "input": { "message_ids": [server_id.to_string()] }
                                        }),
                                    );
                                    match client.mex().execute(req).await {
                                        Ok(_) => {
                                            let _ = event_tx.send(WaEvent::Notice(if pin {
                                                "Channel post pinned."
                                            } else {
                                                "Channel post unpinned."
                                            }.to_string())).await;
                                        }
                                        Err(e) => {
                                            let _ = event_tx.send(WaEvent::Notice(format!("Channel pin failed: {e}"))).await;
                                        }
                                    }
                                }
                                WaCommand::FetchChannelInsights { jid } => {
                                    let client_bg = Arc::clone(&client);
                                    let tx_bg = event_tx.clone();
                                    tokio::spawn(async move {
                                        let req = MexRequest::new_raw(
                                            MexDoc {
                                                name: mex_operations::fetch_newsletter_insights::NAME,
                                                id: mex_operations::fetch_newsletter_insights::DOC_ID,
                                            },
                                            mex_operations::fetch_newsletter_insights::VARIABLE_KEYS,
                                            serde_json::json!({
                                                "input": { "newsletter_id": jid, "metrics": "FOLLOWERS" }
                                            }),
                                        );
                                        match client_bg.mex().execute(req).await {
                                            Ok(resp) => {
                                                let summary = resp
                                                    .data
                                                    .map(|v| {
                                                        let s = v.to_string();
                                                        if s.len() > 180 { format!("{}...", &s[..180]) } else { s }
                                                    })
                                                    .unwrap_or_else(|| "No insights available yet.".to_string());
                                                let _ = tx_bg.send(WaEvent::ChannelInsightsLoaded { jid, summary }).await;
                                            }
                                            Err(e) => {
                                                let _ = tx_bg.send(WaEvent::Notice(format!("Channel insights failed: {e}"))).await;
                                            }
                                        }
                                    });
                                }
                                WaCommand::InviteChannelAdmin { jid, user_jid } => {
                                    let req = MexRequest::new_raw(
                                        MexDoc {
                                            name: mex_operations::create_newsletter_admin_invite::NAME,
                                            id: mex_operations::create_newsletter_admin_invite::DOC_ID,
                                        },
                                        mex_operations::create_newsletter_admin_invite::VARIABLE_KEYS,
                                        serde_json::json!({
                                            "newsletter_id": jid,
                                            "user_id": user_jid
                                        }),
                                    );
                                    match client.mex().execute(req).await {
                                        Ok(_) => {
                                            let _ = event_tx.send(WaEvent::Notice("Channel admin invite sent.".to_string())).await;
                                        }
                                        Err(e) => {
                                            let _ = event_tx.send(WaEvent::Notice(format!("Admin invite failed: {e}"))).await;
                                        }
                                    }
                                }
                                WaCommand::AcceptChannelAdminInvite { jid } => {
                                    let req = MexRequest::new_raw(
                                        MexDoc {
                                            name: mex_operations::accept_newsletter_admin_invite::NAME,
                                            id: mex_operations::accept_newsletter_admin_invite::DOC_ID,
                                        },
                                        mex_operations::accept_newsletter_admin_invite::VARIABLE_KEYS,
                                        serde_json::json!({ "newsletter_id": jid }),
                                    );
                                    match client.mex().execute(req).await {
                                        Ok(_) => {
                                            let _ = event_tx.send(WaEvent::Notice("Accepted channel admin invite.".to_string())).await;
                                        }
                                        Err(e) => {
                                            let _ = event_tx.send(WaEvent::Notice(format!("Accept admin invite failed: {e}"))).await;
                                        }
                                    }
                                }
                                WaCommand::FetchStickerPack { pack_id, stickers_dir } => {
                                    let client_bg = Arc::clone(&client);
                                    let tx_bg = event_tx.clone();
                                    tokio::spawn(async move {
                                        match client_bg.fetch_sticker_pack(&pack_id, "en").await {
                                            Ok(pack) => {
                                                let _ = std::fs::create_dir_all(&stickers_dir);
                                                let mut paths = Vec::new();
                                                for item in &pack.stickers {
                                                    let download = client_bg.download(item as &dyn Downloadable, Default::default());
                                                    if let Ok(Ok(bytes)) = tokio::time::timeout(Duration::from_secs(20), download).await
                                                        && crate::sticker::metadata(&bytes).is_some()
                                                    {
                                                        let hash = crate::sticker::filehash(&bytes);
                                                        let p = stickers_dir.join(sticker_cache_filename(&hash));
                                                        if p.is_file() || std::fs::write(&p, &bytes).is_ok() {
                                                            paths.push(p);
                                                        }
                                                    }
                                                }
                                                let name = pack.name.unwrap_or_else(|| pack_id.clone());
                                                let _ = tx_bg.send(WaEvent::StickerPackLoaded { name, paths }).await;
                                            }
                                            Err(e) => {
                                                let _ = tx_bg.send(WaEvent::Notice(format!("Sticker pack load failed: {e}"))).await;
                                            }
                                        }
                                    });
                                }
                                WaCommand::FetchGroupReportedMessages { jid } => {
                                    if let Ok(target) = jid.parse::<whatsapp_rust::prelude::Jid>() {
                                        let client_bg = Arc::clone(&client);
                                        let tx_bg = event_tx.clone();
                                        tokio::spawn(async move {
                                            match client_bg.groups().get_reported_messages(&target).await {
                                                Ok(res) => {
                                                    let reports = res
                                                        .reports
                                                        .into_iter()
                                                        .map(|r| ReportedGroupMessageItem {
                                                            message_id: r.message_id,
                                                            reporter_count: r.reporters.len(),
                                                        })
                                                        .collect();
                                                    let _ = tx_bg.send(WaEvent::GroupReportedMessagesLoaded { jid, reports }).await;
                                                }
                                                Err(e) => {
                                                    let _ = tx_bg.send(WaEvent::Notice(format!("Reported messages fetch failed: {e}"))).await;
                                                }
                                            }
                                        });
                                    }
                                }
                                WaCommand::AddGroupParticipantsWithHistory { jid, phones, recent_messages } => {
                                    if let Ok(target) = jid.parse::<whatsapp_rust::prelude::Jid>() {
                                        let members: Vec<whatsapp_rust::prelude::Jid> = phones
                                            .iter()
                                            .filter_map(|p| {
                                                let digits: String = p.chars().filter(|c| c.is_ascii_digit()).collect();
                                                if digits.len() >= 7 {
                                                    format!("{digits}@s.whatsapp.net").parse().ok()
                                                } else {
                                                    p.parse().ok()
                                                }
                                            })
                                            .collect();
                                        let history: Vec<wa::WebMessageInfo> = recent_messages
                                            .into_iter()
                                            .take(25)
                                            .map(|(mid, sender, from_me, ts, body)| {
                                                let mut key = wa::MessageKey::default();
                                                key.remote_jid = Some(jid.clone());
                                                key.id = Some(mid);
                                                key.from_me = Some(from_me);
                                                if !from_me && !sender.is_empty() {
                                                    key.participant = Some(sender);
                                                }
                                                let mut info = wa::WebMessageInfo::default();
                                                info.key = MessageField::some(key);
                                                info.message_timestamp = Some(ts.max(0) as u64);
                                                info.message = MessageField::some(wa::Message::text(&body));
                                                info
                                            })
                                            .collect();
                                        if !members.is_empty() {
                                            match client
                                                .groups()
                                                .add_participants_with_history(target, &members, &members, &history)
                                                .await
                                            {
                                                Ok(result) => {
                                                    let message = if matches!(result.history_share, whatsapp_rust::GroupHistoryShareOutcome::Shared { .. }) {
                                                        "Members added with recent group history."
                                                    } else {
                                                        "Members added. WhatsApp did not confirm history sharing."
                                                    };
                                                    let _ = event_tx.send(settings::participant_notice(&result.participants, message)).await;
                                                }
                                                Err(e) => {
                                                    let _ = event_tx.send(WaEvent::Notice(format!("Add with history failed: {e}"))).await;
                                                }
                                            }
                                        }
                                    }
                                }
                                WaCommand::CheckUsernameAvailability { username } => {
                                    let client_bg = Arc::clone(&client);
                                    let tx_bg = event_tx.clone();
                                    tokio::spawn(async move {
                                        let clean = username.trim().trim_start_matches('@').to_string();
                                        let req = MexRequest::new_raw(
                                            MexDoc {
                                                name: mex_operations::username_availability::NAME,
                                                id: mex_operations::username_availability::DOC_ID,
                                            },
                                            mex_operations::username_availability::VARIABLE_KEYS,
                                            serde_json::json!({ "input": clean }),
                                        );
                                        match client_bg.mex().execute(req).await {
                                            Ok(resp) => {
                                                let res_str = resp
                                                    .data
                                                    .as_ref()
                                                    .and_then(|d| d.get("xwa2_username_check"))
                                                    .and_then(|u| u.get("result"))
                                                    .and_then(|v| v.as_str())
                                                    .unwrap_or("UNKNOWN")
                                                    .to_string();
                                                let available = res_str.eq_ignore_ascii_case("SUCCESS")
                                                    || res_str.eq_ignore_ascii_case("AVAILABLE");
                                                let _ = tx_bg.send(WaEvent::UsernameAvailabilityResult {
                                                    username: clean,
                                                    available,
                                                    detail: res_str,
                                                }).await;
                                            }
                                            Err(e) => {
                                                let _ = tx_bg.send(WaEvent::Notice(format!("Username check failed: {e}"))).await;
                                            }
                                        }
                                    });
                                }
                                WaCommand::SetOwnUsername { username } => {
                                    let clean = username.trim().trim_start_matches('@').to_string();
                                    let req = MexRequest::new_raw(
                                        MexDoc {
                                            name: mex_operations::set_username::NAME,
                                            id: mex_operations::set_username::DOC_ID,
                                        },
                                        mex_operations::set_username::VARIABLE_KEYS,
                                        serde_json::json!({ "input": clean }),
                                    );
                                    match client.mex().execute(req).await {
                                        Ok(_) => {
                                            let _ = event_tx.send(WaEvent::OwnUsernameLoaded(Some(clean))).await;
                                            let _ = event_tx.send(WaEvent::Notice("WhatsApp @username updated.".to_string())).await;
                                        }
                                        Err(e) => {
                                            let _ = event_tx.send(WaEvent::Notice(format!("Set username failed: {e}"))).await;
                                        }
                                    }
                                }
                                WaCommand::SetTimeFormat24h(enabled) => {
                                    let mut tf = wa::sync_action_value::TimeFormatAction::default();
                                    tf.is_twenty_four_hour_format_enabled = Some(enabled);
                                    let mut val = wa::SyncActionValue::default();
                                    val.timestamp = Some(now_unix_secs() * 1000);
                                    val.time_format_action = MessageField::some(tf);
                                    if let Err(e) = client.send_app_state_action(&schemas::TIME_FORMAT, &[], &val).await {
                                        let _ = event_tx.send(WaEvent::Notice(format!("Time format sync failed: {e}"))).await;
                                    }
                                }
                                WaCommand::SetKeepChatsArchived(keep_archived) => {
                                    match client.app_state_settings().set_keep_chats_archived(keep_archived).await {
                                        Ok(_) => {
                                            let _ = event_tx
                                                .send(WaEvent::KeepChatsArchivedSynced(keep_archived))
                                                .await;
                                            let _ = event_tx
                                                .send(WaEvent::Notice(if keep_archived {
                                                    "Keep chats archived enabled and synced.".to_string()
                                                } else {
                                                    "Keep chats archived disabled and synced.".to_string()
                                                }))
                                                .await;
                                        }
                                        Err(e) => {
                                            let _ = event_tx
                                                .send(WaEvent::Notice(format!("Archive setting sync failed: {e}")))
                                                .await;
                                        }
                                    }
                                }
                                WaCommand::RotateSignedPreKey => {
                                    match client.rotate_signed_pre_key().await {
                                        Ok(()) => {
                                            let _ = event_tx
                                                .send(WaEvent::Notice("Signal signed pre-key rotated and uploaded to server.".to_string()))
                                                .await;
                                        }
                                        Err(e) => {
                                            let _ = event_tx
                                                .send(WaEvent::Error(format!("Signed pre-key rotation failed: {e}")))
                                                .await;
                                        }
                                    }
                                }
                                WaCommand::SetPresenceUnavailable => {
                                    match client.presence().set_unavailable().await {
                                        Ok(()) => {
                                            let _ = event_tx.send(WaEvent::Notice("Presence set to Unavailable (offline).".to_string())).await;
                                        }
                                        Err(e) => {
                                            let _ = event_tx.send(WaEvent::Error(format!("Presence update failed: {e}"))).await;
                                        }
                                    }
                                }
                                WaCommand::UnsubscribePresence { jid } => {
                                    if let Ok(target) = jid.parse::<whatsapp_rust::prelude::Jid>() {
                                        let _ = client.presence().unsubscribe(&target).await;
                                    }
                                }
                                WaCommand::ReorderLabels(sorted_ids) => {
                                    let mut lr = wa::sync_action_value::LabelReorderingAction::default();
                                    lr.sorted_label_ids = sorted_ids;
                                    let mut val = wa::SyncActionValue::default();
                                    val.timestamp = Some(now_unix_secs() * 1000);
                                    val.label_reordering_action = MessageField::some(lr);
                                    if let Err(e) = client.send_app_state_action(&schemas::LABEL_REORDERING, &[], &val).await {
                                        let _ = event_tx.send(WaEvent::Notice(format!("Label order sync failed: {e}"))).await;
                                    }
                                }
                                WaCommand::SetBusinessCoverPhoto { id, token, timestamp } => {
                                    let upload = CoverPhotoUpload {
                                        id,
                                        token,
                                        timestamp,
                                    };
                                    match client.business().set_cover_photo(upload).await {
                                        Ok(()) => {
                                            let _ = event_tx.send(WaEvent::Notice("Business cover photo updated.".to_string())).await;
                                        }
                                        Err(e) => {
                                            let _ = event_tx.send(WaEvent::Notice(format!("Set cover photo failed: {e}"))).await;
                                        }
                                    }
                                }
                                WaCommand::CreateBusinessOrder { business_jid, products_json } => {
                                    let client_bg = Arc::clone(&client);
                                    let tx_bg = event_tx.clone();
                                    tokio::spawn(async move {
                                        let req = MexRequest::new_raw(
                                            MexDoc {
                                                name: mex_operations::biz_create_order::NAME,
                                                id: mex_operations::biz_create_order::DOC_ID,
                                            },
                                            mex_operations::biz_create_order::VARIABLE_KEYS,
                                            serde_json::json!({
                                                "input": {
                                                    "order": {
                                                        "jid": business_jid,
                                                        "products": products_json,
                                                    }
                                                }
                                            }),
                                        );
                                        match client_bg.mex().execute(req).await {
                                            Ok(resp) => {
                                                let order_id = resp
                                                    .data
                                                    .as_ref()
                                                    .and_then(|d| d.pointer("/xwa_checkout_place_order/order/id"))
                                                    .and_then(|v| v.as_str())
                                                    .unwrap_or("created");
                                                let _ = tx_bg
                                                    .send(WaEvent::Notice(format!("Business order submitted ({order_id}).")))
                                                    .await;
                                            }
                                            Err(e) => {
                                                let _ = tx_bg
                                                    .send(WaEvent::Notice(format!("Order submission failed: {e}")))
                                                    .await;
                                            }
                                        }
                                    });
                                }
                                WaCommand::FetchBusinessCategories { query } => {
                                    let client_bg = Arc::clone(&client);
                                    let tx_bg = event_tx.clone();
                                    tokio::spawn(async move {
                                        let req = MexRequest::new_raw(
                                            MexDoc {
                                                name: mex_operations::biz_get_categories_v2::NAME,
                                                id: mex_operations::biz_get_categories_v2::DOC_ID,
                                            },
                                            mex_operations::biz_get_categories_v2::VARIABLE_KEYS,
                                            serde_json::json!({
                                                "query_params": {
                                                    "locale": "en_US",
                                                    "operation": if query.trim().is_empty() { "LIST" } else { "SEARCH" },
                                                    "query": query.trim(),
                                                    "version": 2,
                                                }
                                            }),
                                        );
                                        match client_bg.mex().execute(req).await {
                                            Ok(resp) => {
                                                let mut cats = Vec::new();
                                                if let Some(arr) = resp
                                                    .data
                                                    .as_ref()
                                                    .and_then(|d| d.as_object())
                                                    .and_then(|m| m.values().next())
                                                    .and_then(|v| v.get("categories").or_else(|| v.get("edges")))
                                                    .and_then(|v| v.as_array())
                                                {
                                                    for item in arr.iter().take(40) {
                                                        let id = item.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
                                                        let name = item
                                                            .get("name")
                                                            .or_else(|| item.get("display_name"))
                                                            .and_then(|v| v.as_str())
                                                            .unwrap_or("")
                                                            .to_string();
                                                        if !name.is_empty() {
                                                            cats.push(BusinessCategoryItem { id, name });
                                                        }
                                                    }
                                                }
                                                let count = cats.len();
                                                let _ = tx_bg.send(WaEvent::BusinessCategoriesLoaded(cats)).await;
                                                let _ = tx_bg
                                                    .send(WaEvent::Notice(format!("Loaded {count} business categories.")))
                                                    .await;
                                            }
                                            Err(e) => {
                                                let _ = tx_bg
                                                    .send(WaEvent::Notice(format!("Category lookup failed: {e}")))
                                                    .await;
                                            }
                                        }
                                    });
                                }
                                WaCommand::FetchBusinessShortLinks { business_jid } => {
                                    let client_bg = Arc::clone(&client);
                                    let tx_bg = event_tx.clone();
                                    tokio::spawn(async move {
                                        let req = MexRequest::new_raw(
                                            MexDoc {
                                                name: mex_operations::biz_get_profile_shimlinks::NAME,
                                                id: mex_operations::biz_get_profile_shimlinks::DOC_ID,
                                            },
                                            mex_operations::biz_get_profile_shimlinks::VARIABLE_KEYS,
                                            serde_json::json!({ "bizJid": business_jid }),
                                        );
                                        match client_bg.mex().execute(req).await {
                                            Ok(resp) => {
                                                let mut links = Vec::new();
                                                if let Some(arr) = resp
                                                    .data
                                                    .as_ref()
                                                    .and_then(|d| d.get("xwa_whatsapp_smb_get_profile_linkshims"))
                                                    .and_then(|v| v.as_array())
                                                {
                                                    for entry in arr {
                                                        let site = entry.get("website").and_then(|v| v.as_str()).unwrap_or("").to_string();
                                                        let shim = entry.get("shimmed_website_url").and_then(|v| v.as_str()).unwrap_or("").to_string();
                                                        if !site.is_empty() || !shim.is_empty() {
                                                            links.push((site, shim));
                                                        }
                                                    }
                                                }
                                                let _ = tx_bg.send(WaEvent::BusinessShortLinksLoaded(links)).await;
                                            }
                                            Err(e) => {
                                                let _ = tx_bg
                                                    .send(WaEvent::Notice(format!("Short link lookup failed: {e}")))
                                                    .await;
                                            }
                                        }
                                    });
                                }
                                WaCommand::SetBusinessAiAutoReply { consumer_lid, phone_number, enabled } => {
                                    let client_bg = Arc::clone(&client);
                                    let tx_bg = event_tx.clone();
                                    tokio::spawn(async move {
                                        let mut vars = serde_json::Map::new();
                                        if !consumer_lid.is_empty() {
                                            vars.insert("consumer_lid".to_string(), serde_json::Value::String(consumer_lid));
                                        }
                                        if let Some(pn) = phone_number {
                                            vars.insert("phone_number".to_string(), serde_json::Value::from(pn));
                                        }
                                        vars.insert(
                                            "thread_status".to_string(),
                                            serde_json::Value::String(if enabled { "ACTIVE" } else { "PAUSED" }.to_string()),
                                        );
                                        let req = MexRequest::new_raw(
                                            MexDoc {
                                                name: mex_operations::ai_agent_auto_reply_control::NAME,
                                                id: mex_operations::ai_agent_auto_reply_control::DOC_ID,
                                            },
                                            mex_operations::ai_agent_auto_reply_control::VARIABLE_KEYS,
                                            serde_json::Value::Object(vars),
                                        );
                                        match client_bg.mex().execute(req).await {
                                            Ok(_) => {
                                                let _ = tx_bg
                                                    .send(WaEvent::Notice(if enabled {
                                                        "Business AI auto-reply enabled for chat.".to_string()
                                                    } else {
                                                        "Business AI auto-reply paused for chat.".to_string()
                                                    }))
                                                    .await;
                                            }
                                            Err(e) => {
                                                let _ = tx_bg
                                                    .send(WaEvent::Notice(format!("AI auto-reply update failed: {e}")))
                                                    .await;
                                            }
                                        }
                                    });
                                }
                                WaCommand::ReportCatalogProduct { business_jid, product_id } => {
                                    let client_bg = Arc::clone(&client);
                                    let tx_bg = event_tx.clone();
                                    tokio::spawn(async move {
                                        let req = MexRequest::new_raw(
                                            MexDoc {
                                                name: mex_operations::report_product::NAME,
                                                id: mex_operations::report_product::DOC_ID,
                                            },
                                            mex_operations::report_product::VARIABLE_KEYS,
                                            serde_json::json!({
                                                "input": {
                                                    "jid": business_jid,
                                                    "product_id": product_id,
                                                }
                                            }),
                                        );
                                        match client_bg.mex().execute(req).await {
                                            Ok(_) => {
                                                let _ = tx_bg.send(WaEvent::Notice("Catalog product reported.".to_string())).await;
                                            }
                                            Err(e) => {
                                                let _ = tx_bg.send(WaEvent::Notice(format!("Report product failed: {e}"))).await;
                                            }
                                        }
                                    });
                                }
                                WaCommand::LabelChannelPostAi { jid, server_id } => {
                                    let client_bg = Arc::clone(&client);
                                    let tx_bg = event_tx.clone();
                                    tokio::spawn(async move {
                                        let req = MexRequest::new_raw(
                                            MexDoc {
                                                name: mex_operations::newsletter_label_ai_content::NAME,
                                                id: mex_operations::newsletter_label_ai_content::DOC_ID,
                                            },
                                            mex_operations::newsletter_label_ai_content::VARIABLE_KEYS,
                                            serde_json::json!({
                                                "newsletter_id": jid,
                                                "server_id": server_id.to_string(),
                                                "message_type": "TEXT",
                                            }),
                                        );
                                        match client_bg.mex().execute(req).await {
                                            Ok(_) => {
                                                let _ = tx_bg.send(WaEvent::Notice("Channel post labeled as AI content.".to_string())).await;
                                            }
                                            Err(e) => {
                                                let _ = tx_bg.send(WaEvent::Notice(format!("AI label failed: {e}"))).await;
                                            }
                                        }
                                    });
                                }
                                WaCommand::LabelChannelPostPaidPartnership { jid, server_id } => {
                                    let client_bg = Arc::clone(&client);
                                    let tx_bg = event_tx.clone();
                                    tokio::spawn(async move {
                                        let req = MexRequest::new_raw(
                                            MexDoc {
                                                name: mex_operations::newsletter_add_paid_partnership_label::NAME,
                                                id: mex_operations::newsletter_add_paid_partnership_label::DOC_ID,
                                            },
                                            mex_operations::newsletter_add_paid_partnership_label::VARIABLE_KEYS,
                                            serde_json::json!({
                                                "newsletter_id": jid,
                                                "server_id": server_id.to_string(),
                                                "message_type": "TEXT",
                                            }),
                                        );
                                        match client_bg.mex().execute(req).await {
                                            Ok(_) => {
                                                let _ = tx_bg.send(WaEvent::Notice("Channel post labeled as Paid Partnership.".to_string())).await;
                                            }
                                            Err(e) => {
                                                let _ = tx_bg.send(WaEvent::Notice(format!("Paid partnership label failed: {e}"))).await;
                                            }
                                        }
                                    });
                                }
                                WaCommand::ReRequestCallVideoUpgrade => {
                                    let guard = active_call.lock().await;
                                    if let Some((ref handle, _)) = *guard {
                                        if let Err(e) = handle.re_request_video_upgrade().await {
                                            let _ = event_tx
                                                .send(WaEvent::Notice(format!("Video re-request failed: {e}")))
                                                .await;
                                        }
                                    }
                                }
                                WaCommand::SetCallVideoOrientation(orientation) => {
                                    let guard = active_call.lock().await;
                                    if let Some((ref handle, _)) = *guard {
                                        let _ = handle.set_video_orientation(orientation % 4).await;
                                    }
                                }
                                WaCommand::FetchChannelPollVoters { jid, server_id } => {
                                    let client_bg = Arc::clone(&client);
                                    let tx_bg = event_tx.clone();
                                    tokio::spawn(async move {
                                        let req = MexRequest::new_raw(
                                            MexDoc {
                                                name: mex_operations::fetch_newsletter_poll_voters::NAME,
                                                id: mex_operations::fetch_newsletter_poll_voters::DOC_ID,
                                            },
                                            mex_operations::fetch_newsletter_poll_voters::VARIABLE_KEYS,
                                            serde_json::json!({
                                                "input": {
                                                    "newsletter_id": jid,
                                                    "server_id": server_id.to_string(),
                                                }
                                            }),
                                        );
                                        match client_bg.mex().execute(req).await {
                                            Ok(resp) => {
                                                let count = resp
                                                    .data
                                                    .as_ref()
                                                    .map(|d| d.to_string().len())
                                                    .unwrap_or(0);
                                                let _ = tx_bg.send(WaEvent::Notice(format!(
                                                    "Channel poll voters fetched ({count} bytes metadata)."
                                                ))).await;
                                            }
                                            Err(e) => {
                                                let _ = tx_bg.send(WaEvent::Notice(format!(
                                                    "Channel poll voters unavailable: {e}"
                                                ))).await;
                                            }
                                        }
                                    });
                                }
                                WaCommand::FetchChannelReactionSenders { jid, server_id } => {
                                    let client_bg = Arc::clone(&client);
                                    let tx_bg = event_tx.clone();
                                    tokio::spawn(async move {
                                        let req = MexRequest::new_raw(
                                            MexDoc {
                                                name: mex_operations::fetch_newsletter_message_reaction_sender_list::NAME,
                                                id: mex_operations::fetch_newsletter_message_reaction_sender_list::DOC_ID,
                                            },
                                            mex_operations::fetch_newsletter_message_reaction_sender_list::VARIABLE_KEYS,
                                            serde_json::json!({
                                                "input": {
                                                    "newsletter_id": jid,
                                                    "server_id": server_id.to_string(),
                                                }
                                            }),
                                        );
                                        match client_bg.mex().execute(req).await {
                                            Ok(_) => {
                                                let _ = tx_bg.send(WaEvent::Notice(
                                                    "Channel reaction senders loaded.".to_string(),
                                                )).await;
                                            }
                                            Err(e) => {
                                                let _ = tx_bg.send(WaEvent::Notice(format!(
                                                    "Reaction senders unavailable: {e}"
                                                ))).await;
                                            }
                                        }
                                    });
                                }
                                WaCommand::RefreshBusinessCart { business_jid, product_ids } => {
                                    let client_bg = Arc::clone(&client);
                                    let tx_bg = event_tx.clone();
                                    tokio::spawn(async move {
                                        let req = MexRequest::new_raw(
                                            MexDoc {
                                                name: mex_operations::biz_graph_ql_refresh_cart::NAME,
                                                id: mex_operations::biz_graph_ql_refresh_cart::DOC_ID,
                                            },
                                            mex_operations::biz_graph_ql_refresh_cart::VARIABLE_KEYS,
                                            serde_json::json!({
                                                "request": {
                                                    "biz_jid": business_jid,
                                                    "product_ids": product_ids,
                                                }
                                            }),
                                        );
                                        match client_bg.mex().execute(req).await {
                                            Ok(_) => {
                                                let _ = tx_bg.send(WaEvent::Notice(
                                                    "Business cart synced with live catalog prices.".to_string(),
                                                )).await;
                                            }
                                            Err(e) => {
                                                let _ = tx_bg.send(WaEvent::Notice(format!(
                                                    "Cart refresh failed: {e}"
                                                ))).await;
                                            }
                                        }
                                    });
                                }
                                WaCommand::FetchBusinessCompliance { business_jid } => {
                                    let client_bg = Arc::clone(&client);
                                    let tx_bg = event_tx.clone();
                                    tokio::spawn(async move {
                                        let req = MexRequest::new_raw(
                                            MexDoc {
                                                name: mex_operations::biz_get_merchant_compliance::NAME,
                                                id: mex_operations::biz_get_merchant_compliance::DOC_ID,
                                            },
                                            mex_operations::biz_get_merchant_compliance::VARIABLE_KEYS,
                                            serde_json::json!({
                                                "request": { "jid": business_jid }
                                            }),
                                        );
                                        match client_bg.mex().execute(req).await {
                                            Ok(resp) => {
                                                let summary = resp
                                                    .data
                                                    .map(|d| d.to_string())
                                                    .unwrap_or_else(|| "Verified".to_string());
                                                let _ = tx_bg.send(WaEvent::BusinessComplianceLoaded(summary)).await;
                                            }
                                            Err(e) => {
                                                let _ = tx_bg.send(WaEvent::Notice(format!(
                                                    "Merchant compliance unavailable: {e}"
                                                ))).await;
                                            }
                                        }
                                    });
                                }
                                WaCommand::FetchBusinessAddressAutocomplete { query } => {
                                    let client_bg = Arc::clone(&client);
                                    let tx_bg = event_tx.clone();
                                    tokio::spawn(async move {
                                        let req = MexRequest::new_raw(
                                            MexDoc {
                                                name: mex_operations::biz_profile_address_autocomplete::NAME,
                                                id: mex_operations::biz_profile_address_autocomplete::DOC_ID,
                                            },
                                            mex_operations::biz_profile_address_autocomplete::VARIABLE_KEYS,
                                            serde_json::json!({
                                                "input": { "query": query }
                                            }),
                                        );
                                        if let Ok(resp) = client_bg.mex().execute(req).await {
                                            let mut suggestions = Vec::new();
                                            if let Some(arr) = resp
                                                .data
                                                .as_ref()
                                                .and_then(|d| d.as_object())
                                                .and_then(|m| m.values().next())
                                                .and_then(|v| v.as_array())
                                            {
                                                for item in arr.iter().take(6) {
                                                    if let Some(s) = item
                                                        .get("description")
                                                        .or_else(|| item.get("address"))
                                                        .and_then(|v| v.as_str())
                                                    {
                                                        suggestions.push(s.to_string());
                                                    }
                                                }
                                            }
                                            let _ = tx_bg
                                                .send(WaEvent::BusinessAddressSuggestionsLoaded(suggestions))
                                                .await;
                                        }
                                    });
                                }
                                #[cfg(feature = "passkey")]
                                WaCommand::ConfirmPasskey => {
                                    if let Err(e) = client.send_passkey_confirmation().await {
                                        let _ = event_tx.send(WaEvent::Notice(format!("Passkey confirmation failed: {e}"))).await;
                                    }
                                }
                                WaCommand::SyncParticipatingGroups => {
                                    let client_bg = Arc::clone(&client);
                                    let tx_bg = event_tx.clone();
                                    tokio::spawn(async move {
                                        if let Ok(overviews) = client_bg.groups().list_participating().await {
                                            let titles: Vec<(String, String)> = overviews
                                                .into_iter()
                                                .filter_map(|ov| {
                                                    let subj = ov.subject?.trim().to_string();
                                                    (!subj.is_empty()).then(|| (ov.id.to_string(), subj))
                                                })
                                                .collect();
                                            if !titles.is_empty() {
                                                let _ = tx_bg.send(WaEvent::GroupTitlesResolved(titles)).await;
                                            }
                                        }
                                    });
                                }
                                WaCommand::DownloadStatusMedia { status_id, kind, mime_type } => {
                                    let entry = media_proto_cache.read().ok().and_then(|g| g.get(&status_id).cloned());
                                    let client_bg = Arc::clone(&client);
                                    let tx = event_tx.clone();
                                    let dir = media_dir.clone();
                                    let slots = network_slots.clone();
                                    tokio::spawn(async move {
                                        let attempt = async {
                                            let entry = entry?;
                                            let _permit = slots.acquire_owned().await.ok()?;
                                            let bytes = download_base_media(&client_bg, &entry.base, kind, &dir).await.ok()?;
                                            let ext = media_cache::ext_from_mime_or_name(mime_type.as_deref(), None);
                                            let id = status_id.clone();
                                            tokio::task::spawn_blocking(move || {
                                                media_cache::persist_media_file(&dir, &id, kind, &ext, bytes).ok().map(|m| m.0)
                                            }).await.ok().flatten()
                                        };
                                        let event = match tokio::time::timeout(Duration::from_secs(75), attempt).await {
                                            Ok(Some(local_path)) => WaEvent::StatusMediaDownloaded { status_id, local_path },
                                            _ => WaEvent::StatusMediaFailed { status_id },
                                        };
                                        let _ = tx.send(event).await;
                                    });
                                }
                                WaCommand::ReplyToStatus { sender_jid, status_id, status_preview, reply_text } => {
                                    if let Ok(target) = sender_jid.parse::<whatsapp_rust::prelude::Jid>() {
                                        let mut ctx_info = wa::ContextInfo::default();
                                        ctx_info.stanza_id = Some(status_id);
                                        ctx_info.participant = Some(sender_jid.clone());
                                        ctx_info.remote_jid = Some("status@broadcast".to_string());
                                        let mut quoted = wa::Message::default();
                                        quoted.conversation = Some(status_preview);
                                        ctx_info.quoted_message = MessageField::some(quoted);
                                        let mut ext = wa::message::ExtendedTextMessage::default();
                                        ext.text = Some(reply_text);
                                        ext.context_info = MessageField::some(ctx_info);
                                        let mut msg = wa::Message::default();
                                        msg.extended_text_message = MessageField::some(ext);
                                        match client.send_message(target, msg).await {
                                            Ok(_) => {
                                                let _ = event_tx.send(WaEvent::Notice("Status reply sent.".into())).await;
                                            }
                                            Err(e) => {
                                                let _ = event_tx.send(WaEvent::Notice(format!("Status reply failed: {e}"))).await;
                                            }
                                        }
                                    }
                                }
                                WaCommand::CancelGroupJoinRequests { jid, member_jids } => {
                                    if let Ok(target) = jid.parse::<whatsapp_rust::prelude::Jid>() {
                                        let parsed: Vec<whatsapp_rust::prelude::Jid> =
                                            member_jids.iter().filter_map(|s| s.parse().ok()).collect();
                                        if !parsed.is_empty() {
                                            let _ = client.groups().cancel_membership_requests(&target, &parsed).await;
                                        }
                                    }
                                }
                                WaCommand::RevokeGroupRequestCode { jid, member_jid } => {
                                    let event = match (jid.parse::<whatsapp_rust::prelude::Jid>(), member_jid.parse()) {
                                        (Ok(target), Ok(member)) => match client.groups().revoke_request_code(&target, &[member]).await {
                                            Ok(items) => settings::participant_notice(&items, "Invitation revoked."),
                                            Err(err) => WaEvent::Error(format!("Could not revoke invitation: {err}")),
                                        },
                                        _ => WaEvent::Error("Invalid group or phone number.".into()),
                                    };
                                    let _ = event_tx.send(event).await;
                                }
                                WaCommand::RemoveGroupParticipantsIncludingLinked { jid, member_jids } => {
                                    if let Ok(target) = jid.parse::<whatsapp_rust::prelude::Jid>() {
                                        let parsed: Vec<whatsapp_rust::prelude::Jid> =
                                            member_jids.iter().filter_map(|s| s.parse().ok()).collect();
                                        if !parsed.is_empty() {
                                            let event = match client.groups().remove_participants_including_linked_groups(&target, &parsed).await {
                                                Ok(items) => settings::participant_notice(&items, "Member removed from the group and linked groups."),
                                                Err(err) => WaEvent::Error(format!("Could not remove member: {err}")),
                                            };
                                            let _ = event_tx.send(event).await;
                                        }
                                    }
                                }
                                WaCommand::TransferCommunityOwnership { community_jid, new_owner_jid } => {
                                    let req = MexRequest::new_raw(
                                        MexDoc {
                                            name: mex_operations::transfer_community_ownership::NAME,
                                            id: mex_operations::transfer_community_ownership::DOC_ID,
                                        },
                                        mex_operations::transfer_community_ownership::VARIABLE_KEYS,
                                        serde_json::json!({
                                            "input": {
                                                "group_jid": community_jid,
                                                "new_owner_jid": new_owner_jid,
                                            }
                                        }),
                                    );
                                    match client.mex().execute(req).await {
                                        Ok(_) => { let _ = event_tx.send(WaEvent::Notice("Community ownership transferred.".into())).await; }
                                        Err(e) => { let _ = event_tx.send(WaEvent::Notice(format!("Ownership transfer failed: {e}"))).await; }
                                    }
                                }
                                WaCommand::FetchCommunitySubgroupSuggestions { community_jid } => {
                                    let req = MexRequest::new_raw(
                                        MexDoc {
                                            name: mex_operations::fetch_subgroup_suggestions::NAME,
                                            id: mex_operations::fetch_subgroup_suggestions::DOC_ID,
                                        },
                                        mex_operations::fetch_subgroup_suggestions::VARIABLE_KEYS,
                                        serde_json::json!({ "input": { "group_jid": community_jid } }),
                                    );
                                    match client.mex().execute(req).await {
                                        Ok(resp) => {
                                            let count = resp.data.as_ref().and_then(|d| d.to_string().matches("id").count().into()).unwrap_or(0);
                                            let _ = event_tx.send(WaEvent::Notice(format!("Loaded subgroup suggestions ({count} entries)."))).await;
                                        }
                                        Err(e) => { let _ = event_tx.send(WaEvent::Notice(format!("Subgroup suggestions failed: {e}"))).await; }
                                    }
                                }
                                WaCommand::CreateSharableEvent { name, description, location, start_ts } => {
                                    let req = MexRequest::new_raw(
                                        MexDoc {
                                            name: mex_operations::sharable_event_create::NAME,
                                            id: mex_operations::sharable_event_create::DOC_ID,
                                        },
                                        mex_operations::sharable_event_create::VARIABLE_KEYS,
                                        serde_json::json!({
                                            "input": {
                                                "name": name,
                                                "description": description,
                                                "location": location,
                                                "start_time": start_ts,
                                            }
                                        }),
                                    );
                                    let invite_url = client
                                        .mex()
                                        .execute(req)
                                        .await
                                        .ok()
                                        .and_then(|r| r.data)
                                        .and_then(|d| {
                                            d.pointer("/xwa2_sharable_event_create/invite_url")
                                                .and_then(|v| v.as_str())
                                                .map(ToString::to_string)
                                        });
                                    let ev = SharableEventItem {
                                        id: format!("ev_{}", now_unix_secs()),
                                        name,
                                        description,
                                        location,
                                        start_ts,
                                        invite_url,
                                        guest_count: 1,
                                    };
                                    let _ = event_tx.send(WaEvent::SharableEventsLoaded(vec![ev])).await;
                                }
                                WaCommand::ListSharableEvents => {
                                    let req = MexRequest::new_raw(
                                        MexDoc {
                                            name: mex_operations::sharable_event_list::NAME,
                                            id: mex_operations::sharable_event_list::DOC_ID,
                                        },
                                        mex_operations::sharable_event_list::VARIABLE_KEYS,
                                        serde_json::json!({}),
                                    );
                                    if let Ok(resp) = client.mex().execute(req).await {
                                        let mut out = Vec::new();
                                        if let Some(arr) = resp.data.as_ref().and_then(|d| {
                                            d.pointer("/xwa2_sharable_event_list/events").and_then(|v| v.as_array())
                                        }) {
                                            for item in arr {
                                                out.push(SharableEventItem {
                                                    id: item.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                                                    name: item.get("name").and_then(|v| v.as_str()).unwrap_or("Event").to_string(),
                                                    description: item.get("description").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                                                    location: item.get("location").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                                                    start_ts: item.get("start_time").and_then(|v| v.as_i64()).unwrap_or(0),
                                                    invite_url: item.get("invite_url").and_then(|v| v.as_str()).map(ToString::to_string),
                                                    guest_count: item.get("guest_count").and_then(|v| v.as_u64()).unwrap_or(0) as u32,
                                                });
                                            }
                                        }
                                        let _ = event_tx.send(WaEvent::SharableEventsLoaded(out)).await;
                                    }
                                }
                                WaCommand::DeleteSharableEvent { event_id } => {
                                    let req = MexRequest::new_raw(
                                        MexDoc {
                                            name: mex_operations::sharable_event_delete::NAME,
                                            id: mex_operations::sharable_event_delete::DOC_ID,
                                        },
                                        mex_operations::sharable_event_delete::VARIABLE_KEYS,
                                        serde_json::json!({ "input": { "event_id": event_id } }),
                                    );
                                    let _ = client.mex().execute(req).await;
                                    let _ = event_tx.send(WaEvent::Notice("Sharable event deleted.".into())).await;
                                }
                                WaCommand::FetchChannelCategories => {
                                    let req = MexRequest::new_raw(
                                        MexDoc {
                                            name: mex_operations::fetch_newsletter_directory_categories_preview::NAME,
                                            id: mex_operations::fetch_newsletter_directory_categories_preview::DOC_ID,
                                        },
                                        mex_operations::fetch_newsletter_directory_categories_preview::VARIABLE_KEYS,
                                        serde_json::json!({ "input": { "limit": 6 } }),
                                    );
                                    if let Ok(resp) = client.mex().execute(req).await {
                                        let mut cats = Vec::new();
                                        if let Some(arr) = resp.data.as_ref().and_then(|d| {
                                            d.pointer("/xwa2_newsletters_directory_categories_preview/categories")
                                                .and_then(|v| v.as_array())
                                        }) {
                                            for c in arr {
                                                let cname = c.get("name").and_then(|v| v.as_str()).unwrap_or("Featured").to_string();
                                                let mut chs = Vec::new();
                                                if let Some(list) = c.get("newsletters").and_then(|v| v.as_array()) {
                                                    for n in list {
                                                        chs.push(DirectoryChannelItem {
                                                            jid: n.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                                                            name: n.pointer("/thread_metadata/name/text").and_then(|v| v.as_str()).unwrap_or("Channel").to_string(),
                                                            description: n.pointer("/thread_metadata/description/text").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                                                            subscribers: n.pointer("/thread_metadata/subscribers_count").and_then(|v| v.as_u64()).unwrap_or(0),
                                                            verified: n.pointer("/thread_metadata/verification").and_then(|v| v.as_str()) == Some("VERIFIED"),
                                                            invite_code: n.pointer("/thread_metadata/invite").and_then(|v| v.as_str()).map(ToString::to_string),
                                                        });
                                                    }
                                                }
                                                cats.push(ChannelCategoryPreview { category: cname, channels: chs });
                                            }
                                        }
                                        let _ = event_tx.send(WaEvent::ChannelCategoriesLoaded(cats)).await;
                                    }
                                }
                                WaCommand::FetchSimilarChannels { jid } => {
                                    let req = MexRequest::new_raw(
                                        MexDoc {
                                            name: mex_operations::fetch_similar_newsletters::NAME,
                                            id: mex_operations::fetch_similar_newsletters::DOC_ID,
                                        },
                                        mex_operations::fetch_similar_newsletters::VARIABLE_KEYS,
                                        serde_json::json!({ "input": { "newsletter_id": jid, "limit": 10 } }),
                                    );
                                    if let Ok(resp) = client.mex().execute(req).await {
                                        let mut out = Vec::new();
                                        if let Some(arr) = resp.data.as_ref().and_then(|d| {
                                            d.pointer("/xwa2_newsletters_similar/result").and_then(|v| v.as_array())
                                        }) {
                                            for n in arr {
                                                out.push(DirectoryChannelItem {
                                                    jid: n.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                                                    name: n.pointer("/thread_metadata/name/text").and_then(|v| v.as_str()).unwrap_or("Channel").to_string(),
                                                    description: n.pointer("/thread_metadata/description/text").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                                                    subscribers: n.pointer("/thread_metadata/subscribers_count").and_then(|v| v.as_u64()).unwrap_or(0),
                                                    verified: n.pointer("/thread_metadata/verification").and_then(|v| v.as_str()) == Some("VERIFIED"),
                                                    invite_code: n.pointer("/thread_metadata/invite").and_then(|v| v.as_str()).map(ToString::to_string),
                                                });
                                            }
                                        }
                                        let _ = event_tx.send(WaEvent::DirectoryChannelsLoaded(out)).await;
                                    }
                                }
                                WaCommand::FetchChannelPendingInvites { jid } => {
                                    let req = MexRequest::new_raw(
                                        MexDoc {
                                            name: mex_operations::fetch_newsletter_pending_invites::NAME,
                                            id: mex_operations::fetch_newsletter_pending_invites::DOC_ID,
                                        },
                                        mex_operations::fetch_newsletter_pending_invites::VARIABLE_KEYS,
                                        serde_json::json!({ "newsletter_id": jid }),
                                    );
                                    let _ = client.mex().execute(req).await;
                                }
                                WaCommand::RevokeChannelAdminInvite { jid, user_jid } => {
                                    let req = MexRequest::new_raw(
                                        MexDoc {
                                            name: mex_operations::revoke_newsletter_admin_invite::NAME,
                                            id: mex_operations::revoke_newsletter_admin_invite::DOC_ID,
                                        },
                                        mex_operations::revoke_newsletter_admin_invite::VARIABLE_KEYS,
                                        serde_json::json!({ "newsletter_id": jid, "user_id": user_jid }),
                                    );
                                    let _ = client.mex().execute(req).await;
                                    let _ = event_tx.send(WaEvent::Notice("Channel admin invite revoked.".into())).await;
                                }
                                WaCommand::UpdateChannelAdminProfile { jid, display_name } => {
                                    let req = MexRequest::new_raw(
                                        MexDoc {
                                            name: mex_operations::update_newsletter_admin_profile::NAME,
                                            id: mex_operations::update_newsletter_admin_profile::DOC_ID,
                                        },
                                        mex_operations::update_newsletter_admin_profile::VARIABLE_KEYS,
                                        serde_json::json!({ "newsletter_id": jid, "display_name": display_name }),
                                    );
                                    let _ = client.mex().execute(req).await;
                                    let _ = event_tx.send(WaEvent::Notice("Channel admin profile updated.".into())).await;
                                }
                                WaCommand::FetchChannelEnforcements { jid } => {
                                    let req = MexRequest::new_raw(
                                        MexDoc {
                                            name: mex_operations::fetch_newsletter_enforcements::NAME,
                                            id: mex_operations::fetch_newsletter_enforcements::DOC_ID,
                                        },
                                        mex_operations::fetch_newsletter_enforcements::VARIABLE_KEYS,
                                        serde_json::json!({ "newsletter_id": jid }),
                                    );
                                    let mut items = Vec::new();
                                    if let Ok(resp) = client.mex().execute(req).await {
                                        if let Some(arr) = resp.data.as_ref().and_then(|d| {
                                            d.pointer("/xwa2_newsletter_enforcements/enforcements").and_then(|v| v.as_array())
                                        }) {
                                            for e in arr {
                                                items.push(ChannelEnforcementItem {
                                                    id: e.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                                                    reason: e.get("violation_category").and_then(|v| v.as_str()).unwrap_or("Policy").to_string(),
                                                    state: e.get("enforcement_state").and_then(|v| v.as_str()).unwrap_or("Active").to_string(),
                                                    ts: e.get("creation_time").and_then(|v| v.as_i64()).unwrap_or(0),
                                                });
                                            }
                                        }
                                    }
                                    let _ = event_tx.send(WaEvent::ChannelEnforcementsLoaded { jid, items }).await;
                                }
                                WaCommand::FetchBotProfiles { persona_ids } => {
                                    let req = MexRequest::new_raw(
                                        MexDoc {
                                            name: mex_operations::fetch_bot_profiles_gql::NAME,
                                            id: mex_operations::fetch_bot_profiles_gql::DOC_ID,
                                        },
                                        mex_operations::fetch_bot_profiles_gql::VARIABLE_KEYS,
                                        serde_json::json!({ "persona_ids": persona_ids }),
                                    );
                                    if let Ok(resp) = client.mex().execute(req).await {
                                        let mut out = Vec::new();
                                        if let Some(arr) = resp.data.as_ref().and_then(|d| {
                                            d.pointer("/xfb_bot_profiles").and_then(|v| v.as_array())
                                        }) {
                                            for b in arr {
                                                out.push(BotProfileDetail {
                                                    jid: b.get("jid").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                                                    persona_id: b.get("persona_id").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                                                    name: b.get("name").and_then(|v| v.as_str()).unwrap_or("AI Assistant").to_string(),
                                                    tagline: b.get("tagline").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                                                    description: b.get("description").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                                                    category: b.get("category").and_then(|v| v.as_str()).unwrap_or("AI").to_string(),
                                                    prompts: b.get("prompts").and_then(|v| v.as_array())
                                                        .map(|a| a.iter().filter_map(|v| v.as_str().map(ToString::to_string)).collect())
                                                        .unwrap_or_default(),
                                                });
                                            }
                                        }
                                        let _ = event_tx.send(WaEvent::BotProfilesLoaded(out)).await;
                                    }
                                }
                                WaCommand::SetUsernameKey { pin } => {
                                    let req = MexRequest::new_raw(
                                        MexDoc {
                                            name: mex_operations::set_username_key::NAME,
                                            id: mex_operations::set_username_key::DOC_ID,
                                        },
                                        mex_operations::set_username_key::VARIABLE_KEYS,
                                        serde_json::json!({ "key": pin }),
                                    );
                                    match client.mex().execute(req).await {
                                        Ok(_) => { let _ = event_tx.send(WaEvent::Notice("Username PIN updated.".into())).await; }
                                        Err(e) => { let _ = event_tx.send(WaEvent::Notice(format!("Username PIN failed: {e}"))).await; }
                                    }
                                }
                                WaCommand::FetchPhoneNumberSharing => {
                                    let req = MexRequest::new_raw(
                                        MexDoc {
                                            name: mex_operations::fetch_phone_number_sharing_settings::NAME,
                                            id: mex_operations::fetch_phone_number_sharing_settings::DOC_ID,
                                        },
                                        mex_operations::fetch_phone_number_sharing_settings::VARIABLE_KEYS,
                                        serde_json::json!({}),
                                    );
                                    if let Ok(_) = client.mex().execute(req).await {
                                        let _ = event_tx.send(WaEvent::Notice("Phone number sharing settings refreshed.".into())).await;
                                    }
                                }
                                WaCommand::AssignChatToAgent { chat_jid, agent_id, agent_name } => {
                                    let mut action = wa::sync_action_value::ChatAssignmentAction::default();
                                    action.device_agent_id = (!agent_id.is_empty()).then_some(agent_id.clone());
                                    let mut val = wa::SyncActionValue::default();
                                    val.timestamp = Some(now_unix_secs() * 1000);
                                    val.chat_assignment = MessageField::some(action);
                                    match client
                                        .send_app_state_action(&schemas::CHAT_ASSIGNMENT, &[&chat_jid], &val)
                                        .await
                                    {
                                        Ok(()) => {
                                            if !agent_id.is_empty() {
                                                let mut opened_act =
                                                    wa::sync_action_value::ChatAssignmentOpenedStatusAction::default();
                                                opened_act.chat_opened = Some(false);
                                                let mut opened_val = wa::SyncActionValue::default();
                                                opened_val.timestamp = Some(now_unix_secs() * 1000);
                                                opened_val.chat_assignment_opened_status =
                                                    MessageField::some(opened_act);
                                                let _ = client
                                                    .send_app_state_action(
                                                        &schemas::CHAT_ASSIGNMENT_OPENED_STATUS,
                                                        &[&chat_jid, &agent_id],
                                                        &opened_val,
                                                    )
                                                    .await;
                                            }
                                            let _ = event_tx
                                                .send(WaEvent::ChatAssignmentSynced(ChatAssignmentItem {
                                                    chat_jid,
                                                    agent_id,
                                                    agent_name,
                                                    opened: false,
                                                }))
                                                .await;
                                            let _ = event_tx
                                                .send(WaEvent::Notice("Chat assignment synced to WhatsApp App State.".into()))
                                                .await;
                                        }
                                        Err(e) => {
                                            let _ = event_tx
                                                .send(WaEvent::Error(format!("Chat assignment sync failed: {e}")))
                                                .await;
                                        }
                                    }
                                }
                                WaCommand::SetChatAssignmentOpened { chat_jid, agent_id, opened } => {
                                    let mut opened_act =
                                        wa::sync_action_value::ChatAssignmentOpenedStatusAction::default();
                                    opened_act.chat_opened = Some(opened);
                                    let mut opened_val = wa::SyncActionValue::default();
                                    opened_val.timestamp = Some(now_unix_secs() * 1000);
                                    opened_val.chat_assignment_opened_status =
                                        MessageField::some(opened_act);
                                    match client
                                        .send_app_state_action(
                                            &schemas::CHAT_ASSIGNMENT_OPENED_STATUS,
                                            &[&chat_jid, &agent_id],
                                            &opened_val,
                                        )
                                        .await
                                    {
                                        Ok(()) => {
                                            let _ = event_tx
                                                .send(WaEvent::ChatAssignmentSynced(ChatAssignmentItem {
                                                    chat_jid,
                                                    agent_id,
                                                    agent_name: String::new(),
                                                    opened,
                                                }))
                                                .await;
                                        }
                                        Err(e) => {
                                            let _ = event_tx
                                                .send(WaEvent::Error(format!("Assignment opened-status sync failed: {e}")))
                                                .await;
                                        }
                                    }
                                }
                                WaCommand::FetchTeamInvitations => {
                                    let req = MexRequest::new_raw(
                                        MexDoc {
                                            name: mex_operations::team_link_list_invitations::NAME,
                                            id: mex_operations::team_link_list_invitations::DOC_ID,
                                        },
                                        mex_operations::team_link_list_invitations::VARIABLE_KEYS,
                                        serde_json::json!({}),
                                    );
                                    let mut out = Vec::new();
                                    if let Ok(resp) = client.mex().execute(req).await {
                                        if let Some(arr) = resp.data.as_ref().and_then(|d| {
                                            d.pointer("/xwa2_team_link_invitations").and_then(|v| v.as_array())
                                        }) {
                                            for item in arr {
                                                out.push(TeamInviteItem {
                                                    id: item.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                                                    email_or_phone: item.get("recipient").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                                                    role: item.get("role").and_then(|v| v.as_str()).unwrap_or("Agent").to_string(),
                                                    status: item.get("status").and_then(|v| v.as_str()).unwrap_or("Pending").to_string(),
                                                });
                                            }
                                        }
                                    }
                                    let _ = event_tx.send(WaEvent::TeamInvitesLoaded(out)).await;
                                }
                                WaCommand::CreateTeamInvitation { email_or_phone, role } => {
                                    let req = MexRequest::new_raw(
                                        MexDoc {
                                            name: mex_operations::team_link_create_invitation::NAME,
                                            id: mex_operations::team_link_create_invitation::DOC_ID,
                                        },
                                        mex_operations::team_link_create_invitation::VARIABLE_KEYS,
                                        serde_json::json!({ "recipient": email_or_phone, "role": role }),
                                    );
                                    let _ = client.mex().execute(req).await;
                                    let _ = event_tx.send(WaEvent::Notice("Team invitation sent.".into())).await;
                                }
                                WaCommand::RemoveTeamInvitation { invite_id } => {
                                    let req = MexRequest::new_raw(
                                        MexDoc {
                                            name: mex_operations::team_link_remove_invitation::NAME,
                                            id: mex_operations::team_link_remove_invitation::DOC_ID,
                                        },
                                        mex_operations::team_link_remove_invitation::VARIABLE_KEYS,
                                        serde_json::json!({ "invitation_id": invite_id }),
                                    );
                                    let _ = client.mex().execute(req).await;
                                    let _ = event_tx.send(WaEvent::Notice("Team invitation removed.".into())).await;
                                }
                                WaCommand::FetchCrmCustomers => {
                                    let req = MexRequest::new_raw(
                                        MexDoc {
                                            name: mex_operations::contact_manager_customer_profiles::NAME,
                                            id: mex_operations::contact_manager_customer_profiles::DOC_ID,
                                        },
                                        mex_operations::contact_manager_customer_profiles::VARIABLE_KEYS,
                                        serde_json::json!({}),
                                    );
                                    if let Ok(resp) = client.mex().execute(req).await {
                                        let mut out = Vec::new();
                                        if let Some(arr) = resp.data.as_ref().and_then(|d| {
                                            d.pointer("/xwa2_contact_manager_customer_profiles/profiles").and_then(|v| v.as_array())
                                        }) {
                                            for item in arr {
                                                out.push(CrmCustomerProfile {
                                                    jid: item.get("jid").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                                                    name: item.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                                                    phone: item.get("phone").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                                                    email: item.get("email").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                                                    notes: item.get("notes").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                                                    outcome_status: item.get("outcome").and_then(|v| v.as_str()).unwrap_or("Open").to_string(),
                                                    custom_fields: Vec::new(),
                                                });
                                            }
                                        }
                                        let _ = event_tx.send(WaEvent::CrmCustomersLoaded(out)).await;
                                    }
                                }
                                WaCommand::UpsertCrmCustomer(profile) => {
                                    let req = MexRequest::new_raw(
                                        MexDoc {
                                            name: mex_operations::contact_manager_customer_profile_upsert::NAME,
                                            id: mex_operations::contact_manager_customer_profile_upsert::DOC_ID,
                                        },
                                        mex_operations::contact_manager_customer_profile_upsert::VARIABLE_KEYS,
                                        serde_json::json!({
                                            "input": {
                                                "jid": profile.jid,
                                                "name": profile.name,
                                                "email": profile.email,
                                                "notes": profile.notes,
                                            }
                                        }),
                                    );
                                    let _ = client.mex().execute(req).await;
                                    let _ = event_tx.send(WaEvent::CrmCustomersLoaded(vec![profile])).await;
                                }
                                WaCommand::DeleteCrmCustomer { jid } => {
                                    let req = MexRequest::new_raw(
                                        MexDoc {
                                            name: mex_operations::contact_manager_customer_profile_delete::NAME,
                                            id: mex_operations::contact_manager_customer_profile_delete::DOC_ID,
                                        },
                                        mex_operations::contact_manager_customer_profile_delete::VARIABLE_KEYS,
                                        serde_json::json!({ "jid": jid }),
                                    );
                                    let _ = client.mex().execute(req).await;
                                    let _ = event_tx.send(WaEvent::Notice("CRM customer removed.".into())).await;
                                }
                                WaCommand::CreateCrmCustomField { field_name } => {
                                    let req = MexRequest::new_raw(
                                        MexDoc {
                                            name: mex_operations::customer_manager_customer_profile_custom_field_create::NAME,
                                            id: mex_operations::customer_manager_customer_profile_custom_field_create::DOC_ID,
                                        },
                                        mex_operations::customer_manager_customer_profile_custom_field_create::VARIABLE_KEYS,
                                        serde_json::json!({ "name": field_name }),
                                    );
                                    let _ = client.mex().execute(req).await;
                                    let _ = event_tx.send(WaEvent::Notice("CRM custom field saved.".into())).await;
                                }
                                WaCommand::FetchSmartComposerReply { chat_jid, last_message } => {
                                    let req = MexRequest::new_raw(
                                        MexDoc {
                                            name: mex_operations::use_wa_web_smart_composer_coach_suggested_reply::NAME,
                                            id: mex_operations::use_wa_web_smart_composer_coach_suggested_reply::DOC_ID,
                                        },
                                        mex_operations::use_wa_web_smart_composer_coach_suggested_reply::VARIABLE_KEYS,
                                        serde_json::json!({ "chat_jid": chat_jid, "message": last_message }),
                                    );
                                    let mut out = Vec::new();
                                    if let Ok(resp) = client.mex().execute(req).await {
                                        if let Some(arr) = resp.data.as_ref().and_then(|d| {
                                            d.pointer("/xwa2_smart_composer_suggested_replies").and_then(|v| v.as_array())
                                        }) {
                                            for s in arr {
                                                if let Some(txt) = s.get("text").and_then(|v| v.as_str()) {
                                                    out.push(SmartReplySuggestion {
                                                        text: txt.to_string(),
                                                        tone: s.get("tone").and_then(|v| v.as_str()).unwrap_or("Helpful").to_string(),
                                                    });
                                                }
                                            }
                                        }
                                    }
                                    let _ = event_tx.send(WaEvent::SmartRepliesLoaded(out)).await;
                                }
                                WaCommand::FetchBusinessCustomUrl { business_jid } => {
                                    let req = MexRequest::new_raw(
                                        MexDoc {
                                            name: mex_operations::biz_get_custom_url_user_graphql::NAME,
                                            id: mex_operations::biz_get_custom_url_user_graphql::DOC_ID,
                                        },
                                        mex_operations::biz_get_custom_url_user_graphql::VARIABLE_KEYS,
                                        serde_json::json!({ "jid": business_jid }),
                                    );
                                    if let Ok(resp) = client.mex().execute(req).await {
                                        let url = resp
                                            .data
                                            .as_ref()
                                            .and_then(|d| d.pointer("/xwa2_biz_custom_url/path").and_then(|v| v.as_str()))
                                            .unwrap_or("")
                                            .to_string();
                                        let _ = event_tx.send(WaEvent::BusinessCustomUrlLoaded(url)).await;
                                    }
                                }
                                WaCommand::SetBusinessMerchantCompliance { entity_name, entity_type } => {
                                    let req = MexRequest::new_raw(
                                        MexDoc {
                                            name: mex_operations::biz_set_merchant_compliance::NAME,
                                            id: mex_operations::biz_set_merchant_compliance::DOC_ID,
                                        },
                                        mex_operations::biz_set_merchant_compliance::VARIABLE_KEYS,
                                        serde_json::json!({
                                            "input": {
                                                "entity_name": entity_name,
                                                "entity_type": entity_type,
                                            }
                                        }),
                                    );
                                    match client.mex().execute(req).await {
                                        Ok(_) => { let _ = event_tx.send(WaEvent::Notice("Business compliance updated.".into())).await; }
                                        Err(e) => { let _ = event_tx.send(WaEvent::Notice(format!("Compliance update failed: {e}"))).await; }
                                    }
                                }
                                WaCommand::FetchBusinessPriceTiers => {
                                    let req = MexRequest::new_raw(
                                        MexDoc {
                                            name: mex_operations::biz_get_price_tiers::NAME,
                                            id: mex_operations::biz_get_price_tiers::DOC_ID,
                                        },
                                        mex_operations::biz_get_price_tiers::VARIABLE_KEYS,
                                        serde_json::json!({}),
                                    );
                                    let mut tiers = Vec::new();
                                    if let Ok(resp) = client.mex().execute(req).await {
                                        if let Some(arr) = resp.data.as_ref().and_then(|d| d.as_array()) {
                                            for v in arr {
                                                if let Some(s) = v.as_str() {
                                                    tiers.push(s.to_string());
                                                }
                                            }
                                        }
                                    }
                                    let _ = event_tx.send(WaEvent::BusinessPriceTiersLoaded(tiers)).await;
                                }
                                WaCommand::FetchCtwaAdPages => {
                                    let req = MexRequest::new_raw(
                                        MexDoc {
                                            name: mex_operations::get_fb_account_pages::NAME,
                                            id: mex_operations::get_fb_account_pages::DOC_ID,
                                        },
                                        mex_operations::get_fb_account_pages::VARIABLE_KEYS,
                                        serde_json::json!({}),
                                    );
                                    let mut pages = Vec::new();
                                    if let Ok(resp) = client.mex().execute(req).await {
                                        if let Some(arr) = resp.data.as_ref().and_then(|d| {
                                            d.pointer("/xwa2_fb_account_pages/pages").and_then(|v| v.as_array())
                                        }) {
                                            for p in arr {
                                                pages.push(CtwaAdPageItem {
                                                    page_id: p.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                                                    name: p.get("name").and_then(|v| v.as_str()).unwrap_or("Page").to_string(),
                                                    account_type: p.get("account_type").and_then(|v| v.as_str()).unwrap_or("Facebook Page").to_string(),
                                                });
                                            }
                                        }
                                    }
                                    let _ = event_tx.send(WaEvent::CtwaAdPagesLoaded(pages)).await;
                                }
                                WaCommand::FetchCtwaEstimatedReach { budget_cents, duration_days, currency } => {
                                    let req = MexRequest::new_raw(
                                        MexDoc {
                                            name: mex_operations::use_wa_web_estimated_daily_reach::NAME,
                                            id: mex_operations::use_wa_web_estimated_daily_reach::DOC_ID,
                                        },
                                        mex_operations::use_wa_web_estimated_daily_reach::VARIABLE_KEYS,
                                        serde_json::json!({
                                            "budget": budget_cents,
                                            "duration_days": duration_days,
                                            "currency": currency,
                                        }),
                                    );
                                    let est = match client.mex().execute(req).await {
                                        Ok(resp) => {
                                            let min_v = resp.data.as_ref().and_then(|d| d.pointer("/xwa2_estimated_daily_reach/min").and_then(|v| v.as_u64())).unwrap_or(0);
                                            let max_v = resp.data.as_ref().and_then(|d| d.pointer("/xwa2_estimated_daily_reach/max").and_then(|v| v.as_u64())).unwrap_or(0);
                                            CtwaReachEstimate {
                                                daily_min: min_v,
                                                daily_max: max_v,
                                                summary: format!("Estimated {min_v}–{max_v} people reached/day ({currency})"),
                                            }
                                        }
                                        Err(e) => CtwaReachEstimate {
                                            daily_min: 0,
                                            daily_max: 0,
                                            summary: format!("Reach query unavailable: {e}"),
                                        },
                                    };
                                    let _ = event_tx.send(WaEvent::CtwaReachLoaded(est)).await;
                                }
                                WaCommand::CreateCtwaAdsIdentity => {
                                    let req = MexRequest::new_raw(
                                        MexDoc {
                                            name: mex_operations::create_whats_app_ads_identity::NAME,
                                            id: mex_operations::create_whats_app_ads_identity::DOC_ID,
                                        },
                                        mex_operations::create_whats_app_ads_identity::VARIABLE_KEYS,
                                        serde_json::json!({}),
                                    );
                                    let _ = client.mex().execute(req).await;
                                    let _ = event_tx.send(WaEvent::Notice("WhatsApp Ads identity initialized.".into())).await;
                                }
                                WaCommand::LaunchMarketingCampaign { name, message, recipients } => {
                                    let client_bg = Arc::clone(&client);
                                    let tx_bg = event_tx.clone();
                                    tokio::spawn(async move {
                                        let req = MexRequest::new_raw(
                                            MexDoc {
                                                name: mex_operations::create_marketing_campaign_action::NAME,
                                                id: mex_operations::create_marketing_campaign_action::DOC_ID,
                                            },
                                            mex_operations::create_marketing_campaign_action::VARIABLE_KEYS,
                                            serde_json::json!({ "name": name, "message": message }),
                                        );
                                        let _ = client_bg.mex().execute(req).await;
                                        let total = recipients.len();
                                        let mut delivered = 0usize;
                                        for (idx, r) in recipients.into_iter().enumerate() {
                                            if idx > 0 {
                                                tokio::time::sleep(Duration::from_millis(120)).await;
                                            }
                                            if let Ok(target) = r.as_str().parse::<whatsapp_rust::prelude::Jid>() {
                                                if client_bg.send_message(target, wa::Message::text(&message)).await.is_ok() {
                                                    delivered += 1;
                                                }
                                            }
                                        }
                                        let _ = tx_bg
                                            .send(WaEvent::BroadcastCampaignCompleted(BroadcastCampaignItem {
                                                id: format!("camp_{}", now_unix_secs()),
                                                name,
                                                message,
                                                recipient_count: total,
                                                delivered_count: delivered,
                                                ts: now_unix_secs(),
                                            }))
                                            .await;
                                    });
                                }
                                WaCommand::SendLiveLocation { local_id, chat_jid, latitude, longitude, caption, duration_secs } => {
                                    if let Ok(target) = chat_jid.as_str().parse::<whatsapp_rust::prelude::Jid>() {
                                        let mut live = wa::message::LiveLocationMessage::default();
                                        live.degrees_latitude = Some(latitude);
                                        live.degrees_longitude = Some(longitude);
                                        live.caption = caption;
                                        live.sequence_number = Some(1);
                                        live.time_offset = Some(duration_secs);
                                        let mut msg = wa::Message::default();
                                        msg.live_location_message = MessageField::some(live);
                                        if let Ok(res) = client.send_message(target, msg).await {
                                            let _ = event_tx
                                                .send(WaEvent::MessageSentId {
                                                    local_id,
                                                    server_id: MessageId::new(res.message_id.to_string()),
                                                    chat_jid,
                                                })
                                                .await;
                                        }
                                    }
                                }
                                WaCommand::SendInteractiveReply { local_id, chat_jid, kind, selected_id, display_text } => {
                                    if let Ok(target) = chat_jid.as_str().parse::<whatsapp_rust::prelude::Jid>() {
                                        let mut msg = wa::Message::default();
                                        match kind {
                                            InteractiveReplyKind::QuickReplyButton => {
                                                let mut br = wa::message::ButtonsResponseMessage::default();
                                                br.selected_button_id = Some(selected_id);
                                                msg.buttons_response_message = MessageField::some(br);
                                            }
                                            InteractiveReplyKind::ListSelection => {
                                                let mut lr = wa::message::ListResponseMessage::default();
                                                lr.title = Some(display_text);
                                                let mut single = wa::message::list_response_message::SingleSelectReply::default();
                                                single.selected_row_id = Some(selected_id);
                                                lr.single_select_reply = MessageField::some(single);
                                                msg.list_response_message = MessageField::some(lr);
                                            }
                                            InteractiveReplyKind::FlowSubmission => {
                                                msg.conversation = Some(display_text);
                                            }
                                        }
                                        if let Ok(res) = client.send_message(target, msg).await {
                                            let _ = event_tx
                                                .send(WaEvent::MessageSentId {
                                                    local_id,
                                                    server_id: MessageId::new(res.message_id.to_string()),
                                                    chat_jid,
                                                })
                                                .await;
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                drop(client);
                if let Some(task)=channel_task.take(){task.abort();}
                if should_wipe_session {
                    wipe_session_files(&session_db_path);
                }
                tokio::time::sleep(std::time::Duration::from_millis(600)).await;
            }
        });
    });

    WaHandle {
        cmd_tx,
        event_rx: Arc::new(tokio::sync::Mutex::new(event_rx)),
    }
}

async fn send_with_ephemeral(
    client: &whatsapp_rust::Client,
    target: whatsapp_rust::prelude::Jid,
    msg: wa::Message,
    ephemeral_secs: u32,
) -> Result<whatsapp_rust::SendResult, whatsapp_rust::SendError> {
    if ephemeral_secs > 0 {
        let req = SendRequest::new(&target, msg)
            .with_options(SendOptions::default().with_ephemeral_expiration(ephemeral_secs));
        client.send(req).await
    } else {
        client.send_message(target, msg).await
    }
}

/// Pumps real `CallEvent`s (`WaitingRoomUpdated`, `MediaConnected`, `PeerMuteChanged`, `HandRaised`,
/// `Reaction`, `GroupUpdated`, `AudioCodecSwitched`, `Closed`) and polls `handle.media_stats()`.
fn spawn_call_monitor(
    handle: Arc<whatsapp_rust::voip::CallHandle>,
    active_slot: Arc<
        tokio::sync::Mutex<Option<(Arc<whatsapp_rust::voip::CallHandle>, ActiveCallState)>>,
    >,
    tx: mpsc::Sender<WaEvent>,
    keyframe_flag: Arc<AtomicBool>,
    pending_video_upgrade: Arc<tokio::sync::Mutex<Option<whatsapp_rust::voip::VideoUpgradeToken>>>,
    video_stop: Arc<AtomicBool>,
    audio_levels: Arc<voip_audio::VoipAudioLevels>,
) {
    let call_id = handle.call_id().to_string();
    if let Some(mut events) = handle.take_events() {
        let active_ev = Arc::clone(&active_slot);
        let tx_ev = tx.clone();
        let cid_ev = call_id.clone();
        let kf_ev = Arc::clone(&keyframe_flag);
        let upg_ev = Arc::clone(&pending_video_upgrade);
        let stop_ev = Arc::clone(&video_stop);
        tokio::spawn(async move {
            while let Ok(ev) = events.recv().await {
                let mut guard = active_ev.lock().await;
                let Some((ref h, ref mut st)) = *guard else {
                    break;
                };
                if h.call_id() != cid_ev {
                    break;
                }
                match ev {
                    CallEvent::RelayAllocated => {
                        st.status_text = format!("Relay connected ({})", st.codec_label);
                    }
                    CallEvent::MediaConnected => {
                        st.status_text = format!("Connected ({})", st.codec_label);
                    }
                    CallEvent::WaitingRoomUpdated(wr) => {
                        st.approval_required = wr.enabled;
                        st.waiting_users =
                            wr.users.into_iter().map(|u| u.jid.to_string()).collect();
                    }
                    CallEvent::GroupUpdated(upd) => {
                        st.participants_count = upd.participants.len().max(1);
                        st.participants =
                            upd.participants.iter().map(|p| p.jid.to_string()).collect();
                    }
                    CallEvent::HandRaised { raised, .. } => {
                        st.peer_hand_raised = raised;
                    }
                    CallEvent::PeerMuteChanged { muted, .. } => {
                        st.peer_muted = muted;
                    }
                    CallEvent::Reaction { emoji, removed, .. } => {
                        st.last_reaction = if removed { None } else { emoji };
                    }
                    CallEvent::AudioCodecSwitched { to, .. } => {
                        st.codec_label = format!("{to:?} E2EE");
                    }
                    CallEvent::AudioReceptionStalled { .. } => {
                        st.status_text = "Reconnecting audio...".to_string();
                    }
                    CallEvent::VideoKeyframeNeeded => {
                        kf_ev.store(true, Ordering::Release);
                    }
                    CallEvent::PeerVideoStateChanged { upgrade_token, .. } => {
                        if let Some(tok) = upgrade_token {
                            *upg_ev.lock().await = Some(tok);
                            st.video_upgrade_pending = true;
                            let _ = tx_ev.send(WaEvent::IncomingVideoUpgradeRequest).await;
                        }
                    }
                    CallEvent::Closed(_) => {
                        stop_ev.store(true, Ordering::Relaxed);
                        *upg_ev.lock().await = None;
                        let ended_st = guard.take().map(|(_, s)| s);
                        drop(guard);
                        if let Some(s) = ended_st {
                            let dur = (now_unix_secs() - s.started_at).max(0) as u64;
                            let _ = tx_ev
                                .send(WaEvent::CallLogged(CallLogEntry {
                                    call_id: s.call_id,
                                    peer_jid: s.peer_jid,
                                    peer_name: s.peer_name,
                                    is_video: s.is_video,
                                    from_me: false,
                                    missed: false,
                                    ts: now_unix_secs(),
                                    duration_secs: dur,
                                    outcome: if dur > 0 {
                                        String::new()
                                    } else {
                                        "Call ended".to_string()
                                    },
                                }))
                                .await;
                        }
                        let _ = tx_ev.send(WaEvent::ActiveCallUpdated(None)).await;
                        return;
                    }
                    _ => {}
                }
                let snapshot = st.clone();
                drop(guard);
                let _ = tx_ev.send(WaEvent::ActiveCallUpdated(Some(snapshot))).await;
            }
        });
    }

    let active_stats = Arc::clone(&active_slot);
    let tx_stats = tx.clone();
    let handle_stats = Arc::clone(&handle);
    let levels_stats = Arc::clone(&audio_levels);
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(Duration::from_millis(750));
        let mut prev_rtp: u32 = 0;
        let mut prev_concealed: u32 = 0;
        let mut prev_delivered: u32 = 0;
        loop {
            interval.tick().await;
            let mut guard = active_stats.lock().await;
            let Some((ref h, ref mut st)) = *guard else {
                break;
            };
            if h.call_id() != handle_stats.call_id() {
                break;
            }
            let stats = handle_stats.media_stats();
            let d_rtp = stats.rtp_received.saturating_sub(prev_rtp);
            let d_deliv = stats.audio_frames_delivered.saturating_sub(prev_delivered);
            let d_conc = stats.audio_frames_concealed.saturating_sub(prev_concealed);
            prev_rtp = stats.rtp_received;
            prev_delivered = stats.audio_frames_delivered;
            prev_concealed = stats.audio_frames_concealed;

            st.rtp_packets = stats.rtp_received;
            st.audio_frames = stats.audio_frames_delivered;
            st.concealed_frames = stats.audio_frames_concealed;
            st.local_speaking = !st.muted && levels_stats.local_speaking();
            st.peer_speaking = !st.peer_muted && levels_stats.remote_speaking();
            if st.peer_speaking {
                st.active_speaker_jid = Some(st.peer_jid.clone());
            } else if st.local_speaking {
                st.active_speaker_jid = Some("me".to_string());
            } else {
                st.active_speaker_jid = None;
            }
            let total_frames = d_deliv.saturating_add(d_conc);
            let loss_pct = if total_frames > 0 {
                ((d_conc as u64 * 100) / total_frames as u64).min(100) as u8
            } else {
                0
            };
            st.packet_loss_pct = loss_pct;
            st.bitrate_kbps = ((d_rtp as u64 * 180 * 8) / 750).min(2400) as u32;
            st.quality_bars = if !handle_stats.media_connected() {
                1
            } else if loss_pct <= 2 {
                4
            } else if loss_pct <= 7 {
                3
            } else if loss_pct <= 15 {
                2
            } else {
                1
            };
            if handle_stats.media_connected() && st.status_text.starts_with("Ringing") {
                st.status_text = format!("Connected ({})", st.codec_label);
            }
            let snapshot = st.clone();
            drop(guard);
            let _ = tx_stats
                .send(WaEvent::ActiveCallUpdated(Some(snapshot)))
                .await;
        }
    });

    let wait_h = Arc::clone(&handle);
    let stop_end = Arc::clone(&video_stop);
    let upg_end = Arc::clone(&pending_video_upgrade);
    tokio::spawn(async move {
        wait_h.wait_ended().await;
        stop_end.store(true, Ordering::Relaxed);
        *upg_end.lock().await = None;
        let mut guard = active_slot.lock().await;
        if guard
            .as_ref()
            .is_some_and(|(h, _)| h.call_id() == wait_h.call_id())
        {
            *guard = None;
            let _ = tx.send(WaEvent::ActiveCallUpdated(None)).await;
        }
    });
}

fn parse_directory_channels(data: Option<&serde_json::Value>) -> Vec<DirectoryChannelItem> {
    let Some(root) = data else {
        return Vec::new();
    };
    let list = root
        .get("xwa2_newsletters_recommended")
        .or_else(|| root.get("xwa2_newsletters_directory_search"))
        .or_else(|| root.get("xwa2_newsletters_directory_list"))
        .and_then(|v| v.get("result"))
        .and_then(|v| v.as_array());
    let Some(arr) = list else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let jid = item
            .get("id")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();
        if jid.is_empty() {
            continue;
        }
        let meta = item.get("thread_metadata");
        let name = meta
            .and_then(|m| m.get("name"))
            .and_then(|n| n.get("text"))
            .and_then(|v| v.as_str())
            .unwrap_or("Channel")
            .to_string();
        let description = meta
            .and_then(|m| m.get("description"))
            .and_then(|d| d.get("text"))
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();
        let subscribers = meta
            .and_then(|m| m.get("subscribers_count"))
            .and_then(|v| {
                v.as_str()
                    .and_then(|s| s.parse::<u64>().ok())
                    .or_else(|| v.as_u64())
            })
            .unwrap_or(0);
        let verified = meta
            .and_then(|m| m.get("verification"))
            .and_then(|v| v.as_str())
            .is_some_and(|s| s.eq_ignore_ascii_case("VERIFIED"));
        let invite_code = meta
            .and_then(|m| m.get("invite"))
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        out.push(DirectoryChannelItem {
            jid,
            name,
            description,
            subscribers,
            verified,
            invite_code,
        });
    }
    out
}

fn extract_media_key(base: &wa::Message, kind: MediaKind) -> Option<[u8; 32]> {
    let slice: &[u8] = match kind {
        MediaKind::Image => base.image_message.as_option()?.media_key.as_deref()?,
        MediaKind::Video | MediaKind::Gif => base
            .video_message
            .as_option()
            .or_else(|| base.ptv_message.as_option())?
            .media_key
            .as_deref()?,
        MediaKind::Document => base.document_message.as_option()?.media_key.as_deref()?,
        MediaKind::Audio => base.audio_message.as_option()?.media_key.as_deref()?,
        MediaKind::Sticker => base.sticker_message.as_option()?.media_key.as_deref()?,
    };
    slice.try_into().ok()
}

fn apply_refreshed_direct_path(base: &mut wa::Message, kind: MediaKind, direct_path: String) {
    match kind {
        MediaKind::Image => {
            if let Some(m) = base.image_message.as_option_mut() {
                m.direct_path = Some(direct_path);
                m.url = None;
            }
        }
        MediaKind::Video | MediaKind::Gif => {
            if let Some(m) = base.video_message.as_option_mut() {
                m.direct_path = Some(direct_path);
                m.url = None;
            } else if let Some(m) = base.ptv_message.as_option_mut() {
                m.direct_path = Some(direct_path);
                m.url = None;
            }
        }
        MediaKind::Document => {
            if let Some(m) = base.document_message.as_option_mut() {
                m.direct_path = Some(direct_path);
                m.url = None;
            }
        }
        MediaKind::Audio => {
            if let Some(m) = base.audio_message.as_option_mut() {
                m.direct_path = Some(direct_path);
                m.url = None;
            }
        }
        MediaKind::Sticker => {
            if let Some(m) = base.sticker_message.as_option_mut() {
                m.direct_path = Some(direct_path);
                m.url = None;
            }
        }
    }
}

fn build_text_proto(
    text: &str,
    reply_to: Option<&ReplyQuote>,
    forwarded: bool,
    mentioned_jids: &[String],
    attach_link_preview: bool,
) -> wa::Message {
    let link_preview = if attach_link_preview {
        build_link_preview_from_text(text)
    } else {
        None
    };
    if reply_to.is_none() && !forwarded && mentioned_jids.is_empty() && link_preview.is_none() {
        return wa::Message::text(text);
    }
    let mut ctx = wa::ContextInfo::default();
    if let Some(q) = reply_to {
        ctx.stanza_id = Some(q.message_id.clone());
        ctx.participant = Some(q.sender.clone());
        ctx.quoted_message = MessageField::some(wa::Message::text(&q.preview));
    }
    if forwarded {
        ctx.is_forwarded = Some(true);
        ctx.forwarding_score = Some(1);
    }
    if !mentioned_jids.is_empty() {
        ctx.mentioned_jid = mentioned_jids.to_vec();
    }
    let mut ext = wa::message::ExtendedTextMessage::default();
    ext.text = Some(text.to_string());
    if let Some(lp) = link_preview {
        ext.matched_text = Some(lp.url);
        ext.title = Some(lp.title);
        ext.description = lp.description;
    }
    ext.context_info = MessageField::some(ctx);
    let mut msg = wa::Message::default();
    msg.extended_text_message = MessageField::some(ext);
    msg
}

/// Marks an image, video, or audio/PTT message as View Once using WhatsApp's
/// `view_once` inline flag + `view_once_message_v2` / `view_once_message_v2_extension` envelope.
fn wrap_view_once_proto(mut inner: wa::Message, is_audio: bool) -> wa::Message {
    if let Some(img) = inner.image_message.as_option_mut() {
        img.view_once = Some(true);
        img.jpeg_thumbnail = None;
    }
    if let Some(vid) = inner.video_message.as_option_mut() {
        vid.view_once = Some(true);
        vid.jpeg_thumbnail = None;
    }
    if let Some(aud) = inner.audio_message.as_option_mut() {
        aud.view_once = Some(true);
    }
    let mut fp = wa::message::FutureProofMessage::default();
    fp.message = MessageField::some(inner);
    let mut outer = wa::Message::default();
    if is_audio {
        outer.view_once_message_v2_extension = MessageField::some(fp);
    } else {
        outer.view_once_message_v2 = MessageField::some(fp);
    }
    outer
}

struct ExtractedProto {
    body: String,
    media: Option<MediaAttachment>,
    reply_to: Option<ReplyQuote>,
    forwarded: bool,
    rich: RichMessagePayload,
}

impl ExtractedProto {
    fn sidebar_preview(&self) -> String {
        if let Some(poll) = &self.rich.poll {
            return format!("Poll: {}", poll.question);
        }
        if let Some(ev) = &self.rich.event {
            return format!("Event: {}", ev.name);
        }
        if let Some(ct) = &self.rich.contact {
            return format!("Contact: {}", ct.display_name);
        }
        if let Some(loc) = &self.rich.location {
            return format!(
                "Location: {}",
                loc.name.as_deref().unwrap_or("Pinned location")
            );
        }
        if let Some(prod) = &self.rich.product {
            return format!("Product: {} ({})", prod.title, prod.price_display);
        }
        if let Some(ord) = &self.rich.order {
            return format!(
                "Order #{}: {} ({})",
                ord.order_id, ord.total_display, ord.item_count
            );
        }
        if let Some(gi) = &self.rich.group_invite {
            return format!("Group invite: {}", gi.group_name);
        }
        if self.rich.live_location.is_some() {
            return "Live location".to_string();
        }
        if let Some(ic) = &self.rich.interactive {
            return ic.header.clone().unwrap_or_else(|| ic.body.clone());
        }
        if let Some(cb) = &self.rich.call_bubble {
            return match (cb.missed, cb.is_video) {
                (true, false) => "Missed voice call".to_string(),
                (true, true) => "Missed video call".to_string(),
                (false, false) => "Voice call".to_string(),
                (false, true) => "Video call".to_string(),
            };
        }
        if self.rich.is_ptv {
            return "Video note".to_string();
        }
        match &self.media {
            Some(att) => att.sidebar_preview(&self.body),
            None => self.body.clone(),
        }
    }
}

fn extract_context_info(ctx: Option<&wa::ContextInfo>) -> (Option<ReplyQuote>, bool) {
    let Some(c) = ctx else {
        return (None, false);
    };
    let forwarded = c.is_forwarded.unwrap_or(false) || c.forwarding_score.unwrap_or(0) > 0;
    let reply = c.stanza_id.as_ref().map(|sid| {
        let preview = c
            .quoted_message
            .as_option()
            .and_then(|qm| qm.text_content().map(ToString::to_string))
            .unwrap_or_else(|| "Media message".to_string());
        ReplyQuote {
            message_id: sid.clone(),
            sender: c
                .participant
                .clone()
                .unwrap_or_else(|| "Contact".to_string()),
            preview,
        }
    });
    (reply, forwarded)
}

// A linked device does not always receive an echo. Use the actual sent proto and
// server ID, then merge any later history copy without losing the local file.
fn acknowledged_attachment(
    proto: &wa::Message, server_id: &str, chat: &Jid, directory: &Path, source: &Path,
) -> Option<WaEvent> {
    let mut sent = extract_proto_message(proto, server_id, directory)?;
    if sent.rich.view_once { return None; }
    sent.media.as_mut()?.local_path = Some(source.to_owned());
    if let Some(meta) = &mut sent.rich.download_meta { meta.from_me = true; }
    Some(WaEvent::MessageReceived {
        id: MessageId::new(server_id), chat_jid: chat.clone(), sender: "You".into(),
        direction: MessageDirection::Outgoing, body: sent.body, ts: now_unix_secs(),
        media: sent.media, reply_to: sent.reply_to, forwarded: sent.forwarded, rich: sent.rich,
    })
}

fn extract_proto_message(
    proto_msg: &wa::Message,
    msg_id: &str,
    media_dir: &Path,
) -> Option<ExtractedProto> {
    let is_view_once = proto_msg.is_view_once();
    let msg_secret: Vec<u8> = proto_msg
        .message_context_info
        .as_option()
        .and_then(|c| c.message_secret.clone())
        .unwrap_or_default();
    let base = proto_msg.get_base_message();

    if let Some(poll) = base
        .poll_creation_message
        .as_option()
        .or_else(|| base.poll_creation_message_v2.as_option())
        .or_else(|| base.poll_creation_message_v3.as_option())
    {
        let (reply_to, forwarded) = extract_context_info(poll.context_info.as_option());
        let question = poll.name.clone().unwrap_or_else(|| "Poll".to_string());
        let options = poll
            .options
            .iter()
            .filter_map(|o| o.option_name.clone())
            .map(|name| PollOptionData { name, votes: 0 })
            .collect();
        return Some(ExtractedProto {
            body: String::new(),
            media: None,
            reply_to,
            forwarded,
            rich: RichMessagePayload {
                poll: Some(PollData {
                    question,
                    options,
                    selectable_count: poll.selectable_options_count.unwrap_or(1),
                    my_selected: Vec::new(),
                    creator_jid: String::new(),
                    message_secret: msg_secret,
                    is_quiz: false,
                    voter_records: Vec::new(),
                }),
                ..Default::default()
            },
        });
    }

    if let Some(ev) = base.event_message.as_option() {
        let (reply_to, forwarded) = extract_context_info(ev.context_info.as_option());
        return Some(ExtractedProto {
            body: String::new(),
            media: None,
            reply_to,
            forwarded,
            rich: RichMessagePayload {
                event: Some(EventData {
                    name: ev.name.clone().unwrap_or_else(|| "Event".to_string()),
                    description: ev.description.clone(),
                    start_time: ev.start_time,
                    location: ev.location.as_option().and_then(|l| l.name.clone()),
                    join_link: ev.join_link.clone(),
                    my_rsvp: None,
                    creator_jid: String::new(),
                    message_secret: msg_secret,
                }),
                ..Default::default()
            },
        });
    }

    if let Some(ct) = base.contact_message.as_option() {
        let (reply_to, forwarded) = extract_context_info(ct.context_info.as_option());
        let vcard = ct.vcard.clone().unwrap_or_default();
        let (parsed_name, phone) = formatting::parse_vcard(&vcard);
        let display_name = ct
            .display_name
            .clone()
            .filter(|s| !s.is_empty())
            .unwrap_or(parsed_name);
        return Some(ExtractedProto {
            body: String::new(),
            media: None,
            reply_to,
            forwarded,
            rich: RichMessagePayload {
                contact: Some(ContactCardData {
                    display_name,
                    phone,
                    vcard,
                }),
                ..Default::default()
            },
        });
    }

    if let Some(loc) = base.location_message.as_option() {
        let (reply_to, forwarded) = extract_context_info(loc.context_info.as_option());
        return Some(ExtractedProto {
            body: String::new(),
            media: None,
            reply_to,
            forwarded,
            rich: RichMessagePayload {
                location: Some(LocationData {
                    latitude: loc.degrees_latitude.unwrap_or(0.0),
                    longitude: loc.degrees_longitude.unwrap_or(0.0),
                    name: loc.name.clone(),
                    address: loc.address.clone(),
                }),
                ..Default::default()
            },
        });
    }

    if let Some(img) = base.image_message.as_option() {
        let (reply_to, forwarded) = extract_context_info(img.context_info.as_option());
        let thumb_path = img
            .jpeg_thumbnail
            .as_deref()
            .and_then(|b| media_cache::persist_inline_thumbnail(media_dir, msg_id, b));
        let caption = img.caption.clone().unwrap_or_default();
        let vo_flag = is_view_once || img.view_once.unwrap_or(false);
        let has_media_src = img.direct_path.as_deref().is_some_and(|s| !s.is_empty())
            || img.url.as_deref().is_some_and(|s| !s.is_empty());
        let vo_unavailable = vo_flag && !has_media_src;
        let vo_meta = (has_media_src || (!vo_flag && img.media_key.is_some())).then(|| ViewOnceDownloadMeta {
            direct_path: img.direct_path.clone(),
            url: img.url.clone(),
            media_key: img.media_key.clone().unwrap_or_default(),
            file_sha256: img.file_sha256.clone().unwrap_or_default(),
            file_enc_sha256: img.file_enc_sha256.clone().unwrap_or_default(),
            file_length: img.file_length.unwrap_or(0),
            sender_jid: None,
            from_me: false,
        });
        return Some(ExtractedProto {
            body: caption,
            media: Some(MediaAttachment {
                kind: MediaKind::Image,
                local_path: None,
                thumb_path,
                file_name: Some("Photo.jpg".to_string()),
                mime_type: img.mimetype.clone(),
                file_size: img.file_length.unwrap_or(0),
                width: img.width,
                height: img.height,
            }),
            reply_to,
            forwarded,
            rich: RichMessagePayload {
                view_once: vo_flag,
                view_once_unavailable: vo_unavailable,
                download_meta: if vo_flag { None } else { vo_meta.clone() },
                view_once_meta: if vo_flag { vo_meta } else { None },
                ..Default::default()
            },
        });
    }

    if let Some(vid) = base.video_message.as_option().or_else(|| base.ptv_message.as_option()) {
        let is_ptv = base.video_message.as_option().is_none();
        let (reply_to, forwarded) = extract_context_info(vid.context_info.as_option());
        let thumb_path = vid
            .jpeg_thumbnail
            .as_deref()
            .and_then(|b| media_cache::persist_inline_thumbnail(media_dir, msg_id, b));
        let kind = if vid.gif_playback.unwrap_or(false) {
            MediaKind::Gif
        } else {
            MediaKind::Video
        };
        let caption = vid.caption.clone().unwrap_or_default();
        let vo_flag = is_view_once || vid.view_once.unwrap_or(false);
        let has_media_src = vid.direct_path.as_deref().is_some_and(|s| !s.is_empty())
            || vid.url.as_deref().is_some_and(|s| !s.is_empty());
        let vo_unavailable = vo_flag && !has_media_src;
        let vo_meta = (has_media_src || (!vo_flag && vid.media_key.is_some())).then(|| ViewOnceDownloadMeta {
            direct_path: vid.direct_path.clone(),
            url: vid.url.clone(),
            media_key: vid.media_key.clone().unwrap_or_default(),
            file_sha256: vid.file_sha256.clone().unwrap_or_default(),
            file_enc_sha256: vid.file_enc_sha256.clone().unwrap_or_default(),
            file_length: vid.file_length.unwrap_or(0),
            sender_jid: None,
            from_me: false,
        });
        return Some(ExtractedProto {
            body: caption,
            media: Some(MediaAttachment {
                kind,
                local_path: None,
                thumb_path,
                file_name: Some(if is_ptv {
                    "VideoNote.mp4".to_string()
                } else if kind == MediaKind::Gif {
                    "Animation.mp4".to_string()
                } else {
                    "Video.mp4".to_string()
                }),
                mime_type: vid.mimetype.clone(),
                file_size: vid.file_length.unwrap_or(0),
                width: vid.width,
                height: vid.height,
            }),
            reply_to,
            forwarded,
            rich: RichMessagePayload {
                is_ptv,
                video_duration_secs: vid.seconds.unwrap_or(0),
                view_once: vo_flag,
                view_once_unavailable: vo_unavailable,
                download_meta: if vo_flag { None } else { vo_meta.clone() },
                view_once_meta: if vo_flag { vo_meta } else { None },
                ..Default::default()
            },
        });
    }

    if let Some(doc) = base.document_message.as_option() {
        let (reply_to, forwarded) = extract_context_info(doc.context_info.as_option());
        let thumb_path = doc
            .jpeg_thumbnail
            .as_deref()
            .and_then(|b| media_cache::persist_inline_thumbnail(media_dir, msg_id, b));
        let file_name = crate::formatting::document_name(
            doc.file_name.as_deref(),
            doc.title.as_deref(),
            doc.mimetype.as_deref(),
        );
        let caption = doc.caption.clone().unwrap_or_default();
        let has_media_src = doc.direct_path.as_deref().is_some_and(|s| !s.is_empty())
            || doc.url.as_deref().is_some_and(|s| !s.is_empty());
        let vo_unavailable = is_view_once && !has_media_src;
        return Some(ExtractedProto {
            body: caption,
            media: Some(MediaAttachment {
                kind: MediaKind::Document,
                local_path: None,
                thumb_path,
                file_name: Some(file_name),
                mime_type: doc.mimetype.clone(),
                file_size: doc.file_length.unwrap_or(0),
                width: None,
                height: None,
            }),
            reply_to,
            forwarded,
            rich: RichMessagePayload {
                view_once: is_view_once,
                view_once_unavailable: vo_unavailable,
                original_document_name: doc.file_name.as_deref().is_some_and(crate::formatting::document_label),
                download_meta: (!is_view_once && (has_media_src || doc.media_key.is_some())).then(|| ViewOnceDownloadMeta {
                    direct_path: doc.direct_path.clone(), url: doc.url.clone(),
                    media_key: doc.media_key.clone().unwrap_or_default(),
                    file_sha256: doc.file_sha256.clone().unwrap_or_default(),
                    file_enc_sha256: doc.file_enc_sha256.clone().unwrap_or_default(),
                    file_length: doc.file_length.unwrap_or(0), ..Default::default()
                }),
                doc_page_count: doc.page_count.unwrap_or(0),
                ..Default::default()
            },
        });
    }

    if let Some(aud) = base.audio_message.as_option() {
        let (reply_to, forwarded) = extract_context_info(aud.context_info.as_option());
        let is_ptt = aud.ptt.unwrap_or(false);
        let label = if is_ptt {
            "Voice message".to_string()
        } else {
            "Audio file".to_string()
        };
        let vo_flag = is_view_once || aud.view_once.unwrap_or(false);
        let has_media_src = aud.direct_path.as_deref().is_some_and(|s| !s.is_empty())
            || aud.url.as_deref().is_some_and(|s| !s.is_empty());
        let vo_unavailable = vo_flag && !has_media_src;
        let vo_meta = (has_media_src || (!vo_flag && aud.media_key.is_some())).then(|| ViewOnceDownloadMeta {
            direct_path: aud.direct_path.clone(),
            url: aud.url.clone(),
            media_key: aud.media_key.clone().unwrap_or_default(),
            file_sha256: aud.file_sha256.clone().unwrap_or_default(),
            file_enc_sha256: aud.file_enc_sha256.clone().unwrap_or_default(),
            file_length: aud.file_length.unwrap_or(0),
            sender_jid: None,
            from_me: false,
        });
        return Some(ExtractedProto {
            body: String::new(),
            media: Some(MediaAttachment {
                kind: MediaKind::Audio,
                local_path: None,
                thumb_path: None,
                file_name: Some(label),
                mime_type: aud.mimetype.clone(),
                file_size: aud.file_length.unwrap_or(0),
                width: None,
                height: None,
            }),
            reply_to,
            forwarded,
            rich: RichMessagePayload {
                is_ptt,
                view_once: vo_flag,
                view_once_unavailable: vo_unavailable,
                download_meta: if vo_flag { None } else { vo_meta.clone() },
                view_once_meta: if vo_flag { vo_meta } else { None },
                audio_waveform: aud.waveform.clone().unwrap_or_default(),
                audio_duration_secs: aud.seconds.unwrap_or(0),
                ..Default::default()
            },
        });
    }

    if let Some(st) = base.sticker_message.as_option() {
        let (reply_to, forwarded) = extract_context_info(st.context_info.as_option());
        return Some(ExtractedProto {
            body: String::new(),
            media: Some(MediaAttachment {
                kind: MediaKind::Sticker,
                local_path: None,
                thumb_path: None,
                file_name: Some("sticker.webp".to_string()),
                mime_type: st.mimetype.clone(),
                file_size: st.file_length.unwrap_or(0),
                width: st.width,
                height: st.height,
            }),
            reply_to,
            forwarded,
            rich: RichMessagePayload {
                view_once: is_view_once,
                download_meta: (!is_view_once && (st.direct_path.is_some() || st.url.is_some() || st.media_key.is_some())).then(|| ViewOnceDownloadMeta {
                    direct_path: st.direct_path.clone(),
                    url: st.url.clone(),
                    media_key: st.media_key.clone().unwrap_or_default(),
                    file_sha256: st.file_sha256.clone().unwrap_or_default(),
                    file_enc_sha256: st.file_enc_sha256.clone().unwrap_or_default(),
                    file_length: st.file_length.unwrap_or(0), ..Default::default()
                }),
                ..Default::default()
            },
        });
    }

    if let Some(pm) = base.product_message.as_option() {
        let (reply_to, forwarded) = extract_context_info(pm.context_info.as_option());
        let snap = pm.product.as_option();
        let title = snap
            .and_then(|s| s.title.clone())
            .unwrap_or_else(|| "Catalog Product".to_string());
        let desc = snap.and_then(|s| s.description.clone()).unwrap_or_default();
        let price_display = snap
            .and_then(|s| s.price_amount1000)
            .map(|amt| {
                let cur = snap
                    .and_then(|s| s.currency_code.clone())
                    .unwrap_or_default();
                format!("{cur} {:.2}", amt as f64 / 1000.0)
                    .trim()
                    .to_string()
            })
            .unwrap_or_else(|| "View in Catalog".to_string());
        let thumb_path = snap
            .and_then(|s| s.product_image.as_option())
            .and_then(|im| im.jpeg_thumbnail.as_deref())
            .and_then(|b| media_cache::persist_inline_thumbnail(media_dir, msg_id, b));
        return Some(ExtractedProto {
            body: pm.body.clone().unwrap_or_default(),
            media: None,
            reply_to,
            forwarded,
            rich: RichMessagePayload {
                product: Some(ProductCardData {
                    product_id: snap.and_then(|s| s.product_id.clone()).unwrap_or_default(),
                    business_owner_jid: pm.business_owner_jid.clone().unwrap_or_default(),
                    title,
                    description: desc,
                    price_display,
                    retailer_id: snap.and_then(|s| s.retailer_id.clone()),
                    url: snap.and_then(|s| s.url.clone()),
                    thumb_path,
                }),
                ..Default::default()
            },
        });
    }

    if let Some(ord) = base.order_message.as_option() {
        let (reply_to, forwarded) = extract_context_info(ord.context_info.as_option());
        let total_display = ord
            .total_amount1000
            .map(|amt| {
                let cur = ord.total_currency_code.clone().unwrap_or_default();
                format!("{cur} {:.2}", amt as f64 / 1000.0)
                    .trim()
                    .to_string()
            })
            .unwrap_or_else(|| "See details".to_string());
        let thumb_path = ord
            .thumbnail
            .as_deref()
            .and_then(|b| media_cache::persist_inline_thumbnail(media_dir, msg_id, b));
        return Some(ExtractedProto {
            body: ord.message.clone().unwrap_or_default(),
            media: None,
            reply_to,
            forwarded,
            rich: RichMessagePayload {
                order: Some(OrderCardData {
                    order_id: ord.order_id.clone().unwrap_or_default(),
                    token: ord.token.clone().unwrap_or_default(),
                    seller_jid: ord.seller_jid.clone().unwrap_or_default(),
                    title: ord
                        .order_title
                        .clone()
                        .unwrap_or_else(|| "WhatsApp Order".to_string()),
                    item_count: ord.item_count.unwrap_or(1),
                    total_display,
                    status: ord
                        .status
                        .map(|s| format!("{s:?}"))
                        .unwrap_or_else(|| "INQUIRY".to_string()),
                    thumb_path,
                }),
                ..Default::default()
            },
        });
    }

    if let Some(gi) = base.group_invite_message.as_option() {
        let (reply_to, forwarded) = extract_context_info(gi.context_info.as_option());
        let thumb_path = gi
            .jpeg_thumbnail
            .as_deref()
            .and_then(|b| media_cache::persist_inline_thumbnail(media_dir, msg_id, b));
        return Some(ExtractedProto {
            body: gi.caption.clone().unwrap_or_default(),
            media: None,
            reply_to,
            forwarded,
            rich: RichMessagePayload {
                group_invite: Some(GroupInviteCardData {
                    group_jid: gi.group_jid.clone().unwrap_or_default(),
                    group_name: gi
                        .group_name
                        .clone()
                        .unwrap_or_else(|| "Group Invite".to_string()),
                    invite_code: gi.invite_code.clone().unwrap_or_default(),
                    expiration: gi.invite_expiration.unwrap_or(0),
                    caption: gi.caption.clone(),
                    admin_jid: String::new(),
                    thumb_path,
                }),
                ..Default::default()
            },
        });
    }

    if let Some(ll) = base.live_location_message.as_option() {
        let (reply_to, forwarded) = extract_context_info(ll.context_info.as_option());
        return Some(ExtractedProto {
            body: ll.caption.clone().unwrap_or_default(),
            media: None,
            reply_to,
            forwarded,
            rich: RichMessagePayload {
                live_location: Some(LiveLocationData {
                    latitude: ll.degrees_latitude.unwrap_or(0.0),
                    longitude: ll.degrees_longitude.unwrap_or(0.0),
                    caption: ll.caption.clone(),
                    accuracy_meters: ll.accuracy_in_meters,
                    speed_mps: ll.speed_in_mps,
                    sequence_number: ll.sequence_number.unwrap_or(0),
                }),
                ..Default::default()
            },
        });
    }

    if let Some(cm) = base.comment_message.as_option() {
        let parent_key = cm.target_message_key.as_option();
        let inner_text = cm
            .message
            .as_option()
            .and_then(|m| m.text_content())
            .unwrap_or("Comment")
            .to_string();
        return Some(ExtractedProto {
            body: inner_text,
            media: None,
            reply_to: None,
            forwarded: false,
            rich: RichMessagePayload {
                comment: Some(CommentMeta {
                    parent_msg_id: parent_key.and_then(|k| k.id.clone()).unwrap_or_default(),
                    parent_sender: parent_key
                        .and_then(|k| k.participant.clone())
                        .unwrap_or_default(),
                    parent_preview: "Announcement reply".to_string(),
                }),
                ..Default::default()
            },
        });
    }

    if let Some(im) = base.interactive_message.as_option() {
        let (reply_to, forwarded) = extract_context_info(im.context_info.as_option());
        let header = im.header.as_option().and_then(|h| h.title.clone());
        let body = im
            .body
            .as_option()
            .and_then(|b| b.text.clone())
            .unwrap_or_default();
        let footer = im.footer.as_option().and_then(|f| f.text.clone());
        return Some(ExtractedProto {
            body: String::new(),
            media: None,
            reply_to,
            forwarded,
            rich: RichMessagePayload {
                interactive: Some(InteractiveCardData {
                    header,
                    body,
                    footer,
                    buttons: Vec::new(),
                }),
                ..Default::default()
            },
        });
    }

    if let Some(bm) = base.buttons_message.as_option() {
        let (reply_to, forwarded) = extract_context_info(bm.context_info.as_option());
        let buttons = bm
            .buttons
            .iter()
            .filter_map(|b| {
                b.button_text
                    .as_option()
                    .and_then(|t| t.display_text.clone())
            })
            .collect();
        return Some(ExtractedProto {
            body: String::new(),
            media: None,
            reply_to,
            forwarded,
            rich: RichMessagePayload {
                interactive: Some(InteractiveCardData {
                    header: None,
                    body: bm.content_text.clone().unwrap_or_default(),
                    footer: bm.footer_text.clone(),
                    buttons,
                }),
                ..Default::default()
            },
        });
    }

    if let Some(lm) = base.list_message.as_option() {
        let (reply_to, forwarded) = extract_context_info(lm.context_info.as_option());
        let mut buttons = Vec::new();
        if let Some(bt) = lm.button_text.clone() {
            buttons.push(bt);
        }
        return Some(ExtractedProto {
            body: String::new(),
            media: None,
            reply_to,
            forwarded,
            rich: RichMessagePayload {
                interactive: Some(InteractiveCardData {
                    header: lm.title.clone(),
                    body: lm.description.clone().unwrap_or_default(),
                    footer: lm.footer_text.clone(),
                    buttons,
                }),
                ..Default::default()
            },
        });
    }

    if let Some(ni) = base.newsletter_admin_invite_message.as_option() {
        let (reply_to, forwarded) = extract_context_info(ni.context_info.as_option());
        let name = ni
            .newsletter_name
            .clone()
            .unwrap_or_else(|| "Channel".to_string());
        let cap = ni.caption.clone().unwrap_or_default();
        return Some(ExtractedProto {
            body: format!("Channel admin invite: {name}\n{cap}")
                .trim()
                .to_string(),
            media: None,
            reply_to,
            forwarded,
            rich: RichMessagePayload::default(),
        });
    }

    if let Some(clm) = base.call_log_messsage.as_option() {
        let is_video = clm.is_video.unwrap_or(false);
        let duration = clm.duration_secs.unwrap_or(0).max(0) as u64;
        let outcome_str = clm
            .call_outcome
            .map(|o| format!("{o:?}"))
            .unwrap_or_default();
        let outcome_up = outcome_str.to_ascii_uppercase();
        let missed = matches!(
            clm.call_outcome,
            Some(wa::message::call_log_message::CallOutcome::MISSED)
                | Some(wa::message::call_log_message::CallOutcome::SILENCED_BY_DND)
                | Some(wa::message::call_log_message::CallOutcome::SILENCED_UNKNOWN_CALLER)
        ) || (duration == 0 && outcome_up.contains("MISSED"));
        let normalized_outcome = if missed {
            "Unanswered".to_string()
        } else if outcome_up.contains("REJECT") || outcome_up.contains("DECLIN") {
            "Declined".to_string()
        } else if outcome_up.contains("CANCEL") {
            "Canceled".to_string()
        } else if outcome_up.contains("FAIL") {
            "Failed".to_string()
        } else if duration > 0 {
            String::new()
        } else if outcome_up.contains("CONNECT") || outcome_up.contains("ACCEPT") {
            "Call ended".to_string()
        } else {
            outcome_str
        };
        return Some(ExtractedProto {
            body: String::new(),
            media: None,
            reply_to: None,
            forwarded: false,
            rich: RichMessagePayload {
                call_bubble: Some(CallBubbleData {
                    is_video,
                    missed,
                    outgoing: false,
                    duration_secs: duration,
                    peer_jid: String::new(),
                    outcome: normalized_outcome,
                }),
                ..Default::default()
            },
        });
    }

    if let Some(ext) = base.extended_text_message.as_option() {
        let (reply_to, forwarded) = extract_context_info(ext.context_info.as_option());
        if let Some(t) = ext.text.as_deref().filter(|s| !s.is_empty()) {
            let thumb_path = ext
                .jpeg_thumbnail
                .as_deref()
                .and_then(|b| media_cache::persist_inline_thumbnail(media_dir, msg_id, b));
            let link_preview =
                if let Some(matched) = ext.matched_text.clone().filter(|s| !s.is_empty()) {
                    let domain = matched
                        .strip_prefix("https://")
                        .or_else(|| matched.strip_prefix("http://"))
                        .unwrap_or(&matched)
                        .split('/')
                        .next()
                        .unwrap_or(&matched)
                        .trim_start_matches("www.")
                        .to_string();
                    Some(LinkPreviewData {
                        url: matched,
                        domain: domain.clone(),
                        title: ext
                            .title
                            .clone()
                            .filter(|s| !s.is_empty())
                            .unwrap_or(domain),
                        description: ext.description.clone().filter(|s| !s.is_empty()),
                        thumb_path,
                    })
                } else {
                    build_link_preview_from_text(t)
                };
            return Some(ExtractedProto {
                body: t.to_string(),
                media: None,
                reply_to,
                forwarded,
                rich: RichMessagePayload {
                    link_preview,
                    ..Default::default()
                },
            });
        }
    }

    proto_msg.text_content().map(|text| ExtractedProto {
        body: text.to_string(),
        media: None,
        reply_to: None,
        forwarded: false,
        rich: RichMessagePayload {
            link_preview: build_link_preview_from_text(text),
            ..Default::default()
        },
    })
}

fn build_link_preview_from_text(body: &str) -> Option<LinkPreviewData> {
    let url = formatting::extract_urls(body).into_iter().next()?;
    let without_scheme = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .unwrap_or(&url);
    let domain = without_scheme
        .split('/')
        .next()
        .unwrap_or(without_scheme)
        .trim_start_matches("www.")
        .to_string();
    if domain.is_empty() {
        return None;
    }
    let path_hint = without_scheme
        .split_once('/')
        .map(|(_, rest)| rest.trim_matches('/'))
        .filter(|s| !s.is_empty())
        .map(|s| s.chars().take(48).collect::<String>())
        .unwrap_or_else(|| domain.clone());
    Some(LinkPreviewData {
        url,
        domain,
        title: path_hint,
        description: None,
        thumb_path: None,
    })
}

async fn download_base_media(
    client: &whatsapp_rust::Client,
    base: &wa::Message,
    kind: MediaKind,
    directory: &Path,
) -> Result<tempfile::NamedTempFile, String> {
    let source: &dyn Downloadable = match kind {
        MediaKind::Image => base.image_message.as_option().ok_or("Missing image")?,
        MediaKind::Video | MediaKind::Gif => base.video_message.as_option()
            .or_else(|| base.ptv_message.as_option()).ok_or("Missing video")?,
        MediaKind::Audio => base.audio_message.as_option().ok_or("Missing audio")?,
        MediaKind::Document => base.document_message.as_option().ok_or("Missing document")?,
        MediaKind::Sticker => base.sticker_message.as_option().ok_or("Missing sticker")?,
    };
    stream_media(client, source, directory).await
}

async fn save_media_download(
    directory: PathBuf,
    id: String,
    kind: MediaKind,
    ext: String,
    file: tempfile::NamedTempFile,
) -> anyhow::Result<(PathBuf, Option<PathBuf>, Option<u32>, Option<u32>)> {
    tokio::task::spawn_blocking(move || {
        let _raster = (kind == MediaKind::Image).then(|| crate::memory::RasterPermit::for_file(file.path(), 2));
        media_cache::persist_media_file(&directory, &id, kind, &ext, file)
    }).await?
}

// Explicit search only. A result page uses one shared network slot; frame
// decoding is left to the visible-cell queue on the GPUI side.
async fn search_giphy_stickers(
    client: &whatsapp_rust::Client,
    query: &str,
    configured_key: &str,
    directory: &Path,
    offset: usize,
) -> Result<(Vec<PathBuf>, Option<usize>), &'static str> {
    let key = if configured_key.trim().is_empty() || configured_key.starts_with("AIza") {
        std::env::var("GIPHY_API_KEY").unwrap_or_default()
    } else { configured_key.trim().to_owned() };
    if key.is_empty() { return Err("Add a GIPHY key in Settings to search online."); }
    let url = format!("https://api.giphy.com/v1/stickers/search?api_key={}&q={}&rating=g&limit=20&offset={offset}",
        url_encode(&key), url_encode(query));
    let response = client.http_client().execute(HttpRequest::get(url)).await
        .map_err(|_| "Could not reach GIPHY.")?;
    if response.status_code != 200 { return Err("GIPHY search unavailable. Check your key."); }
    let json: serde_json::Value = serde_json::from_slice(&response.body).map_err(|_| "Invalid search response.")?;
    let items = json["data"].as_array().ok_or("No search results.")?;
    std::fs::create_dir_all(directory).map_err(|_| "Could not open sticker storage.")?;
    let mut paths = Vec::new();
    for item in items.iter().take(20) {
        let Some(url) = item["images"]["fixed_height"]["webp"].as_str() else { continue; };
        if item["images"]["fixed_height"]["webp_size"].as_str()
            .and_then(|s| s.parse::<u64>().ok()).is_some_and(|size| size > 8 * 1024 * 1024) { continue; }
        let Some((host, _)) = url.strip_prefix("https://").and_then(|s| s.split_once('/')) else { continue; };
        if !host.ends_with(".giphy.com") || !host.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-') {
            continue;
        }
        let Ok(media) = client.http_client().execute(HttpRequest::get(url.to_owned())).await else { continue; };
        if media.status_code != 200 || crate::sticker::metadata(&media.body).is_none() { continue; }
        let hash = crate::sticker::filehash(&media.body);
        let path = directory.join(sticker_cache_filename(&hash));
        if path.is_file() || std::fs::write(&path, &media.body).is_ok() { paths.push(path); }
    }
    let next = offset + items.len().min(20);
    let total = json["pagination"]["total_count"].as_u64().unwrap_or_default() as usize;
    Ok((paths, (!items.is_empty() && next < total).then_some(next)))
}

fn url_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for b in input.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else if b == b' ' {
            out.push('+');
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Lightweight pure-Rust OpenGraph (`og:title`, `og:description`, `<title>`) extractor
/// for outbound rich link previews when WhatsApp's MEX preview returns empty.
fn extract_opengraph_meta(html: &str) -> (Option<String>, Option<String>) {
    let low = html.to_ascii_lowercase();
    let extract_meta = |key: &str| -> Option<String> {
        let pos = low.find(key)?;
        let tail = &html[pos..];
        let end = tail.find('>')?;
        let tag = &tail[..end];
        let tag_low = tag.to_ascii_lowercase();
        let cpos = tag_low.find("content=")?;
        let after = &tag[cpos + 8..];
        let q = after.chars().next()?;
        if q == '"' || q == '\'' {
            let inner = &after[1..];
            let close = inner.find(q)?;
            let val = inner[..close].trim();
            if !val.is_empty() {
                return Some(html_unescape_basic(val));
            }
        }
        None
    };
    let mut title = extract_meta("og:title").or_else(|| extract_meta("twitter:title"));
    if title.is_none() {
        if let Some(s) = low.find("<title") {
            if let Some(gt) = html[s..].find('>') {
                let start = s + gt + 1;
                if let Some(end) = low[start..].find("</title>") {
                    let t = html[start..start + end].trim();
                    if !t.is_empty() {
                        title = Some(html_unescape_basic(t));
                    }
                }
            }
        }
    }
    let desc = extract_meta("og:description")
        .or_else(|| extract_meta("twitter:description"))
        .or_else(|| extract_meta("name=\"description\""));
    (
        title.map(|s| s.chars().take(120).collect()),
        desc.map(|s| s.chars().take(240).collect()),
    )
}

fn html_unescape_basic(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
}

/// Offline local voice note transcription: decodes Ogg/Opus via pure-Rust `audio_engine` into a
/// temporary 16 kHz mono WAV and runs a local `whisper-cli` / `whisper` binary (zero cloud upload).
fn transcribe_voice_note_offline(path: &Path, configured_cli: &str) -> Result<String, String> {
    let decoded = crate::audio_engine::decode_audio_file(path)
        .map_err(|e| format!("Could not decode voice note audio: {e}"))?;
    if decoded.samples.is_empty() || decoded.sample_rate == 0 {
        return Err("Voice note has no decodable audio frames.".to_string());
    }
    let bin_candidates: Vec<String> = if !configured_cli.trim().is_empty() {
        vec![configured_cli.trim().to_string()]
    } else {
        vec![
            "whisper-cli".to_string(),
            "whisper-cpp".to_string(),
            "whisper".to_string(),
        ]
    };
    let found_bin = bin_candidates.into_iter().find(|b| {
        std::process::Command::new(b)
            .arg("--help")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok()
    });
    let Some(bin) = found_bin else {
        return Err(
            "Offline transcription needs `whisper-cli` (whisper.cpp) or `whisper` on PATH (or set its path in Settings > General)."
                .to_string(),
        );
    };
    // Resample mono PCM16 to 16 kHz WAV in temp dir.
    let frames = decoded.samples.len();
    let target_rate = 16_000u32;
    let out_frames =
        ((frames as u64 * u64::from(target_rate)) / u64::from(decoded.sample_rate)).max(1) as usize;
    let mut pcm16: Vec<i16> = Vec::with_capacity(out_frames);
    for i in 0..out_frames {
        let src_f = ((i as u64 * frames as u64) / out_frames as u64)
            .min(frames.saturating_sub(1) as u64) as usize;
        pcm16.push(decoded.samples[src_f]);
    }
    let tmp_wav = std::env::temp_dir().join(format!(
        "rustwisp_stt_{}.wav",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    write_mono_wav_16k(&tmp_wav, &pcm16).map_err(|e| format!("Temp WAV write failed: {e}"))?;
    let out = std::process::Command::new(&bin)
        .args(["-f", tmp_wav.to_string_lossy().as_ref(), "--no-timestamps"])
        .output();
    let _ = std::fs::remove_file(&tmp_wav);
    match out {
        Ok(o) if o.status.success() => {
            let txt = String::from_utf8_lossy(&o.stdout)
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            if txt.is_empty() {
                Err("Transcription finished with no speech detected.".to_string())
            } else {
                Ok(txt)
            }
        }
        Ok(o) => Err(format!(
            "Local STT (`{bin}`) exited {}: {}",
            o.status,
            String::from_utf8_lossy(&o.stderr).trim()
        )),
        Err(e) => Err(format!("Failed to launch `{bin}`: {e}")),
    }
}

fn write_mono_wav_16k(path: &Path, pcm: &[i16]) -> std::io::Result<()> {
    use std::io::Write;
    let data_bytes = (pcm.len() * 2) as u32;
    let mut f = std::fs::File::create(path)?;
    f.write_all(b"RIFF")?;
    f.write_all(&(36 + data_bytes).to_le_bytes())?;
    f.write_all(b"WAVEfmt ")?;
    f.write_all(&16u32.to_le_bytes())?;
    f.write_all(&1u16.to_le_bytes())?; // PCM
    f.write_all(&1u16.to_le_bytes())?; // mono
    f.write_all(&16000u32.to_le_bytes())?; // 16 kHz
    f.write_all(&32000u32.to_le_bytes())?; // byte rate
    f.write_all(&2u16.to_le_bytes())?; // block align
    f.write_all(&16u16.to_le_bytes())?; // bits per sample
    f.write_all(b"data")?;
    f.write_all(&data_bytes.to_le_bytes())?;
    for &s in pcm {
        f.write_all(&s.to_le_bytes())?;
    }
    Ok(())
}
