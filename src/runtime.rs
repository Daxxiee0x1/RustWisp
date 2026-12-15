use crate::types::{GroupInfoData, Jid};
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

pub const AUTO_MEDIA_LIMIT: u64 = 25 * 1024 * 1024;

use crate::types::ChatActivityKind;

#[derive(Default)]
pub struct Activities {
    chats: HashMap<String, HashMap<String, (ChatActivityKind, Instant)>>,
}

impl Activities {
    const TTL: Duration = Duration::from_secs(7);

    pub fn update(&mut self, chat: &str, sender: String, kind: ChatActivityKind, now: Instant) -> bool {
        if kind == ChatActivityKind::Idle {
            let Some(group) = self.chats.get_mut(chat) else { return false };
            let changed = group.remove(&sender).is_some();
            if group.is_empty() { self.chats.remove(chat); }
            return changed;
        }
        self.chats.entry(chat.to_owned()).or_default().insert(sender, (kind, now))
            .is_none_or(|(old, time)| old != kind || now >= time + Self::TTL)
    }

    pub fn active<'a>(&'a self, chat: &str, now: Instant)
        -> impl Iterator<Item = (&'a str, ChatActivityKind)> + 'a
    {
        self.chats.get(chat).into_iter().flatten().filter_map(move |(sender, &(kind, time))| {
            (now < time + Self::TTL).then_some((sender.as_str(), kind))
        })
    }

    pub fn next_deadline(&self) -> Option<Instant> {
        self.chats.values().flat_map(|senders| senders.values())
            .map(|(_, at)| *at + Self::TTL).min()
    }

    pub fn expire(&mut self, now: Instant) -> bool {
        let mut changed = false;
        self.chats.retain(|_, group| {
            let old = group.len();
            group.retain(|_, (_, time)| now < *time + Self::TTL);
            changed |= group.len() != old;
            !group.is_empty()
        });
        changed
    }

    pub fn clear_chat(&mut self, chat: &str) { self.chats.remove(chat); }
}

#[cfg(test)]
mod activity_tests {
    use super::*;
    use ChatActivityKind::*;

    #[test]
    fn timeout_rechecks_renewed_activity_and_preserves_other_senders() {
        let mut state = Activities::default();
        let t = Instant::now();
        state.update("group", "a".into(), Typing, t);
        state.update("group", "b".into(), Typing, t);
        state.update("group", "a".into(), RecordingAudio, t + Duration::from_secs(5));
        assert!(state.expire(t + Duration::from_secs(7)));
        assert_eq!(state.active("group", t + Duration::from_secs(8)).collect::<Vec<_>>(), [("a", RecordingAudio)]);
        assert!(state.update("group", "a".into(), Idle, t + Duration::from_secs(9)));
        assert_eq!(state.next_deadline(), None);
    }
}

#[derive(Default)]
pub struct Downloads(Mutex<HashSet<(Jid, String)>>);

pub struct DownloadLease {
    active: Arc<Downloads>,
    key: (Jid, String),
}
impl Downloads {
    pub fn contains(&self, chat: &Jid, id: &str) -> bool {
        self.0
            .lock()
            .is_ok_and(|items| items.contains(&(chat.clone(), id.to_owned())))
    }
    pub fn begin(self: &Arc<Self>, chat: &Jid, id: &str) -> Option<DownloadLease> {
        let mut active = self.0.lock().ok()?;
        let key = (chat.clone(), id.to_owned());
        if active.len() >= 64 || !active.insert(key.clone()) {
            return None;
        }
        Some(DownloadLease {
            active: Arc::clone(self),
            key,
        })
    }
}
impl Drop for DownloadLease {
    fn drop(&mut self) {
        if let Ok(mut active) = self.active.0.lock() {
            active.remove(&self.key);
        }
    }
}

#[derive(Default)]
pub struct Requests(HashMap<String, Instant>);
impl Requests {
    pub const TIMEOUT: Duration = Duration::from_secs(90);

    pub fn expire(&mut self, key: &str) -> bool {
        if self.0.get(key).is_some_and(|until| *until <= Instant::now()) {
            self.0.remove(key);
            return true;
        }
        false
    }

