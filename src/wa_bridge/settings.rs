use super::*;
use whatsapp_rust::wacore::iq::groups::MemberLinkMode;
use whatsapp_rust::wacore::stanza::groups::GroupNotificationAction as Action;
use whatsapp_rust::wacore::types::wire_enums::MemberShareHistoryMode;

pub(super) fn participant_notice(
    items: &[whatsapp_rust::wacore::iq::groups::ParticipantChangeResponse],
    success: &str,
) -> WaEvent {
    let changed = items.iter().filter(|item| item.is_ok()).count();
    if changed == 0 {
        WaEvent::Error("WhatsApp did not confirm the member change.".into())
    } else if changed != items.len() {
        WaEvent::Notice(format!("Updated {changed} of {} members.", items.len()))
    } else {
        WaEvent::Notice(success.into())
    }
}

pub(super) fn group_change(action: &Action) -> Option<ChatSetting> {
    use ChatSetting::Permission as Toggle;
    Some(match action {
        Action::Ephemeral { expiration, .. } => ChatSetting::Timer(*expiration),
        Action::Subject { subject, .. } => ChatSetting::Subject(subject.clone()),
        Action::Description { description, .. } => ChatSetting::Description(description.clone()),
        Action::Locked { .. } => Toggle(Permission::Locked, true),
        Action::Unlocked => Toggle(Permission::Locked, false),
        Action::Announce => Toggle(Permission::Announcements, true),
        Action::NotAnnounce => Toggle(Permission::Announcements, false),
        Action::MembershipApprovalMode { enabled, .. } => Toggle(Permission::Approval, *enabled),
        Action::MemberAddMode { mode, .. } => match mode.as_str() {
            "admin_add" => Toggle(Permission::AddMembers, true),
            "all_member_add" => Toggle(Permission::AddMembers, false),
            _ => return None,
        },
        Action::NoFrequentlyForwarded => Toggle(Permission::Forwarding, true),
        Action::FrequentlyForwardedOk => Toggle(Permission::Forwarding, false),
        Action::AllowAdminReports => Toggle(Permission::Reports, true),
        Action::NotAllowAdminReports => Toggle(Permission::Reports, false),
        Action::LimitSharingEnabled { .. } => Toggle(Permission::LimitSharing, true),
        _ => return None,
    })
}

pub(super) async fn update(
    client: &whatsapp_rust::Client,
    chat_jid: Jid,
    setting: ChatSetting,
    photo: Option<PathBuf>,
) -> WaEvent {
    let result = apply(client, &chat_jid, &setting, photo).await;
    match result {
        Ok(id) => WaEvent::ChatSettingChanged {
            chat_jid,
            setting,
            author: None,
            ts: now_unix_secs(),
            event_id: id.unwrap_or_else(|| {
                format!(
                    "local-{}",
                    SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_nanos()
                )
            }),
            local: true,
        },
        Err(error) => WaEvent::ChatSettingFailed {
            chat_jid,
            key: setting.key(),
            reason: error.to_string(),
        },
    }
}

async fn apply(
    client: &whatsapp_rust::Client,
    jid: &Jid,
    setting: &ChatSetting,
    photo: Option<PathBuf>,
) -> anyhow::Result<Option<String>> {
    let target = jid
        .as_str()
        .parse::<whatsapp_rust::prelude::Jid>()
        .map_err(|_| anyhow::anyhow!("Invalid chat address"))?;
    if !target.is_group() {
        let ChatSetting::Timer(secs) = setting else {
            anyhow::bail!("Select a group first")
        };
        let sent = client.set_chat_disappearing_timer(target, *secs).await?;
        return Ok(Some(sent.message_id.to_string()));
    }
    let groups = client.groups();
    match setting {
        ChatSetting::Timer(secs) => groups.set_ephemeral(target, *secs).await?,
        ChatSetting::Subject(name) => {
            groups
                .set_subject(target, GroupSubject::new(name.clone())?)
                .await?;
        }
        ChatSetting::Description(text) => {
            let description = text.clone().map(GroupDescription::new).transpose()?;
            groups
                .set_description(target, description, PreviousDescription::Resolve)
                .await?;
        }
        ChatSetting::MemberLabel(label) => {
            groups.update_member_label(target, label.clone()).await?
        }
        ChatSetting::Picture { removed: true } => {
            groups.remove_profile_picture(target).await?;
        }
        ChatSetting::Picture { removed: false } => {
            let path = photo.ok_or_else(|| anyhow::anyhow!("Choose an image"))?;
            let jpeg = tokio::task::spawn_blocking(move || {
                let file = std::fs::File::open(path)?;
                let img =
                    media_cache::decode_preview(std::io::BufReader::new(file), 96 * 1024 * 1024)
                        .ok_or_else(|| anyhow::anyhow!("Unsupported or oversized group photo"))?;
                let edge = img.width().min(img.height());
                let square = img.crop_imm(
                    (img.width() - edge) / 2,
                    (img.height() - edge) / 2,
                    edge,
                    edge,
                );
                media_cache::encode_jpeg_with_quality(&square, 640, 92)
            })
            .await??;
            let pic = groups.set_profile_picture(target, jpeg).await?;
            return Ok(Some(format!("icon-{}", pic.id)));
        }
        ChatSetting::Permission(permission, enabled) => {
            let on = *enabled;
            match permission {
                Permission::Locked => groups.set_locked(target, on).await?,
                Permission::Announcements => groups.set_announce(target, on).await?,
                Permission::Approval => {
                    let mode = if on {
                        MembershipApprovalMode::On
                    } else {
                        MembershipApprovalMode::Off
                    };
                    groups.set_membership_approval(target, mode).await?;
                }
                Permission::History => groups.set_group_history(target, on).await?,
                Permission::LimitSharing => groups.set_limit_sharing(&target, on).await?,
                Permission::AddMembers => {
                    let mode = if on {
                        MemberAddMode::AdminAdd
                    } else {
                        MemberAddMode::AllMemberAdd
                    };
                    groups.set_member_add_mode(target, mode).await?;
                }
                Permission::Forwarding => groups.set_no_frequently_forwarded(target, on).await?,
                Permission::Reports => groups.set_allow_admin_reports(target, on).await?,
                Permission::InviteLinks => {
                    let mode = if on {
                        MemberLinkMode::AdminLink
                    } else {
                        MemberLinkMode::AllMemberLink
                    };
                    groups.set_member_link_mode(&target, mode).await?;
                }
                Permission::ShareHistory => {
                    let mode = if on {
                        MemberShareHistoryMode::AdminShare
                    } else {
                        MemberShareHistoryMode::AllMemberShare
                    };
                    groups.set_member_share_history_mode(&target, mode).await?;
                }
            }
        }
    }
    Ok(None)
}
