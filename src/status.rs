use crate::runtime::normalize_phone;
use crate::types::{ContactRecord, StatusAudience, StatusUpdateItem};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

pub fn reading_ms(body: &str) -> f32 {
    let words = body.split_whitespace().take(75).count();
    (2000. + 250. * words as f32).clamp(5000., 20000.)
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq)]
pub struct Audience {
    pub mode: StatusAudience,
    pub selected: HashSet<String>,
}

impl Default for Audience {
    fn default() -> Self {
        // Missing or corrupt preferences must not broaden a private audience.
        Self {
            mode: StatusAudience::AllowList,
            selected: HashSet::new(),
        }
    }
}

impl Audience {
    // whatsapp-rust's privacy flag does not filter the actual recipients.
    pub fn recipients(&self, contacts: &[(String, String)]) -> Vec<String> {
        contacts
            .iter()
            .filter(|(jid, _)| match self.mode {
                StatusAudience::Contacts => true,
                StatusAudience::AllowList => self.selected.contains(jid),
                StatusAudience::DenyList => !self.selected.contains(jid),
            })
            .map(|(jid, _)| jid.clone())
            .collect()
    }
}

pub fn saved_contacts<'a>(
    records: impl Iterator<Item = &'a ContactRecord>,
    is_self: impl Fn(&str) -> bool,
) -> Vec<(String, String)> {
    let mut contacts = HashMap::new();
    for record in records {
        let name = record.saved_name.trim();
        let phone = normalize_phone(&record.phone);
        if name.is_empty() || !(6..=15).contains(&phone.len()) {
            continue;
        }
        let jid = format!("{phone}@s.whatsapp.net");
        if !is_self(&jid) {
            contacts.insert(jid, name.to_owned());
        }
    }
    let mut rows: Vec<_> = contacts.into_iter().collect();
    rows.sort_by_cached_key(|(jid, name)| (name.to_lowercase(), jid.clone()));
    rows
}

pub struct Group<'a> {
    pub items: Vec<&'a StatusUpdateItem>,
    pub own: bool,
    pub muted: bool,
    pub first_unseen: Option<usize>,
}

impl<'a> Group<'a> {
    pub fn start(&self) -> &'a StatusUpdateItem {
        self.items[self.first_unseen.unwrap_or(0)]
    }
}

// Incoming rows are newest first. Keep that contact order, but play each
// sender's updates oldest first, even when different senders interleave.
pub fn groups<'a>(
    updates: &'a [StatusUpdateItem],
    seen: &HashSet<String>,
    key: impl Fn(&str) -> String,
    own: impl Fn(&str) -> bool,
    muted: impl Fn(&str) -> bool,
) -> Vec<Group<'a>> {
    let mut groups: Vec<Group<'a>> = Vec::new();
    let mut by_sender = HashMap::new();
    for update in updates {
        let sender = key(&update.sender_jid);
        let i = *by_sender.entry(sender).or_insert_with(|| {
            groups.push(Group {
                items: Vec::new(),
                own: own(&update.sender_jid),
                muted: muted(&update.sender_jid),
                first_unseen: None,
            });
            groups.len() - 1
        });
        groups[i].items.push(update);
    }
    for group in &mut groups {
        group.items.reverse();
        group.first_unseen = group.items.iter().position(|st| !seen.contains(&st.id));
    }
    groups
}

pub fn adjacent<'a>(groups: &[Group<'a>], current: &str, forward: bool) -> Option<&'a str> {
    let (group, index) = groups.iter().find_map(|g| {
        g.items
            .iter()
            .position(|st| st.id == current)
            .map(|i| (g, i))
    })?;
    if !forward {
        return Some(&group.items[index.saturating_sub(1)].id);
    }
    if let Some(next) = group.items.get(index + 1) {
        return Some(&next.id);
    }
    if group.muted || group.own {
        return None;
    }
    groups
        .iter()
        .find(|g| !std::ptr::eq(*g, group) && !g.own && !g.muted && g.first_unseen.is_some())
        .map(|g| g.start().id.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reading_time_grows_for_long_updates_but_remains_bounded() {
        assert_eq!(reading_ms(""), 5000.);
        assert_eq!(reading_ms(&"word ".repeat(24)), 8000.);
        assert_eq!(reading_ms(&"word ".repeat(200)), 20000.);
    }

    #[test]
    fn recipients_are_explicit_saved_unique_and_not_limited_by_chat_order() {
        let mut records: Vec<_> = (0..205)
            .map(|i| ContactRecord {
                key: i.to_string(),
                phone: format!("628123{i:03}"),
                saved_name: format!("Name {i}"),
                username: String::new(),
                push_name: String::new(),
            })
            .collect();
        records[1].saved_name.clear();
        records[2].phone = "status@broadcast".into();
        records.push(records[3].clone());
        let contacts = saved_contacts(records.iter(), |jid| jid == "628123000@s.whatsapp.net");
        let mut audience = Audience::default();
        assert!(audience.recipients(&contacts).is_empty());
        let target = "628123204@s.whatsapp.net".to_string();
        audience
            .selected
            .extend([target.clone(), "unknown@lid".into()]);
        assert_eq!(audience.recipients(&contacts), [target.clone()]);
        audience.mode = StatusAudience::DenyList;
        assert_eq!(audience.recipients(&contacts).len(), 201);
        assert!(!audience.recipients(&contacts).contains(&target));
        audience.mode = StatusAudience::Contacts;
        assert_eq!(audience.recipients(&contacts).len(), 202);
    }

    #[test]
    fn playback_orders_by_sender_and_skips_viewed_muted_and_self() {
        let rows: Vec<_> = ["a3", "m1", "b1", "a2", "c1", "s1", "a1"]
            .iter()
            .map(|id| StatusUpdateItem {
                id: id.to_string(),
                sender_jid: id[..1].into(),
                sender_name: String::new(),
                body: String::new(),
                ts: 100,
                media: None,
                background_argb: None,
            })
            .collect();
        let groups = groups(
            &rows,
            &HashSet::from(["a1".into(), "b1".into()]),
            str::to_owned,
            |j| j == "s",
            |j| j == "m",
        );
        assert_eq!(groups[0].start().id, "a2");
        assert_eq!(adjacent(&groups, "a2", false), Some("a1"));
        assert_eq!(adjacent(&groups, "a2", true), Some("a3"));
        assert_eq!(adjacent(&groups, "a3", true), Some("c1"));
        assert_eq!(adjacent(&groups, "s1", true), None);
        assert_eq!(adjacent(&groups, "m1", true), None);
    }
}