    pub fn active(&self, key: &str) -> bool {
        self.0.get(key).is_some_and(|until| *until > Instant::now())
    }
    pub fn insert(&mut self, key: String) -> bool {
        let now = Instant::now();
        if self.0.get(&key).is_some_and(|until| *until > now) {
            return false;
        }
        if self.0.len() >= 1024 {
            self.0.retain(|_, until| *until > now);
        }
        if self.0.len() >= 1024 {
            return false;
        }
        self.0.insert(key, now + Self::TIMEOUT);
        true
    }
    pub fn remove(&mut self, key: &str) {
        self.0.remove(key);
    }
}

#[derive(Default)]
pub struct Groups {
    cached: HashMap<String, (Instant, Arc<GroupInfoData>)>,
    pending: HashMap<String, (Instant, u64)>,
    serial: u64,
}
impl Groups {
    pub fn retain_active(&mut self, primary: Option<&Jid>, secondary: Option<&Jid>) {
        self.cached.retain(|key, _| {
            [primary, secondary].into_iter().flatten().any(|jid| jid.as_str() == key)
        });
    }

    pub fn get(&self, jid: &str) -> Option<Arc<GroupInfoData>> {
        self.cached.get(jid).map(|(_, info)| Arc::clone(info))
    }
    pub fn request(&mut self, jid: &str) -> Option<u64> {
        if self
            .cached
            .get(jid)
            .is_some_and(|(t, _)| t.elapsed() < Duration::from_secs(300))
        {
            return None;
        }
        self.pending
            .retain(|_, (t, _)| t.elapsed() < Duration::from_secs(45));
        if self.pending.contains_key(jid) || self.pending.len() >= 32 {
            return None;
        }
        self.serial += 1;
        self.pending
            .insert(jid.to_owned(), (Instant::now(), self.serial));
        Some(self.serial)
    }
    pub fn invalidate(&mut self, jid: &str) {
        self.pending.remove(jid);
        self.cached.remove(jid);
    }
    pub fn apply_setting(
        &mut self,
        jid: &str,
        change: &crate::chat_settings::ChatSetting,
    ) -> Option<Arc<GroupInfoData>> {
        // A metadata request started before this update must not reset its switches.
        self.pending.remove(jid);
        let (_, info) = self.cached.get_mut(jid)?;
        Arc::make_mut(info).apply_setting(change);
        Some(info.clone())
    }
    pub fn complete(&mut self, serial: u64, info: GroupInfoData) -> Option<Arc<GroupInfoData>> {
        if self.pending.get(&info.jid)?.1 != serial {
            return None;
        }
        self.pending.remove(&info.jid);
        if self.cached.len() >= 32
            && let Some(k) = self
                .cached
                .iter()
                .min_by_key(|(_, v)| v.0)
                .map(|(k, _)| k.clone())
        {
            self.cached.remove(&k);
        }
        let info = Arc::new(info);
        self.cached
            .insert(info.jid.clone(), (Instant::now(), Arc::clone(&info)));
        Some(info)
    }
}

pub fn routes_to_other(target: &Jid, other: Option<&Jid>) -> bool {
    other == Some(target)
}

pub fn current_page(selected: Option<&str>, current: u64, jid: &str, serial: u64) -> bool {
    selected == Some(jid) && current == serial
}

pub fn merge_posts(
    rows: &mut Vec<crate::types::ChannelPost>,
    posts: Vec<crate::types::ChannelPost>,
) {
    for mut p in posts {
        if let Some(old) = rows.iter_mut().find(|old| {
            (p.server_id != 0 && old.server_id == p.server_id)
                || (!p.message_id.is_empty() && p.message_id == old.message_id)
        }) {
            if p.body.trim().is_empty() {
                p.body = std::mem::take(&mut old.body);
            }
            if p.local_path.is_none() {
                p.local_path = old.local_path.take();
            }
            if p.thumb_path.is_none() {
                p.thumb_path = old.thumb_path.take();
            }
            if p.media_kind.is_none() {
                p.media_kind = old.media_kind;
            }
            if p.media_label.is_none() {
                p.media_label = old.media_label.take();
            }
            if p.poll_options.is_empty() {
                p.poll_options = std::mem::take(&mut old.poll_options);
            }
            if p.message_id.is_empty() {
                p.message_id = std::mem::take(&mut old.message_id);
            }
            if p.server_id == 0 {
                p.server_id = old.server_id;
            }
            *old = p;
        } else {
            rows.push(p);
        }
    }
    rows.sort_by_key(|p| std::cmp::Reverse((p.ts, p.server_id)));
}

