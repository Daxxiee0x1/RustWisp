use crate::types::{DisappearingTimer, GroupInfoData};

#[derive(Debug, Clone, Copy, Eq, PartialEq, Ord, PartialOrd)]
pub enum Permission {
    Locked,
    Announcements,
    Approval,
    History,
    LimitSharing,
    AddMembers,
    Forwarding,
    Reports,
    InviteLinks,
    ShareHistory,
}

impl Permission {
    pub const ALL: [Self; 10] = [
        Self::Locked,
        Self::Announcements,
        Self::Approval,
        Self::History,
        Self::LimitSharing,
        Self::AddMembers,
        Self::Forwarding,
        Self::Reports,
        Self::InviteLinks,
        Self::ShareHistory,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Self::Locked => "locked",
            Self::Announcements => "announcements",
            Self::Approval => "approval",
            Self::History => "history",
            Self::LimitSharing => "privacy",
            Self::AddMembers => "add_members",
            Self::Forwarding => "forwarding",
            Self::Reports => "reports",
            Self::InviteLinks => "invite_links",
            Self::ShareHistory => "share_history",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Locked => "Lock group settings",
            Self::Announcements => "Announcement mode",
            Self::Approval => "Approve new members",
            Self::History => "Share group history",
            Self::LimitSharing => "Advanced chat privacy",
            Self::AddMembers => "Restrict adding members",
            Self::Forwarding => "Limit frequently forwarded messages",
            Self::Reports => "Allow reports to admins",
            Self::InviteLinks => "Restrict invite links",
            Self::ShareHistory => "Restrict history sharing",
        }
    }

    pub fn explanation(self, enabled: bool) -> &'static str {
        match (self, enabled) {
            (Self::Locked, true) => "Only admins can edit group info",
            (Self::Locked, false) => "All members can edit group info",
            (Self::Announcements, true) => "Only admins can send messages",
            (Self::Announcements, false) => "All members can send messages",
            (Self::Approval, true) => "New members need admin approval",
            (Self::Approval, false) => "New members can join without approval",
            (Self::History, true) => "Group history sharing is on",
            (Self::History, false) => "Group history sharing is off",
            (Self::LimitSharing, true) => "Advanced chat privacy is on",
            (Self::LimitSharing, false) => "Advanced chat privacy is off",
            (Self::AddMembers, true) => "Only admins can add members",
            (Self::AddMembers, false) => "All members can add members",
            (Self::Forwarding, true) => "Frequently forwarded messages are restricted",
            (Self::Forwarding, false) => "Frequently forwarded messages are allowed",
            (Self::Reports, true) => "Members can report messages to admins",
            (Self::Reports, false) => "Reports to admins are off",
            (Self::InviteLinks, true) => "Only admins can share invite links",
            (Self::InviteLinks, false) => "All members can share invite links",
            (Self::ShareHistory, true) => "Only admins can share message history",
            (Self::ShareHistory, false) => "All members can share message history",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChatSetting {
    Timer(u32),
    Permission(Permission, bool),
    Subject(String),
    Description(Option<String>),
    Picture { removed: bool },
    MemberLabel(String),
}

impl ChatSetting {
    pub fn key(&self) -> &'static str {
        match self {
            Self::Timer(_) => "timer",
            Self::Permission(permission, _) => permission.key(),
            Self::Subject(_) => "subject",
            Self::Description(_) => "description",
            Self::Picture { .. } => "picture",
            Self::MemberLabel(_) => "member_label",
        }
    }

    pub fn notice(&self, actor: &str, previous_secs: u32) -> String {
        match self {
            Self::Timer(0) => format!("{actor} turned off disappearing messages."),
            Self::Timer(secs) => {
                let duration = DisappearingTimer::label_for_seconds(*secs);
                let action = if previous_secs == 0 {
                    "turned on disappearing messages"
                } else {
                    "updated the message timer"
                };
                format!(
                    "{actor} {action}. New messages will disappear {duration} after they’re sent, except when kept."
                )
            }
            Self::Permission(permission, enabled) => {
                format!(
                    "{actor} changed the group settings. {}.",
                    permission.explanation(*enabled)
                )
            }
            Self::Subject(_) => format!("{actor} changed the group name."),
            Self::Description(None) => format!("{actor} removed the group description."),
            Self::Description(Some(_)) => format!("{actor} changed the group description."),
            Self::Picture { removed: true } => format!("{actor} removed the group icon."),
            Self::Picture { removed: false } => format!("{actor} changed the group icon."),
            Self::MemberLabel(_) => format!("{actor} updated a member tag."),
        }
    }
}

impl GroupInfoData {
    pub fn is_announcement(&self) -> bool {
        self.permissions.contains(&Permission::Announcements)
    }

    pub fn apply_setting(&mut self, change: &ChatSetting) {
        match change {
            ChatSetting::Permission(permission, true) => {
                self.permissions.insert(*permission);
            }
            ChatSetting::Permission(permission, false) => {
                self.permissions.remove(permission);
            }
            ChatSetting::Subject(name) => self.subject.clone_from(name),
            ChatSetting::Description(text) => self.description = text.clone().unwrap_or_default(),
            ChatSetting::Timer(secs) => self.disappearing_secs = *secs,
            ChatSetting::Picture { .. } | ChatSetting::MemberLabel(_) => {}
        }
    }
}
