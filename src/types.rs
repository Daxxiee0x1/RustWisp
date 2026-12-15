#![allow(dead_code)]
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fmt;
use std::path::{Path, PathBuf};

/// Strongly typed WhatsApp JID (e.g. `14155550192@s.whatsapp.net` or `<id>@g.us`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Jid(String);

impl Jid {
    pub fn new(raw: impl Into<String>) -> Self {
        Self(raw.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Jid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Strongly typed WhatsApp message identifier.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MessageId(String);

impl MessageId {
    pub fn new(raw: impl Into<String>) -> Self {
        Self(raw.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Enum over boolean for message ownership/direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MessageDirection {
    Incoming,
    Outgoing,
}

impl MessageDirection {
    pub fn as_i64(self) -> i64 {
        match self {
            Self::Incoming => 0,
            Self::Outgoing => 1,
        }
    }

    pub fn from_i64(value: i64) -> Self {
        if value == 0 {
            Self::Incoming
        } else {
            Self::Outgoing
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default, Serialize, Deserialize)]
pub enum MessageStatus {
    Pending = 0,
    #[default]
    Sent = 1,
    Delivered = 2,
    Read = 3,
    Played = 4,
}

impl MessageStatus {
    pub fn as_i64(self) -> i64 {
        self as i64
    }

    pub fn from_i64(value: i64) -> Self {
        match value {
            0 => Self::Pending,
            1 => Self::Sent,
            2 => Self::Delivered,
            3 => Self::Read,
            4 => Self::Played,
            _ => Self::Sent,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageReaction {
    pub sender_jid: String,
    pub emoji: String,
}

impl MessageReaction {
    pub fn set(list: &mut Vec<Self>, sender: &str, emoji: &str) {
        list.retain(|r| r.sender_jid != sender);
        if !emoji.trim().is_empty() {
            let index = if sender == "You" { 0 } else { list.len() };
            list.insert(index, Self { sender_jid: sender.into(), emoji: emoji.into() });
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplyQuote {
    pub message_id: String,
    pub sender: String,
    pub preview: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PollOptionData {
    pub name: String,
    pub votes: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PollVoteRecord {
    pub voter_jid: String,
    pub selected_options: Vec<String>,
    pub ts: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageReceiptEntry {
    pub participant_jid: String,
    pub status: MessageStatus,
    pub ts: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContactNote {
    pub id: String,
    pub chat_jid: String,
    pub content: String,
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PollData {
    pub question: String,
    pub options: Vec<PollOptionData>,
    pub selectable_count: u32,
    #[serde(default)]
    pub my_selected: Vec<usize>,
    #[serde(default)]
    pub creator_jid: String,
    #[serde(default)]
    pub message_secret: Vec<u8>,
    #[serde(default)]
    pub is_quiz: bool,
    #[serde(default)]
    pub voter_records: Vec<PollVoteRecord>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventData {
    pub name: String,
    pub description: Option<String>,
    pub start_time: Option<i64>,
    pub location: Option<String>,
    pub join_link: Option<String>,
    #[serde(default)]
    pub my_rsvp: Option<String>,
    #[serde(default)]
    pub creator_jid: String,
    #[serde(default)]
    pub message_secret: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContactCardData {
    pub display_name: String,
    pub phone: String,
    pub vcard: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocationData {
    pub latitude: f64,
    pub longitude: f64,
    pub name: Option<String>,
    pub address: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkPreviewData {
    pub url: String,
    pub domain: String,
    pub title: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub thumb_path: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProductCardData {
    pub product_id: String,
    pub business_owner_jid: String,
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub price_display: String,
    #[serde(default)]
    pub retailer_id: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub thumb_path: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrderCardData {
    pub order_id: String,
    pub token: String,
    pub seller_jid: String,
    pub title: String,
    pub item_count: i32,
    pub total_display: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub thumb_path: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupInviteCardData {
    pub group_jid: String,
    pub group_name: String,
    pub invite_code: String,
    pub expiration: i64,
    #[serde(default)]
    pub caption: Option<String>,
    #[serde(default)]
    pub admin_jid: String,
    #[serde(default)]
    pub thumb_path: Option<PathBuf>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LiveLocationData {
    pub latitude: f64,
    pub longitude: f64,
    #[serde(default)]
    pub caption: Option<String>,
    #[serde(default)]
    pub accuracy_meters: Option<u32>,
    #[serde(default)]
    pub speed_mps: Option<f32>,
    #[serde(default)]
    pub sequence_number: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InteractiveCardData {
    #[serde(default)]
    pub header: Option<String>,
    pub body: String,
    #[serde(default)]
    pub footer: Option<String>,
    #[serde(default)]
    pub buttons: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommentMeta {
    pub parent_msg_id: String,
    #[serde(default)]
    pub parent_sender: String,
    #[serde(default)]
    pub parent_preview: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallBubbleData {
    #[serde(default)]
    pub is_video: bool,
    #[serde(default)]
    pub missed: bool,
    #[serde(default)]
    pub outgoing: bool,
    #[serde(default)]
    pub duration_secs: u64,
    #[serde(default)]
    pub peer_jid: String,
    #[serde(default)]
    pub outcome: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ViewOnceDownloadMeta {
    #[serde(default)]
    pub direct_path: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub media_key: Vec<u8>,
    #[serde(default)]
    pub file_sha256: Vec<u8>,
    #[serde(default)]
    pub file_enc_sha256: Vec<u8>,
    #[serde(default)]
    pub file_length: u64,
    #[serde(default)]
    pub sender_jid: Option<String>,
    #[serde(default)]
    pub from_me: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RichMessagePayload {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setting_notice: Option<String>,
    #[serde(default)]
    pub poll: Option<PollData>,
    #[serde(default)]
    pub event: Option<EventData>,
    #[serde(default)]
    pub contact: Option<ContactCardData>,
    #[serde(default)]
    pub location: Option<LocationData>,
    #[serde(default)]
    pub link_preview: Option<LinkPreviewData>,
    #[serde(default)]
    pub view_once: bool,
    #[serde(default)]
    pub view_once_opened: bool,
    #[serde(default)]
    pub view_once_unavailable: bool,
    #[serde(default)]
    pub view_once_meta: Option<ViewOnceDownloadMeta>,
    // Store only the encrypted download descriptor, not the protocol message or thumbnail.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub download_meta: Option<ViewOnceDownloadMeta>,
    #[serde(default)]
    pub original_document_name: bool,
    #[serde(default)]
    pub is_ptt: bool,
    #[serde(default)]
    pub kept: bool,
    #[serde(default)]
    pub label_ids: Vec<String>,
    #[serde(default)]
    pub audio_waveform: Vec<u8>,
    #[serde(default)]
    pub audio_duration_secs: u32,
    #[serde(default)]
    pub is_ptv: bool,
    #[serde(default)]
    pub video_duration_secs: u32,
    #[serde(default)]
    pub doc_page_count: u32,
    #[serde(default)]
    pub product: Option<ProductCardData>,
    #[serde(default)]
    pub order: Option<OrderCardData>,
    #[serde(default)]
    pub group_invite: Option<GroupInviteCardData>,
    #[serde(default)]
    pub live_location: Option<LiveLocationData>,
    #[serde(default)]
    pub interactive: Option<InteractiveCardData>,
    #[serde(default)]
    pub comment: Option<CommentMeta>,
    #[serde(default)]
    pub undecryptable: bool,
    #[serde(default)]
    pub call_bubble: Option<CallBubbleData>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BusinessProfileInfo {
    pub description: Option<String>,
    pub address: Option<String>,
    pub email: Option<String>,
    pub websites: Vec<String>,
    pub category: Option<String>,
    pub hours_summary: Option<String>,
    pub cover_photo_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CustomChatList {
    pub id: String,
    pub name: String,
    pub chat_jids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallLinkPreviewData {
    pub token: String,
    pub is_video: bool,
    pub creator_jid: String,
    pub waiting_room_enabled: bool,
    pub is_admin: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupInvitePreviewData {
    pub jid: String,
    pub subject: String,
    pub description: String,
    pub participant_count: usize,
    pub invite_code: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommunitySubgroupItem {
    pub jid: String,
    pub subject: String,
    pub participant_count: Option<u32>,
    pub is_default_announcement: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AccountKind {
    Unknown,
    Personal,
    Business(BusinessProfileInfo),
}

impl AccountKind {
    pub fn is_business(&self) -> bool {
        matches!(self, Self::Business(_))
    }

    pub fn business_info(&self) -> Option<&BusinessProfileInfo> {
        match self {
            Self::Business(info) => Some(info),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BusinessLabel {
    pub id: String,
    pub name: String,
    pub color: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogProduct {
    pub id: String,
    pub retailer_id: Option<String>,
    pub name: String,
    pub description: String,
    pub price_display: String,
    pub url: Option<String>,
    pub image_path: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogCollection {
    pub id: String,
    pub name: String,
    pub products: Vec<CatalogProduct>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrderSummary {
    pub order_id: String,
    pub total_display: String,
    pub items: Vec<(String, u64, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupJoinRequest {
    pub jid: String,
    pub requested_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BotDirectoryItem {
    pub jid: String,
    pub name: String,
    pub persona_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IncomingCallOffer {
    pub call_id: String,
    pub from_jid: String,
    pub is_video: bool,
    pub is_group: bool,
    pub received_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CartItem {
    pub product: CatalogProduct,
    pub quantity: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BusinessCategoryItem {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiModeItem {
    pub mode_id: String,
    pub title: String,
    pub subtitle: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum VoipVideoSourceMode {
    #[default]
    Camera,
    ScreenShare,
}

impl VoipVideoSourceMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Camera => "Camera",
            Self::ScreenShare => "Screen",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveCallState {
    pub call_id: String,
    pub peer_jid: String,
    pub peer_name: String,
    pub is_video: bool,
    pub is_group: bool,
    pub muted: bool,
    pub status_text: String,
    pub started_at: i64,
    pub hand_raised: bool,
    pub screen_sharing: bool,
    pub approval_required: bool,
    pub waiting_users: Vec<String>,
    pub rtt_ms: Option<u32>,
    pub last_reaction: Option<String>,
    pub peer_muted: bool,
    pub peer_hand_raised: bool,
    pub rtp_packets: u32,
    pub audio_frames: u32,
    pub concealed_frames: u32,
    pub codec_label: String,
    pub participants_count: usize,
    pub video_sending: bool,
    pub video_upgrade_pending: bool,
    pub video_source_mode: VoipVideoSourceMode,
    pub local_speaking: bool,
    pub peer_speaking: bool,
    pub quality_bars: u8,
    pub bitrate_kbps: u32,
    pub packet_loss_pct: u8,
    pub participants: Vec<String>,
    pub active_speaker_jid: Option<String>,
    pub camera_error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PinDurationChoice {
    Hours24,
    Days7,
    Days30,
    Always,
}

impl PinDurationChoice {
    pub const ALL: [Self; 4] = [Self::Hours24, Self::Days7, Self::Days30, Self::Always];

    pub fn label(self) -> &'static str {
        match self {
            Self::Hours24 => "24h",
            Self::Days7 => "7d",
            Self::Days30 => "30d",
            Self::Always => "Indefinite",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum StatusAudience {
    Contacts,
    AllowList,
    DenyList,
}

impl StatusAudience {
    pub const ALL: [Self; 3] = [Self::Contacts, Self::AllowList, Self::DenyList];

    pub fn label(self) -> &'static str {
        match self {
            Self::Contacts => "My contacts",
            Self::AllowList => "Only share with...",
            Self::DenyList => "Contacts except...",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusFont {
    System,
    Serif,
    Script,
    Handwritten,
    Display,
}

impl StatusFont {
    pub const ALL: [Self; 5] = [
        Self::System,
        Self::Serif,
        Self::Script,
        Self::Handwritten,
        Self::Display,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::System => "Sans",
            Self::Serif => "Serif",
            Self::Script => "Script",
            Self::Handwritten => "Hand",
            Self::Display => "Bold",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatColorTheme {
    Default,
    Emerald,
    OceanBlue,
    RoyalViolet,
    SunsetCoral,
    RosePink,
    AmberGold,
    TealBreeze,
    SlateMono,
    ForestNight,
}

impl ChatColorTheme {
    pub const ALL: [Self; 10] = [
        Self::Default,
        Self::Emerald,
        Self::OceanBlue,
        Self::RoyalViolet,
        Self::SunsetCoral,
        Self::RosePink,
        Self::AmberGold,
        Self::TealBreeze,
        Self::SlateMono,
        Self::ForestNight,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::Default => "",
            Self::Emerald => "Emerald",
            Self::OceanBlue => "Default-Blue@Minimal",
            Self::RoyalViolet => "Royal-Violet@Tonal",
            Self::SunsetCoral => "Sunset-Coral@Tonal",
            Self::RosePink => "Rose-Pink@Minimal",
            Self::AmberGold => "Amber-Gold@Tonal",
            Self::TealBreeze => "Teal-Breeze@Minimal",
            Self::SlateMono => "Slate-Mono@Minimal",
            Self::ForestNight => "Forest-Night@Tonal",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Default => "Default",
            Self::Emerald => "Emerald",
            Self::OceanBlue => "Ocean",
            Self::RoyalViolet => "Violet",
            Self::SunsetCoral => "Coral",
            Self::RosePink => "Rose",
            Self::AmberGold => "Amber",
            Self::TealBreeze => "Teal",
            Self::SlateMono => "Slate",
            Self::ForestNight => "Forest",
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw {
            "Emerald" => Self::Emerald,
            "Default-Blue@Minimal" => Self::OceanBlue,
            "Royal-Violet@Tonal" => Self::RoyalViolet,
            "Sunset-Coral@Tonal" => Self::SunsetCoral,
            "Rose-Pink@Minimal" => Self::RosePink,
            "Amber-Gold@Tonal" => Self::AmberGold,
            "Teal-Breeze@Minimal" => Self::TealBreeze,
            "Slate-Mono@Minimal" => Self::SlateMono,
            "Forest-Night@Tonal" => Self::ForestNight,
            _ => Self::Default,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallLogEntry {
    pub call_id: String,
    pub peer_jid: String,
    pub peer_name: String,
    pub is_video: bool,
    pub from_me: bool,
    pub missed: bool,
    pub ts: i64,
    pub duration_secs: u64,
    pub outcome: String,
}

#[derive(Debug, Clone)]
pub struct StatusUpdateItem {
    pub id: String,
    pub sender_jid: String,
    pub sender_name: String,
    pub body: String,
    pub ts: i64,
    pub media: Option<MediaAttachment>,
    pub background_argb: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirectoryChannelItem {
    pub jid: String,
    pub name: String,
    pub description: String,
    pub subscribers: u64,
    pub verified: bool,
    pub invite_code: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReportedGroupMessageItem {
    pub message_id: String,
    pub reporter_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelItem {
    pub jid: String,
    pub name: String,
    pub description: String,
    pub subscribers: u64,
    pub muted: bool,
    pub verified: bool,
    pub invite_code: Option<String>,
    pub is_admin: bool,
    pub last_preview: String,
    pub last_ts: i64,
    pub unread_count: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelPost {
    pub poll_options: Vec<String>,
    pub server_id: u64,
    pub message_id: String,
    pub body: String,
    pub ts: i64,
    pub views: Option<u64>,
    pub reactions: Vec<(String, u64)>,
    pub media_label: Option<String>,
    pub media_kind: Option<MediaKind>,
    pub thumb_path: Option<PathBuf>,
    pub local_path: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScheduledMessage {
    pub id: String,
    pub chat_jid: String,
    pub body: String,
    pub send_at: i64,
    pub reveal_key_id: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmojiCategory {
    Recents,
    Smileys,
    People,
    Animals,
    Food,
    Travel,
    Activities,
    Objects,
    Symbols,
    Flags,
}

impl EmojiCategory {
    pub const ALL: [Self; 10] = [
        Self::Recents,
        Self::Smileys,
        Self::People,
        Self::Animals,
        Self::Food,
        Self::Travel,
        Self::Activities,
        Self::Objects,
        Self::Symbols,
        Self::Flags,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Recents => "Recent",
            Self::Smileys => "Smileys",
            Self::People => "People",
            Self::Animals => "Nature",
            Self::Food => "Food",
            Self::Travel => "Travel",
            Self::Activities => "Activity",
            Self::Objects => "Objects",
            Self::Symbols => "Symbols",
            Self::Flags => "Flags",
        }
    }

    pub fn group(self) -> Option<emojis::Group> {
        match self {
            Self::Recents => None,
            Self::Smileys => Some(emojis::Group::SmileysAndEmotion),
            Self::People => Some(emojis::Group::PeopleAndBody),
            Self::Animals => Some(emojis::Group::AnimalsAndNature),
            Self::Food => Some(emojis::Group::FoodAndDrink),
            Self::Travel => Some(emojis::Group::TravelAndPlaces),
            Self::Activities => Some(emojis::Group::Activities),
            Self::Objects => Some(emojis::Group::Objects),
            Self::Symbols => Some(emojis::Group::Symbols),
            Self::Flags => Some(emojis::Group::Flags),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EmojiSkinTone {
    Default,
    Light,
    MediumLight,
    Medium,
    MediumDark,
    Dark,
}

impl EmojiSkinTone {
    pub const ALL: [Self; 6] = [
        Self::Default,
        Self::Light,
        Self::MediumLight,
        Self::Medium,
        Self::MediumDark,
        Self::Dark,
    ];

    pub fn to_crate(self) -> emojis::SkinTone {
        match self {
            Self::Default => emojis::SkinTone::Default,
            Self::Light => emojis::SkinTone::Light,
            Self::MediumLight => emojis::SkinTone::MediumLight,
            Self::Medium => emojis::SkinTone::Medium,
            Self::MediumDark => emojis::SkinTone::MediumDark,
            Self::Dark => emojis::SkinTone::Dark,
        }
    }

    pub fn swatch_rgb(self) -> (f32, f32, f32) {
        match self {
            Self::Default => (0.98, 0.80, 0.22),
            Self::Light => (0.98, 0.86, 0.75),
            Self::MediumLight => (0.90, 0.72, 0.56),
            Self::Medium => (0.78, 0.56, 0.39),
            Self::MediumDark => (0.58, 0.38, 0.24),
            Self::Dark => (0.36, 0.24, 0.16),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommunityItem {
    pub jid: String,
    pub name: String,
    pub description: String,
    pub subgroups: Vec<(String, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupMemberInfo {
    pub jid: String,
    pub display: String,
    pub phone_digits: String,
    pub lid_user: String,
    pub is_admin: bool,
    pub is_super_admin: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupInfoData {
    pub jid: String,
    pub subject: String,
    pub description: String,
    pub participants: Vec<GroupMemberInfo>,
    pub permissions: std::collections::BTreeSet<crate::chat_settings::Permission>,
    pub disappearing_secs: u32,
    pub i_am_participant: bool,
    pub i_am_admin: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusViewerRow {
    pub viewer_jid: String,
    pub ts: i64,
    pub liked: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ChatActivityKind {
    #[default]
    Idle,
    Typing,
    RecordingAudio,
}

#[derive(Debug, Clone, Default)]
pub struct ContactPresence {
    pub online: bool,
    pub last_seen: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MuteDuration {
    Hours8,
    Week1,
    Always,
    Unmute,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AutoDownloadConfig {
    pub photos: bool,
    pub documents: bool,
    pub audio: bool,
    pub videos: bool,
}

impl Default for AutoDownloadConfig {
    fn default() -> Self {
        Self {
            photos: true,
            documents: true,
            audio: true,
            videos: false,
        }
    }
}

impl AutoDownloadConfig {
    pub fn allows(self, kind: MediaKind) -> bool {
        match kind {
            MediaKind::Image | MediaKind::Sticker => self.photos,
            MediaKind::Document => self.documents,
            MediaKind::Audio => self.audio,
            MediaKind::Video | MediaKind::Gif => self.videos,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaKind {
    Image,
    Video,
    Document,
    Audio,
    Sticker,
    Gif,
}

impl MediaKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Image => "image",
            Self::Video => "video",
            Self::Document => "document",
            Self::Audio => "audio",
            Self::Sticker => "sticker",
            Self::Gif => "gif",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "image" => Some(Self::Image),
            "video" => Some(Self::Video),
            "document" => Some(Self::Document),
            "audio" => Some(Self::Audio),
            "sticker" => Some(Self::Sticker),
            "gif" => Some(Self::Gif),
            _ => None,
        }
    }

    pub fn sidebar_label(self) -> &'static str {
        match self {
            Self::Image => "Photo",
            Self::Video => "Video",
            Self::Document => "Document",
            Self::Audio => "Audio",
            Self::Sticker => "Sticker",
            Self::Gif => "GIF",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaAttachment {
    pub kind: MediaKind,
    pub local_path: Option<PathBuf>,
    pub thumb_path: Option<PathBuf>,
    pub file_name: Option<String>,
    pub mime_type: Option<String>,
    pub file_size: u64,
    pub width: Option<u32>,
    pub height: Option<u32>,
}

impl MediaAttachment {
    pub fn preview_path(&self) -> Option<&Path> {
        self.thumb_path.as_deref().or(self.local_path.as_deref())
    }

    pub fn extension_badge(&self) -> String {
        if let Some(name) = &self.file_name {
            if let Some(ext) = Path::new(name).extension().and_then(|e| e.to_str()) {
                let upper = ext.trim().to_ascii_uppercase();
                if !upper.is_empty() && upper.len() <= 5 {
                    return upper;
                }
            }
        }
        match self.kind {
            MediaKind::Image => "IMG".to_string(),
            MediaKind::Video => "MP4".to_string(),
            MediaKind::Audio => "AUD".to_string(),
            MediaKind::Sticker => "WEBP".to_string(),
            MediaKind::Gif => "GIF".to_string(),
            MediaKind::Document => "FILE".to_string(),
        }
    }

    pub fn sidebar_preview(&self, caption: &str) -> String {
        let trimmed = caption.trim();
        match self.kind {
            MediaKind::Document => {
                let name = crate::formatting::document_name(self.file_name.as_deref(), None, self.mime_type.as_deref());
                if trimmed.is_empty() {
                    format!("Document: {name}")
                } else {
                    format!("Document: {name} - {trimmed}")
                }
            }
            other => {
                let label = other.sidebar_label();
                if trimmed.is_empty() {
                    label.to_string()
                } else {
                    format!("{label}: {trimmed}")
                }
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsSection {
    MetaOne,
    BusinessTools,
    General,
    Account,
    Privacy,
    Chats,
    VideoVoice,
    Notifications,
    KeyboardShortcuts,
    HelpAndFeedback,
}

impl SettingsSection {
    /// Exact menu order matching WhatsApp Desktop Business (with Meta One and Business tools)
    /// and WhatsApp Desktop Personal (without the two business-only rows).
    pub fn for_account(kind: &AccountKind) -> Vec<Self> {
        let mut list = Vec::with_capacity(10);
        if kind.is_business() {
            list.push(Self::MetaOne);
            list.push(Self::BusinessTools);
        }
        list.extend([
            Self::General,
            Self::Account,
            Self::Privacy,
            Self::Chats,
            Self::VideoVoice,
            Self::Notifications,
            Self::KeyboardShortcuts,
            Self::HelpAndFeedback,
        ]);
        list
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::MetaOne => "Meta One",
            Self::BusinessTools => "Business tools",
            Self::General => "General",
            Self::Account => "Account",
            Self::Privacy => "Privacy",
            Self::Chats => "Chats",
            Self::VideoVoice => "Video & voice",
            Self::Notifications => "Notifications",
            Self::KeyboardShortcuts => "Keyboard shortcuts",
            Self::HelpAndFeedback => "Help and feedback",
        }
    }

    pub fn subtitle(self) -> &'static str {
        match self {
            Self::MetaOne => "Manage subscription features across Meta",
            Self::BusinessTools => "Quick replies, labels, catalogue",
            Self::General => "Startup and close",
            Self::Account => "Security notifications, account info",
            Self::Privacy => "Blocked contacts, disappearing messages",
            Self::Chats => "Theme, wallpaper, chat settings",
            Self::VideoVoice => "Camera, microphone & speakers",
            Self::Notifications => "Messages, groups, calls, sounds",
            Self::KeyboardShortcuts => "Quick actions",
            Self::HelpAndFeedback => "Help centre, contact us, privacy policy",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppTheme {
    Dark,
    Light,
}

impl AppTheme {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Dark => "dark",
            Self::Light => "light",
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw {
            "light" => Self::Light,
            _ => Self::Dark,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaletteStyle {
    Refreshed,
    ClassicTeal,
}

impl PaletteStyle {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Refreshed => "refreshed",
            Self::ClassicTeal => "classic",
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw {
            "classic" => Self::ClassicTeal,
            _ => Self::Refreshed,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Refreshed => "2025 Charcoal",
            Self::ClassicTeal => "Classic Teal",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AppLockTimeout {
    Never,
    Mins1,
    Mins5,
    Mins15,
    Mins60,
}

impl AppLockTimeout {
    pub const ALL: [Self; 5] = [
        Self::Never,
        Self::Mins1,
        Self::Mins5,
        Self::Mins15,
        Self::Mins60,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Never => "0",
            Self::Mins1 => "1",
            Self::Mins5 => "5",
            Self::Mins15 => "15",
            Self::Mins60 => "60",
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw {
            "1" => Self::Mins1,
            "5" => Self::Mins5,
            "15" => Self::Mins15,
            "60" => Self::Mins60,
            _ => Self::Never,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Never => "Manual only",
            Self::Mins1 => "1 min",
            Self::Mins5 => "5 min",
            Self::Mins15 => "15 min",
            Self::Mins60 => "1 hour",
        }
    }

    pub fn as_secs(self) -> Option<u64> {
        match self {
            Self::Never => None,
            Self::Mins1 => Some(60),
            Self::Mins5 => Some(300),
            Self::Mins15 => Some(900),
            Self::Mins60 => Some(3600),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WallpaperPreset {
    Default,
    MidnightSlate,
    ForestCharcoal,
    WarmStone,
}

impl WallpaperPreset {
    pub const ALL: [Self; 4] = [
        Self::Default,
        Self::MidnightSlate,
        Self::ForestCharcoal,
        Self::WarmStone,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::MidnightSlate => "slate",
            Self::ForestCharcoal => "forest",
            Self::WarmStone => "stone",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Default => "Default",
            Self::MidnightSlate => "Slate",
            Self::ForestCharcoal => "Forest",
            Self::WarmStone => "Stone",
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw {
            "slate" => Self::MidnightSlate,
            "forest" => Self::ForestCharcoal,
            "stone" => Self::WarmStone,
            _ => Self::Default,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisappearingTimer {
    Off,
    Hours24,
    Days7,
    Days90,
}

impl DisappearingTimer {
    pub const ALL: [Self; 4] = [Self::Off, Self::Hours24, Self::Days7, Self::Days90];

    pub fn label_for_seconds(secs: u32) -> String {
        Self::ALL
            .into_iter()
            .find(|timer| timer.as_seconds() == secs)
            .map_or_else(
                || format!("{secs} seconds"),
                |timer| timer.label().to_owned(),
            )
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Hours24 => "24h",
            Self::Days7 => "7d",
            Self::Days90 => "90d",
        }
    }

    pub fn as_seconds(self) -> u32 {
        match self {
            Self::Off => 0,
            Self::Hours24 => 86_400,
            Self::Days7 => 604_800,
            Self::Days90 => 7_776_000,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Hours24 => "24 hours",
            Self::Days7 => "7 days",
            Self::Days90 => "90 days",
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw {
            "24h" => Self::Hours24,
            "7d" => Self::Days7,
            "90d" => Self::Days90,
            _ => Self::Off,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkPlatformMode {
    WebBrowser,
    Desktop,
    AndroidTablet,
    Ipad,
}

impl LinkPlatformMode {
    pub const ALL: [Self; 4] = [
        Self::WebBrowser,
        Self::Desktop,
        Self::AndroidTablet,
        Self::Ipad,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::WebBrowser => "web",
            Self::Desktop => "desktop",
            Self::AndroidTablet => "android_tablet",
            Self::Ipad => "ipad",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::WebBrowser => "Web (Default)",
            Self::Desktop => "Desktop",
            Self::AndroidTablet => "Android Tablet",
            Self::Ipad => "iPad",
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw {
            "desktop" => Self::Desktop,
            "android_tablet" => Self::AndroidTablet,
            "ipad" => Self::Ipad,
            _ => Self::WebBrowser,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrivacyAudience {
    Everyone,
    MyContacts,
    Nobody,
}

impl PrivacyAudience {
    pub const ALL: [Self; 3] = [Self::Everyone, Self::MyContacts, Self::Nobody];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Everyone => "everyone",
            Self::MyContacts => "contacts",
            Self::Nobody => "nobody",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Everyone => "Everyone",
            Self::MyContacts => "My contacts",
            Self::Nobody => "Nobody",
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw {
            "everyone" => Self::Everyone,
            "nobody" => Self::Nobody,
            _ => Self::MyContacts,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppSettings {
    pub start_at_login: bool,
    pub replace_text_with_emoji: bool,
    pub security_notifications: bool,
    pub read_receipts: bool,
    pub app_lock_enabled: bool,
    pub app_lock_hash: String,
    pub app_lock_timeout: AppLockTimeout,
    pub last_seen: PrivacyAudience,
    pub profile_photo_visibility: PrivacyAudience,
    pub about_visibility: PrivacyAudience,
    pub online_visibility_everyone: bool,
    pub group_add_visibility: PrivacyAudience,
    pub call_add_known_only: bool,
    pub messages_contacts_only: bool,
    pub defense_mode_enabled: bool,
    pub time_format_24h: bool,
    pub keep_chats_archived: bool,
    pub link_platform_mode: LinkPlatformMode,
    pub disappearing_timer: DisappearingTimer,
    pub theme: AppTheme,
    pub palette_style: PaletteStyle,
    pub wallpaper: WallpaperPreset,
    pub show_doodles: bool,
    pub enter_is_send: bool,
    pub auto_download_photos: bool,
    pub auto_download_documents: bool,
    pub auto_download_audio: bool,
    pub auto_download_videos: bool,
    pub tenor_gifs_enabled: bool,
    pub gif_api_key: String,
    pub recent_emojis: Vec<String>,
    pub notify_messages: bool,
    pub notify_groups: bool,
    pub notify_calls: bool,
    pub notify_previews: bool,
    pub notify_reactions: bool,
    pub incoming_sounds: bool,
    pub outgoing_sounds: bool,
    pub disable_link_previews: bool,
    pub reduced_motion: bool,
    pub custom_bg_path: String,
    pub custom_bg_color: String,
    pub custom_bg_dim: u8,
    pub minimize_to_tray: bool,
    pub audio_input_device: String,
    pub audio_output_device: String,
    pub sidebar_width: u16,
    pub protect_ip_in_calls: bool,
    pub chat_lock_hide_chats: bool,
    pub away_message_enabled: bool,
    pub away_message_text: String,
    pub away_schedule: AutoReplySchedule,
    pub away_audience: AutoReplyAudience,
    pub away_audience_jids: Vec<String>,
    pub greeting_message_enabled: bool,
    pub greeting_message_text: String,
    pub greeting_audience: AutoReplyAudience,
    pub greeting_audience_jids: Vec<String>,
    pub whisper_cli_path: String,
    // RustWisp Power Features (non-WA Web extensions)
    pub anti_revoke_enabled: bool,
    pub fts5_super_search_enabled: bool,
    pub auto_transcribe_voice_notes: bool,
    pub split_pane_enabled: bool,
    pub unified_inbox_enabled: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            start_at_login: false,
            replace_text_with_emoji: true,
            security_notifications: true,
            read_receipts: true,
            app_lock_enabled: false,
            app_lock_hash: String::new(),
            app_lock_timeout: AppLockTimeout::Mins15,
            last_seen: PrivacyAudience::MyContacts,
            profile_photo_visibility: PrivacyAudience::MyContacts,
            about_visibility: PrivacyAudience::MyContacts,
            online_visibility_everyone: true,
            group_add_visibility: PrivacyAudience::MyContacts,
            call_add_known_only: false,
            messages_contacts_only: false,
            defense_mode_enabled: false,
            time_format_24h: true,
            keep_chats_archived: true,
            link_platform_mode: LinkPlatformMode::WebBrowser,
            disappearing_timer: DisappearingTimer::Off,
            theme: AppTheme::Dark,
            palette_style: PaletteStyle::Refreshed,
            wallpaper: WallpaperPreset::Default,
            show_doodles: true,
            enter_is_send: true,
            auto_download_photos: true,
            auto_download_documents: true,
            auto_download_audio: true,
            auto_download_videos: false,
            tenor_gifs_enabled: false,
            gif_api_key: String::new(),
            recent_emojis: vec![
                "👍".into(),
                "❤️".into(),
                "😂".into(),
                "🙏".into(),
                "🔥".into(),
                "😊".into(),
                "😮".into(),
                "😢".into(),
            ],
            notify_messages: true,
            notify_groups: true,
            notify_calls: true,
            notify_previews: true,
            notify_reactions: true,
            incoming_sounds: true,
            outgoing_sounds: false,
            disable_link_previews: false,
            reduced_motion: false,
            custom_bg_path: String::new(),
            custom_bg_color: String::new(),
            custom_bg_dim: 35,
            minimize_to_tray: cfg!(any(
                target_os = "windows",
                target_os = "macos",
                target_os = "linux"
            )),
            audio_input_device: String::new(),
            audio_output_device: String::new(),
            sidebar_width: 360,
            protect_ip_in_calls: false,
            chat_lock_hide_chats: false,
            away_message_enabled: false,
            away_message_text: "Thanks for your message. I'm currently away and will reply soon."
                .to_string(),
            away_schedule: AutoReplySchedule::Always,
            away_audience: AutoReplyAudience::Everyone,
            away_audience_jids: Vec::new(),
            greeting_message_enabled: false,
            greeting_message_text: "Welcome! Thanks for reaching out. How can we help you today?"
                .to_string(),
            greeting_audience: AutoReplyAudience::NotInContacts,
            greeting_audience_jids: Vec::new(),
            whisper_cli_path: String::new(),
            anti_revoke_enabled: false,
            fts5_super_search_enabled: true,
            auto_transcribe_voice_notes: false,
            split_pane_enabled: true,
            unified_inbox_enabled: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RevokedArchiveEntry {
    pub msg_id: String,
    pub chat_jid: String,
    pub sender: String,
    pub original_body: String,
    pub media_path: Option<String>,
    pub original_ts: i64,
    pub revoked_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SuperSearchHit {
    pub account_id: String,
    pub account_label: String,
    pub is_business: bool,
    pub chat_jid: String,
    pub msg_id: String,
    pub sender: String,
    pub body: String,
    pub transcript: String,
    pub ts: i64,
    pub is_voice_note: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncedStickerItem {
    pub filehash: String,
    pub local_path: PathBuf,
    pub is_favorite: bool,
    pub updated_at: i64,
}

impl AppSettings {
    pub fn auto_download_config(&self) -> AutoDownloadConfig {
        AutoDownloadConfig {
            photos: self.auto_download_photos,
            documents: self.auto_download_documents,
            audio: self.auto_download_audio,
            videos: self.auto_download_videos,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuickReply {
    pub id: String,
    pub shortcut: String,
    pub message: String,
}

/// Rich contact record storing saved address-book name, WhatsApp `@username`, push name, and E.164 phone.
/// Enables exact WhatsApp Web mention priority: Saved Name -> `@username` -> `~PushName` -> `+Phone`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ContactRecord {
    pub key: String,
    pub phone: String,
    pub saved_name: String,
    pub username: String,
    pub push_name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AutoReplySchedule {
    Always,
    OutsideBusinessHours,
    CustomWindow { start_mins: u16, end_mins: u16 },
}

impl AutoReplySchedule {
    pub fn label(self) -> &'static str {
        match self {
            Self::Always => "Always send",
            Self::OutsideBusinessHours => "Outside business hours",
            Self::CustomWindow { .. } => "Custom schedule",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AutoReplyAudience {
    Everyone,
    NotInContacts,
    EveryoneExcept,
    OnlySendTo,
}

impl AutoReplyAudience {
    pub const ALL: [Self; 4] = [
        Self::Everyone,
        Self::NotInContacts,
        Self::EveryoneExcept,
        Self::OnlySendTo,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Everyone => "Everyone",
            Self::NotInContacts => "Everyone not in address book",
            Self::EveryoneExcept => "Everyone except...",
            Self::OnlySendTo => "Only send to...",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SharableEventItem {
    pub id: String,
    pub name: String,
    pub description: String,
    pub location: String,
    pub start_ts: i64,
    pub invite_url: Option<String>,
    pub guest_count: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CrmCustomerProfile {
    pub jid: String,
    pub name: String,
    pub phone: String,
    pub email: String,
    pub notes: String,
    pub outcome_status: String,
    pub custom_fields: Vec<(String, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatAssignmentItem {
    pub chat_jid: String,
    pub agent_id: String,
    pub agent_name: String,
    pub opened: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TeamInviteItem {
    pub id: String,
    pub email_or_phone: String,
    pub role: String,
    pub status: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmartReplySuggestion {
    pub text: String,
    pub tone: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BotProfileDetail {
    pub jid: String,
    pub persona_id: String,
    pub name: String,
    pub tagline: String,
    pub description: String,
    pub category: String,
    pub prompts: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelCategoryPreview {
    pub category: String,
    pub channels: Vec<DirectoryChannelItem>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelEnforcementItem {
    pub id: String,
    pub reason: String,
    pub state: String,
    pub ts: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CtwaAdPageItem {
    pub page_id: String,
    pub name: String,
    pub account_type: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CtwaReachEstimate {
    pub daily_min: u64,
    pub daily_max: u64,
    pub summary: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BroadcastCampaignItem {
    pub id: String,
    pub name: String,
    pub message: String,
    pub recipient_count: usize,
    pub delivered_count: usize,
    pub ts: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InteractiveReplyKind {
    QuickReplyButton,
    ListSelection,
    FlowSubmission,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlurStrength {
    Soft,
    Heavy,
    Solid,
}

impl BlurStrength {
    pub const ALL: [Self; 3] = [Self::Soft, Self::Heavy, Self::Solid];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Soft => "soft",
            Self::Heavy => "heavy",
            Self::Solid => "solid",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Soft => "Soft",
            Self::Heavy => "Heavy",
            Self::Solid => "Solid",
        }
    }

    pub fn parse(raw: &str) -> Self {
        match raw {
            "soft" => Self::Soft,
            "solid" => Self::Solid,
            _ => Self::Heavy,
        }
    }

    pub fn sigma_px(self) -> f32 {
        match self {
            Self::Soft => 4.2,
            Self::Heavy => 7.2,
            Self::Solid => 11.0,
        }
    }

    pub fn image_sigma(self) -> f32 {
        match self {
            Self::Soft => 5.0,
            Self::Heavy => 9.5,
            Self::Solid => 15.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrivacyBlurField {
    Master,
    Messages,
    Previews,
    Contacts,
    ProfilePics,
    Media,
    MediaGallery,
    Composer,
    UnblurOnHover,
}

/// Standalone hover-to-reveal Privacy Blur configuration (kept separate from main Settings).
/// Mirrors Privacy Extension for WhatsApp Web (`jbojhlhhggfmmkpefknmbdhlaghehini`) granular controls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PrivacyBlurConfig {
    pub enabled: bool,
    pub blur_messages: bool,
    pub blur_previews: bool,
    pub blur_contacts: bool,
    pub blur_profile_pics: bool,
    pub blur_media: bool,
    pub blur_media_gallery: bool,
    pub blur_composer: bool,
    pub unblur_on_hover: bool,
    pub strength: BlurStrength,
}

impl Default for PrivacyBlurConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            blur_messages: true,
            blur_previews: true,
            blur_contacts: true,
            blur_profile_pics: true,
            blur_media: true,
            blur_media_gallery: true,
            blur_composer: false,
            unblur_on_hover: true,
            strength: BlurStrength::Heavy,
        }
    }
}

const APP_LOCK_SALT: &str = "wa-native-rust::app-lock::v1::";

pub fn hash_app_lock_passcode(passcode: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(APP_LOCK_SALT.as_bytes());
    hasher.update(passcode.as_bytes());
    let digest = hasher.finalize();
    let mut out = String::with_capacity(digest.len() * 2);
    for b in digest {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

pub fn verify_app_lock_passcode(passcode: &str, stored_hash: &str) -> bool {
    if stored_hash.is_empty() {
        return true;
    }
    hash_app_lock_passcode(passcode) == stored_hash
}

pub fn format_file_size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    let b = bytes as f64;
    if bytes < 1024 {
        format!("{bytes} B")
    } else if b < MB {
        format!("{:.1} KB", b / KB)
    } else if b < GB {
        format!("{:.1} MB", b / MB)
    } else {
        format!("{:.2} GB", b / GB)
    }
}

pub fn infer_mime_and_ext(path: &Path) -> (String, String) {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    let mime = match ext.as_str() {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "mp4" | "m4v" => "video/mp4",
        "mov" => "video/quicktime",
        "webm" => "video/webm",
        "mkv" => "video/x-matroska",
        "mp3" => "audio/mpeg",
        "ogg" | "opus" => "audio/ogg; codecs=opus",
        "wav" => "audio/wav",
        "m4a" => "audio/mp4",
        "pdf" => "application/pdf",
        "txt" | "log" | "md" => "text/plain",
        "csv" => "text/csv",
        "json" => "application/json",
        "zip" => "application/zip",
        "7z" => "application/x-7z-compressed",
        "rar" => "application/vnd.rar",
        "doc" => "application/msword",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xls" => "application/vnd.ms-excel",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "ppt" => "application/vnd.ms-powerpoint",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        _ => "application/octet-stream",
    };
    (mime.to_string(), ext)
}

pub fn is_video_extension(path: &Path) -> bool {
    matches!(
        path.extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .as_deref(),
        Some("mp4" | "mov" | "m4v" | "webm" | "mkv")
    )
}

pub fn is_image_extension(path: &Path) -> bool {
    matches!(
        path.extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .as_deref(),
        Some("png" | "jpg" | "jpeg" | "webp" | "gif")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn business_and_personal_settings_match_account_kind() {
        let biz =
            SettingsSection::for_account(&AccountKind::Business(BusinessProfileInfo::default()));
        assert_eq!(biz.len(), 10);
        assert_eq!(biz[0], SettingsSection::MetaOne);
        assert_eq!(biz[1], SettingsSection::BusinessTools);
        assert_eq!(biz[2], SettingsSection::General);
        assert_eq!(biz[9], SettingsSection::HelpAndFeedback);

        let personal = SettingsSection::for_account(&AccountKind::Personal);
        assert_eq!(personal.len(), 8);
        assert_eq!(personal[0], SettingsSection::General);
        assert!(!personal.contains(&SettingsSection::MetaOne));
        assert!(!personal.contains(&SettingsSection::BusinessTools));
        assert_eq!(personal[7], SettingsSection::HelpAndFeedback);
    }

    #[test]
    fn app_lock_passcode_hashing_verifies_exact_match() {
        let hash = hash_app_lock_passcode("s3cr3t-pin");
        assert!(verify_app_lock_passcode("s3cr3t-pin", &hash));
        assert!(!verify_app_lock_passcode("wrong", &hash));
    }

    #[test]
    fn format_file_size_scales_cleanly() {
        assert_eq!(format_file_size(512), "512 B");
        assert_eq!(format_file_size(2048), "2.0 KB");
        assert_eq!(format_file_size(3 * 1024 * 1024), "3.0 MB");
    }

    #[test]
    fn infer_mime_handles_common_extensions() {
        let (mime, ext) = infer_mime_and_ext(Path::new("invoice.PDF"));
        assert_eq!(mime, "application/pdf");
        assert_eq!(ext, "pdf");
        assert!(is_video_extension(Path::new("clip.mp4")));
        assert!(is_image_extension(Path::new("shot.PNG")));
    }
}