pub fn normalize_subgroups(root: &str, rows: &mut Vec<crate::types::CommunitySubgroupItem>) {
    rows.sort_by_key(|s| !s.is_default_announcement);
    let mut seen = std::collections::HashSet::new();
    rows.retain(|s| s.jid != root && seen.insert(s.jid.clone()));
}

#[cfg(test)]
mod tests {
    use super::*;
    fn info(jid: &str) -> GroupInfoData {
        GroupInfoData {
            jid: jid.into(),
            subject: String::new(),
            description: String::new(),
            participants: vec![],
            permissions: Default::default(),
            disappearing_secs: 0,
            i_am_participant: true,
            i_am_admin: false,
        }
    }
    #[test]
    fn concurrent_downloads_are_isolated_and_retry_after_cancellation() {
        let downloads = Arc::new(Downloads::default());
        let a = Jid::new("a");
        let b = Jid::new("b");
        let worker = downloads.begin(&a, "id").unwrap();
        assert!(downloads.begin(&a, "id").is_none());
        let _other = downloads.begin(&b, "id").unwrap();
        drop(worker);
        assert!(downloads.begin(&a, "id").is_some());
    }
    #[test]
    fn dedup_and_retry() {
        let mut g = Requests::default();
        assert!(g.insert("a".into()));
        assert!(!g.insert("a".into()));
        g.remove("a");
        assert!(g.insert("a".into()));
    }
    #[test]
    fn invalidate_inflight() {
        let mut g = Groups::default();
        let first = g.request("a").unwrap();
        assert!(g.request("a").is_none());
        g.invalidate("a");
        let next = g.request("a").unwrap();
        assert!(g.complete(first, info("a")).is_none());
        assert!(g.complete(next, info("a")).is_some());
        assert!(g.request("a").is_none());
        assert!(g.get("b").is_none());
    }
    #[test]
    fn group_changes_are_reversible_and_supersede_inflight_metadata() {
        use crate::chat_settings::{ChatSetting, Permission};
        let mut groups = Groups::default();
        let jid = "settings@g.us";
        let serial = groups.request(jid).unwrap();
        groups.complete(serial, info(jid)).unwrap();
        groups.cached.get_mut(jid).unwrap().0 -= Duration::from_secs(301);
        let stale = groups.request(jid).unwrap();
        let mut keys = HashSet::new();
        for permission in Permission::ALL {
            assert!(keys.insert(permission.key()));
            let on = ChatSetting::Permission(permission, true);
            let off = ChatSetting::Permission(permission, false);
            assert_ne!(on.notice("You", 0), off.notice("You", 0));
            let changed = groups.apply_setting(jid, &on).unwrap();
            assert!(changed.permissions.contains(&permission));
            assert_eq!(
                changed.is_announcement(),
                permission == Permission::Announcements
            );
            groups.apply_setting(jid, &off).unwrap();
            assert!(groups.get(jid).unwrap().permissions.is_empty());
        }
        groups
            .apply_setting(jid, &ChatSetting::Timer(7_776_000))
            .unwrap();
        assert!(groups.complete(stale, info(jid)).is_none());
        assert_eq!(groups.get(jid).unwrap().disappearing_secs, 7_776_000);
        groups.apply_setting(jid, &ChatSetting::Timer(0)).unwrap();
        assert_eq!(groups.get(jid).unwrap().disappearing_secs, 0);
    }

    #[test]
    fn bounded_groups() {
        let mut g = Groups::default();
        for i in 0..50 {
            let k = i.to_string();
            let n = g.request(&k).unwrap();
            g.complete(n, info(&k));
        }
        assert_eq!(g.cached.len(), 32);
    }
    #[test]
    fn route_by_chat() {
        let b = Jid::new("b");
        assert!(routes_to_other(&b, Some(&b)));
        assert!(!routes_to_other(&Jid::new("a"), Some(&b)));
        assert!(!routes_to_other(&b, None));
    }

    #[test]
    fn stale_channel_page_cannot_end_a_new_fetch() {
        assert!(!current_page(Some("a"), 3, "a", 1));
        assert!(!current_page(Some("a"), 3, "b", 3));
        assert!(!current_page(None, 3, "a", 3));
        assert!(current_page(Some("a"), 3, "a", 3));
    }
    #[test]
    fn expired_requests_release_capacity() {
        let mut requests = Requests::default();
        for n in 0..1024 {
            assert!(requests.insert(n.to_string()));
        }
        assert!(!requests.insert("another".into()));
        requests.0.insert("1".into(), Instant::now());
        assert!(requests.insert("another".into()));
        assert_eq!(requests.0.len(), 1024);
    }

    #[test]
    fn hierarchy_excludes_root_and_deduplicates() {
        let mk = |id: &str, ann| crate::types::CommunitySubgroupItem {
            jid: id.into(),
            subject: "Group".into(),
            participant_count: None,
            is_default_announcement: ann,
        };
        let mut rows = vec![
            mk("root", false),
            mk("a", false),
            mk("b", true),
            mk("a", false),
        ];
        normalize_subgroups("root", &mut rows);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].jid, "b");
    }
    #[test]
    fn channel_replay_preserves_caption_and_order() {
        let mk = |id: u64, ts: i64, body: &str| crate::types::ChannelPost {
            poll_options: vec![],
            server_id: id,
            message_id: id.to_string(),
            body: body.into(),
            ts,
            views: None,
            reactions: vec![],
            media_label: None,
            media_kind: None,
            thumb_path: None,
            local_path: None,
        };
        let mut rows = vec![mk(1, 9, "caption")];
        merge_posts(
            &mut rows,
            vec![mk(3, 9, "new"), mk(1, 9, ""), mk(2, 8, "old")],
        );
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].server_id, 3);
        assert_eq!(rows[1].body, "caption");
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaneId {
    Primary,
    Secondary,
}

impl PaneId {
    pub fn is_focused(self, right_focused: bool) -> bool {
        (self == Self::Secondary) == right_focused
    }
}

pub const RAIL: f32 = 60.;
pub const DIVIDER: f32 = 5.;
const MIN_PANE: f32 = 332.;

pub struct ChatLayout {
    pub sidebar: bool,
    pub drawer_inline: bool,
    pub offset: f32,
    pub width: f32,
    pub pair: Option<(f32, f32)>,
}

impl ChatLayout {
    pub fn new(viewport: f32, sidebar: f32, split: bool, drawer: bool, ratio: f32) -> Self {
        let total = (viewport - RAIL).max(0.);
        let minimum = if split {
            MIN_PANE * 2. + DIVIDER
        } else {
            MIN_PANE
        };
        let drawer_inline = drawer && total >= minimum + 380.;
        let available = total - if drawer_inline { 380. } else { 0. };
        let inline = available >= minimum + sidebar + DIVIDER;
        let offset = if inline { sidebar + DIVIDER } else { 0. };
        let width = available - offset;
        let pair = (split && width >= minimum).then(|| {
            let space = width - DIVIDER;
            let left = (space * ratio).clamp(MIN_PANE, space - MIN_PANE);
            (left, space - left)
        });
        Self {
            sidebar: inline,
            drawer_inline,
            offset,
            width,
            pair,
        }
    }
}

/// Wheel input is a remaining distance, not a velocity. A notch travels the
/// same distance at any refresh rate and cannot build up an unbounded tail.
#[derive(Default)]
pub struct WheelMotion {
    remaining: f32,
    subpixel: f32,
    last_frame: Option<Instant>,
    precise: bool,
}

impl WheelMotion {
    pub fn destination(position: f32, max: f32, distance: f32) -> Option<f32> {
        // GPUI's bottom pin reports total content height, not the viewport top.
        let current = position.clamp(0., max);
        let next = (current + distance).clamp(0., max);
        (next != current).then_some(next)
    }

    pub fn distance(delta: f32, precise: bool) -> f32 {
        if !delta.is_finite() {
            return 0.;
        }
        // Windows reports system-configured lines per notch, not notches.
        let scale = if precise { 0.85 } else { 12. };
        (-delta * scale).clamp(-72., 72.)
    }

    pub fn push(&mut self, distance: f32, precise: bool, now: Instant) -> bool {
        if distance == 0. {
            return false;
        }
        if self.remaining * distance < 0. || self.precise != precise {
            self.remaining = 0.;
            self.subpixel = 0.;
        }
        self.precise = precise;
        self.remaining = (self.remaining + distance).clamp(-160., 160.);
        let start = self.last_frame.is_none();
        self.last_frame.get_or_insert(now);
        start
    }

    pub fn tick(&mut self, now: Instant) -> (f32, bool) {
        let Some(last) = self.last_frame else {
            return (0., false);
        };
        let dt = now
            .saturating_duration_since(last)
            .as_secs_f32()
            .clamp(0.004, 0.032);
        let decay = if self.precise { 0.019 } else { 0.045 };
        let step = (self.remaining * (1. - (-dt / decay).exp())).clamp(-42., 42.);
        self.remaining -= step;
        self.subpixel += step;
        let active = self.remaining.abs() >= 0.5;
        if !active {
            self.subpixel += std::mem::take(&mut self.remaining);
        }
        self.last_frame = active.then_some(now);
        // Keep glyphs on whole logical pixels without losing fine trackpad input.
        let pixels = self.subpixel.round();
        self.subpixel -= pixels;
        (pixels, active)
    }
}

#[derive(Clone, Copy)]
pub struct ScrollThumb {
    pub top: f32,
    pub length: f32,
    travel: f32,
}

impl ScrollThumb {
    pub fn new(track: f32, visible: f32, max: f32, offset: f32) -> Option<Self> {
        if track <= 29. || visible <= 0. || max <= 0. {
            return None;
        }
        let length = (track * visible / (visible + max)).clamp(28., track - 1.);
        let travel = track - length;
        Some(Self {
            top: travel * (offset / max).clamp(0., 1.),
            length,
            travel,
        })
    }

    pub fn fraction(&self, pointer: f32, grab: f32) -> f32 {
        ((pointer - grab) / self.travel).clamp(0., 1.)
    }
}

pub fn status_card_size(width: f32, height: f32, sidebar: f32, fullscreen: bool) -> (f32, f32) {
    let chrome = if fullscreen {
        0.
    } else if width < sidebar + 500. {
        RAIL
    } else {
        RAIL + sidebar
    };
    let available = (width - chrome - 108.).max(0.);
    let vertical = (height - 24.).max(0.);
    let card_width = (vertical * 9. / 16.).clamp(262., 456.).min(available);
    (card_width, (card_width * 16. / 9.).min(vertical))
}

#[cfg(test)]
mod layout_tests {
    use super::*;

    #[test]
    fn wheel_notch_eases_to_the_same_distance_at_different_refresh_rates() {
        for ms in [7, 16, 32] {
            let mut wheel = WheelMotion::default();
            let mut now = Instant::now();
            let notch = WheelMotion::distance(3., false);
            assert!(wheel.push(notch, false, now));
            let mut total = 0.;
            for frame in 0..60 {
                now += Duration::from_millis(ms);
                let (step, active) = wheel.tick(now);
                if frame == 0 {
                    assert!(active && step < 0. && step > notch);
                }
                total += step;
                if !active { break; }
            }
            assert_eq!(total, -36.);
            assert_eq!(wheel.tick(now), (0., false));
        }
    }

    #[test]
    fn wheel_bursts_are_bounded_and_reversals_cancel_old_motion() {
        let mut wheel = WheelMotion::default();
        let now = Instant::now();
        assert!(wheel.push(72., false, now));
        for _ in 0..30 {
            assert!(!wheel.push(72., false, now));
        }
        assert!(wheel.tick(now + Duration::from_millis(100)).0 <= 42.);
        assert!(!wheel.push(-36., false, now));
        assert!(wheel.tick(now + Duration::from_millis(116)).0 < 0.);
        assert_eq!(WheelMotion::distance(f32::NAN, false), 0.);
        assert_eq!(WheelMotion::distance(-1e9, false), 72.);
    }

    #[test]
    fn wheel_moves_from_bottom_pin_without_skipping_a_viewport_or_bouncing() {
        assert_eq!(WheelMotion::destination(1500., 900., -10.), Some(890.));
        assert_eq!(WheelMotion::destination(1500., 900., 10.), None);
        assert_eq!(WheelMotion::destination(890., 900., 20.), Some(900.));
        assert_eq!(WheelMotion::destination(3., 900., -10.), Some(0.));
        assert_eq!(WheelMotion::destination(0., 900., -10.), None);
        assert_eq!(WheelMotion::destination(160., 0., -10.), None);
    }

    #[test]
    fn scrollbar_round_trips_drag_position_and_hides_when_content_fits() {
        assert!(ScrollThumb::new(580., 580., 0., 0.).is_none());
        assert!(ScrollThumb::new(28.5, 1., 15., 0.).is_none());
        for (visible, max) in [(580., 3200.), (9., 800.)] {
            let thumb = ScrollThumb::new(580., visible, max, max * 0.6).unwrap();
            assert!(thumb.length >= 28.);
            assert!((thumb.fraction(thumb.top + 8., 8.) - 0.6).abs() < 0.001);
            assert_eq!(thumb.fraction(-100., 8.), 0.);
            assert_eq!(thumb.fraction(640., 8.), 1.);
            let bottom = ScrollThumb::new(580., visible, max, max + visible).unwrap();
            assert_eq!(bottom.top + bottom.length, 580.);
        }
    }

    #[test]
    fn desktop_conversation_uses_the_whole_remaining_width() {
        let layout = ChatLayout::new(1918., 360., false, false, 0.5);
        assert!(layout.sidebar);
        assert_eq!(layout.width, 1493.);
        assert_eq!(RAIL + layout.offset + layout.width, 1918.);
        let with_drawer = ChatLayout::new(1918., 360., false, true, 0.5);
        assert_eq!(with_drawer.width, 1113.);
    }

    #[test]
    fn status_controls_fit_logical_viewport() {
        for (width, height) in [(480., 350.), (800., 450.), (1366., 768.), (1920., 1080.)] {
            for full in [true, false] {
                let (w, h) = status_card_size(width, height, 350., full);
                assert!(w <= 456. && w + 108. <= width);
                assert!(h > 202. && h + 24. <= height);
                if height >= 768. {
                    assert!((h * 9. / 16. - w).abs() < 0.01);
                }
            }
        }
    }

    #[test]
    fn sides_stay_in_place_when_focus_changes() {
        for focused in [false, true, false] {
            assert_ne!(
                PaneId::Primary.is_focused(focused),
                PaneId::Secondary.is_focused(focused)
            );
            assert_eq!(PaneId::Secondary.is_focused(focused), focused);
        }
    }

    #[test]
    fn hide_chrome_before_compacting_and_restore_after_resize() {
        for physical in [1024., 1280., 1366., 1440., 1536., 1920., 2560., 3840.] {
            for scale in [1., 1.25, 1.5, 1.75, 2.] {
                for ratio in [0.1, 0.5, 0.95] {
                    for drawer in [false, true] {
                        let width = physical / scale;
                        let layout = ChatLayout::new(width, 420., true, drawer, ratio);
                        assert_eq!(
                            layout.pair.is_some(),
                            width >= RAIL + MIN_PANE * 2. + DIVIDER
                        );
                        if let Some((a, b)) = layout.pair {
                            assert!(a >= MIN_PANE && b >= MIN_PANE);
                            assert!((a + b + DIVIDER - layout.width).abs() < 0.01);
                        }
                    }
                }
            }
        }
        assert!(ChatLayout::new(650., 350., true, false, 0.5).pair.is_none());
        let restored = ChatLayout::new(1024., 350., true, true, 0.5);
        assert!(restored.pair.is_some() && !restored.drawer_inline && !restored.sidebar);
    }
}

#[derive(Default)]
pub struct ContactIndex {
    sorted: Option<Vec<(String, String, String, String)>>,
    results: Option<(String, String, Arc<Vec<(String, String)>>)>,
}

impl ContactIndex {
    pub fn invalidate(&mut self) {
        *self = Self::default();
    }

    pub fn search(
        &mut self,
        records: &HashMap<String, crate::types::ContactRecord>,
        query: &str,
        phone: &str,
    ) -> Arc<Vec<(String, String)>> {
        if let Some((q, p, rows)) = &self.results
            && q == query
            && p == phone
        {
            return rows.clone();
        }
        let sorted = self.sorted.get_or_insert_with(|| {
            let _timer = crate::profile::Timer::new("contact_sort");
            // Only an explicit phone mapping may collapse a LID into a phone ID.
            let mut by_jid = HashMap::new();
            for r in records.values() {
                let phone = normalize_phone(&r.phone);
                let jid = if !phone.is_empty() {
                    format!("{phone}@s.whatsapp.net")
                } else if r.key.bytes().all(|b| b.is_ascii_digit()) && !r.key.is_empty() {
                    format!("{}@lid", r.key)
                } else {
                    continue;
                };
                let name = r.saved_name.trim();
                let user = r.username.trim().trim_start_matches('@');
                let push = r.push_name.trim();
                let (rank, label) = if !name.is_empty() {
                    (if r.key == r.phone { 0 } else { 1 }, name.to_owned())
                } else if !user.is_empty() {
                    (2, format!("@{user}"))
                } else if !push.is_empty() {
                    (3, push.to_owned())
                } else if !phone.is_empty() {
                    (4, crate::formatting::format_e164_digits(&phone))
                } else {
                    continue;
                };
                if label.ends_with("@lid") || label.ends_with("@s.whatsapp.net")
                    || label.ends_with("@g.us") { continue; }
                let (best, terms, _) = by_jid.entry(jid)
                    .or_insert_with(|| ((rank, label.clone()), String::new(), phone));
                if (rank, &label) < (best.0, &best.1) {
                    *best = (rank, label);
                }
                for field in [name, user, push] {
                    terms.push_str(&field.to_lowercase());
                    terms.push('\n');
                }
            }
            let mut rows: Vec<_> = by_jid.into_iter().map(|(jid, ((_, name), terms, phone))| {
                (name, jid, terms, phone)
            }).collect();
            rows.sort_by_cached_key(|(name, jid, _, _)| {
                (name.trim_start_matches('@').to_lowercase(), jid.clone())
            });
            rows
        });
        let _timer = crate::profile::Timer::new("contact_filter");
        let needle = query.trim().trim_start_matches('@').to_lowercase();
        let rows = Arc::new(
            sorted
                .iter()
                .filter(|(_, _, terms, number)| {
                    terms.contains(&needle) || (!phone.is_empty() && number.contains(phone))
                })
                .map(|(name, jid, _, _)| (name.clone(), jid.clone()))
                .collect::<Vec<_>>(),
        );
        self.results = Some((query.to_owned(), phone.to_owned(), rows.clone()));
        rows
    }
}

pub fn normalize_phone(value: &str) -> String {
    let mut out = String::new();
    for c in value.trim().chars() {
        match c {
            '0'..='9' => out.push(c),
            '٠'..='٩' => out.push((b'0' + (c as u32 - '٠' as u32) as u8) as char),
            '۰'..='۹' => out.push((b'0' + (c as u32 - '۰' as u32) as u8) as char),
            '+' | '-' | '(' | ')' | '.' => {}
            _ if c.is_whitespace() => {}
            _ => return String::new(),
        }
    }
    out
}

pub fn status_summary<'a>(
    items: impl Iterator<Item = (&'a str, bool)>,
) -> HashMap<String, (usize, usize)> {
    let mut index = HashMap::new();
    for (jid, viewed) in items {
        let counts = index.entry(jid.to_owned()).or_insert((0, 0));
        counts.0 += 1;
        counts.1 += usize::from(viewed);
    }
    index
}

#[cfg(test)]
mod index_tests {
    use super::*;
    #[test]
    fn multilingual_numbers_and_explicit_aliases() {
        assert_eq!(normalize_phone("+٦٢ (۸۱۲) 34-56"), "628123456");
        assert!(normalize_phone("@someone123").is_empty());
        let mut records = HashMap::new();
        for (key, phone, saved_name) in [
            ("628123456", "628123456", "Ada"),
            ("91", "628123456", "Other label"),
            ("92", "", "Separate user"),
        ] {
            records.insert(key.to_owned(), crate::types::ContactRecord {
                key: key.into(), phone: phone.into(), saved_name: saved_name.into(),
                username: String::new(), push_name: String::new(),
            });
        }
        let mut index = ContactIndex::default();
        assert_eq!(index.search(&records, "", "").len(), 2);
        assert_eq!(index.search(&records, "Other", "")[0].0, "Ada");
        assert_eq!(index.search(&records, "Separate", "")[0].1, "92@lid");
    }

    #[test]
    fn query_changes_do_not_resort_and_mutations_refresh_names() {
        let mut index = ContactIndex::default();
        let mut records = HashMap::new();
        for name in ["B", "A", "Alias"] {
            records.insert(
                name.to_string(),
                crate::types::ContactRecord {
                    key: name.into(),
                    saved_name: name[..1].into(),
                    phone: if name == "B" { "62" } else { "61" }.into(),
                    username: String::new(),
                    push_name: String::new(),
                },
            );
        }
        let all = index.search(&records, "", "");
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].0, "A");
        assert!(Arc::ptr_eq(&index.search(&records, "", ""), &all));
        assert_eq!(index.search(&records, "b", "").len(), 1);
        records.remove("B");
        index.invalidate();
        assert!(index.search(&records, "b", "").is_empty());
    }
    #[test]
    fn separate_status_senders_by_domain() {
        let index =
            status_summary([("a@lid", true), ("a@g.us", false), ("a@lid", false)].into_iter());
        assert_eq!(index["a@lid"], (2, 1));
        assert_eq!(index["a@g.us"], (1, 0));
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AvatarFailure {
    Missing,
    Restricted,
    Temporary,
}

#[derive(Default)]
pub struct AvatarQueue {
    waiting: std::collections::VecDeque<String>,
    active: HashSet<String>,
    unavailable: HashMap<String, (AvatarFailure, Instant)>,
}

impl AvatarQueue {
    pub fn enqueue(&mut self, jid: String, visible: bool) {
        if self.active.contains(&jid)
            || self
                .unavailable
                .get(&jid)
                .is_some_and(|(_, until)| *until > Instant::now())
        {
            return;
        }
        if let Some(ix) = self.waiting.iter().position(|v| v == &jid) {
            if !visible {
                return;
            }
            self.waiting.remove(ix);
        }
        if visible {
            self.waiting.push_front(jid);
        } else {
            self.waiting.push_back(jid);
        }
        self.waiting.truncate(256);
    }

    pub fn next(&mut self) -> Option<String> {
        if self.active.len() >= 4 {
            return None;
        }
        let jid = self.waiting.pop_front()?;
        self.active.insert(jid.clone());
        Some(jid)
    }

    pub fn finish(&mut self, jid: &str, error: Option<AvatarFailure>) {
        self.active.remove(jid);
        self.unavailable.remove(jid);
        if let Some(reason) = error {
            if self.unavailable.len() >= 2048 {
                self.unavailable
                    .retain(|_, (_, until)| *until > Instant::now());
                if let Some(key) = self.unavailable.keys().next().cloned() {
                    self.unavailable.remove(&key);
                }
            }
            let ttl = if reason == AvatarFailure::Temporary {
                15
            } else {
                600
            };
            self.unavailable.insert(
                jid.into(),
                (reason, Instant::now() + Duration::from_secs(ttl)),
            );
        }
    }
}

#[cfg(test)]
mod avatar_tests {
    use super::*;
    #[test]
    fn later_groups_progress_and_retries_expire_per_account() {
        let mut queue = AvatarQueue::default();
        for i in 0..80 {
            queue.enqueue(format!("sub{i}@g.us"), false);
        }
        let mut visited = HashSet::new();
        for _ in 0..20 {
            let mut batch = Vec::new();
            while let Some(key) = queue.next() {
                assert!(visited.insert(key.clone()));
                queue.enqueue(key.clone(), true);
                batch.push(key);
            }
            assert_eq!(batch.len(), 4);
            for key in batch {
                queue.finish(&key, Some(AvatarFailure::Temporary));
            }
        }
        assert!(visited.contains("sub79@g.us"));
        let key = "sub79@g.us";
        queue.enqueue(key.into(), true);
        assert_eq!(queue.next(), None);
        let mut second = AvatarQueue::default();
        second.enqueue(key.into(), true);
        assert_eq!(second.next().as_deref(), Some(key));
        queue.unavailable.get_mut(key).unwrap().1 = Instant::now();
        queue.enqueue(key.into(), true);
        assert_eq!(queue.next().as_deref(), Some(key));
    }
}

/// Coalesce bursts from the same chat without silencing unrelated conversations.
#[derive(Default)]
pub struct AlertGate(HashMap<String, Instant>);

impl AlertGate {
    pub fn allow(&mut self, key: &str, now: Instant) -> bool {
        self.0
            .retain(|_, last| now.saturating_duration_since(*last) < Duration::from_millis(1200));
        if self.0.contains_key(key) || self.0.len() >= 8 {
            return false;
        }
        self.0.insert(key.to_owned(), now);
        true
    }
}

#[cfg(test)]
mod alert_tests {
    use super::*;
    #[test]
    fn throttle_only_related_alerts_and_limit_bursts() {
        let mut gate = AlertGate::default();
        let now = Instant::now();
        assert!(gate.allow("contact", now));
        assert!(!gate.allow("contact", now));
        assert!(gate.allow("group", now));
        for key in 0..6 {
            assert!(gate.allow(&key.to_string(), now));
        }
        assert!(!gate.allow("extra", now));
        assert!(gate.allow("contact", now + Duration::from_millis(1200)));
    }
}
