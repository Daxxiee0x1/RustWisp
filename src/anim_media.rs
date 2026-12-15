//! Account-local decoded animations. Only visible assets advance their clocks.
use crate::gpui_image;
use crate::video_engine::InlineVideoPlayer;
use gpui::{
    App, AppContext, Context, Entity, IntoElement, ObjectFit, Render, RenderImage, Styled,
    StyledImage, Window, img,
};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;

const MAX_ANIM_SLOTS: usize = 40;
const ANIM_SOFT: usize = 16 * 1024 * 1024;
const ANIM_HARD: usize = 32 * 1024 * 1024;

pub struct FrameSurface(Arc<RenderImage>);
impl Render for FrameSurface {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        img(self.0.clone())
            .size_full()
            .object_fit(ObjectFit::Contain)
    }
}

pub struct DecodedAnimation {
    frames: Vec<Arc<RenderImage>>,
    clock: crate::sticker::Clock,
}

#[derive(Default)]
pub struct AnimatedMediaCache {
    entries: HashMap<PathBuf, (DecodedAnimation, Entity<FrameSurface>)>,
    stills: HashSet<PathBuf>,
    order: VecDeque<PathBuf>,
    mp4_gifs: HashMap<PathBuf, Option<InlineVideoPlayer>>,
    mp4_order: VecDeque<PathBuf>,
    retired: Vec<Arc<RenderImage>>,
}

impl AnimatedMediaCache {
    pub fn bytes(&self) -> usize {
        self.entries.values().flat_map(|(anim, _)| &anim.frames)
            .filter_map(|frame| frame.as_bytes(0)).map(<[u8]>::len).sum()
    }

    pub fn take_retired(&mut self) -> Vec<Arc<RenderImage>> {
        std::mem::take(&mut self.retired)
    }

    pub fn trim_inactive(&mut self, visible: &HashSet<PathBuf>) {
        self.order.retain(|path| visible.contains(path));
        self.entries.retain(|path, (anim, _)| {
            if visible.contains(path) { return true; }
            self.retired.append(&mut anim.frames);
            false
        });
        self.stills.retain(|path| visible.contains(path));
        self.trim(visible);
    }

    pub fn trim(&mut self, visible: &HashSet<PathBuf>) {
        self.mp4_gifs.retain(|key, _| visible.contains(key));
        self.mp4_order.retain(|key| visible.contains(key));
        let bytes = |a: &DecodedAnimation| a.frames.iter().filter_map(|im| im.as_bytes(0))
            .map(<[u8]>::len).sum::<usize>();
        let mut total: usize = self.entries.values().map(|(a, _)| bytes(a)).sum();
        let soft = if visible.is_empty() { 0 } else { ANIM_SOFT };
        while total > soft {
            let index = self.order.iter().position(|p| !visible.contains(p))
                .or_else(|| (total > ANIM_HARD).then_some(0));
            let Some(key) = index.and_then(|i| self.order.remove(i)) else { break };
            if let Some((old, _)) = self.entries.remove(&key) {
                total = total.saturating_sub(bytes(&old));
                self.retired.extend(old.frames);
            }
        }
        crate::profile::gauge("animation_bytes", total);
    }

    pub fn has_entry(&self, path: &Path) -> bool {
        self.stills.contains(path)
            || self.entries.contains_key(path)
            || self.mp4_gifs.contains_key(path)
    }
    pub fn insert_video(&mut self, key: PathBuf, player: Option<InlineVideoPlayer>) {
        if self.mp4_order.len() >= 4
            && let Some(old) = self.mp4_order.pop_front()
        {
            self.mp4_gifs.remove(&old);
        }
        self.mp4_order.push_back(key.clone());
        self.mp4_gifs.insert(key, player);
    }
    pub fn insert(&mut self, key: PathBuf, decoded: Option<DecodedAnimation>, cx: &mut App) {
        let Some(anim) = decoded else {
            if self.stills.len() >= 1024
                && let Some(old) = self.stills.iter().next().cloned()
            {
                self.stills.remove(&old);
            }
            self.stills.insert(key);
            return;
        };
        self.order.retain(|k| *k != key);
        if self.order.len() >= MAX_ANIM_SLOTS
            && let Some(old) = self.order.pop_front()
        {
            if let Some((old, _)) = self.entries.remove(&old) {
                self.retired.extend(old.frames);
            }
        }
        self.order.push_back(key.clone());
        let Some(first) = anim.frames.first() else { return };
        let surface = cx.new(|_| FrameSurface(first.clone()));
        if let Some((old, _)) = self.entries.insert(key, (anim, surface)) {
            self.retired.extend(old.frames);
        }
    }

    pub fn surface(&self, path: &Path) -> Option<Entity<FrameSurface>> {
        self.entries.get(path).map(|(_, view)| view.clone())
    }

    pub fn forget(&mut self, path: &Path) {
        self.mp4_gifs.remove(path);
        self.mp4_order.retain(|p| p != path);
        self.stills.remove(path);
        if let Some((old, _)) = self.entries.remove(path) {
            self.retired.extend(old.frames);
        }
        self.order.retain(|p| p != path);
    }

    pub fn advance(&mut self, visible: &HashSet<PathBuf>, dt: u64, cx: &mut App) -> bool {
        for path in visible {
            let Some((anim, view)) = self.entries.get_mut(path) else {
                continue;
            };
            let previous = anim.clock.frame().0;
            anim.clock.advance(dt);
            let current = anim.clock.frame().0;
            if current != previous {
                view.update(cx, |surface, cx| {
                    surface.0 = anim.frames[current].clone();
                    cx.notify();
                });
            }
        }
        self.tick_mp4_gifs(dt, visible);
        self.mp4_gifs.keys().any(|p| visible.contains(p))
    }

    pub fn delay(&self, visible: &HashSet<PathBuf>) -> Option<u64> {
        visible
            .iter()
            .filter_map(|p| {
                if self.mp4_gifs.get(p).is_some_and(Option::is_some) {
                    return Some(40);
                }
                self.entries.get(p)?.0.clock.frame().1
            })
            .min()
    }

    /// Only visible streaming clips advance on a motion tick.
    pub fn tick_mp4_gifs(&mut self, dt_ms: u64, visible: &HashSet<PathBuf>) {
        for (path, slot) in &mut self.mp4_gifs {
            if visible.contains(path)
                && let Some(player) = slot
            {
                let _ = player.advance(dt_ms);
            }
        }
    }

    pub fn current_frame(&self, path: &Path) -> Option<&Arc<RenderImage>> {
        if let Some(Some(player)) = self.mp4_gifs.get(path) {
            return player.current_handle();
        }
        let anim = &self.entries.get(path)?.0;
        anim.frames.get(anim.clock.frame().0)
    }

    pub fn clear(&mut self) {
        for (_, (anim, _)) in self.entries.drain() {
            self.retired.extend(anim.frames);
        }
        self.stills.clear();
        self.order.clear();
        self.mp4_gifs.clear();
        self.mp4_order.clear();
    }
}

pub(crate) fn decode_animated_frames(path: &Path) -> Option<DecodedAnimation> {
    if std::fs::metadata(path).ok()?.len() > 8 * 1024 * 1024 {
        return None;
    }
    let animation = crate::sticker::decode(&std::fs::read(path).ok()?)?;
    let frames = animation
        .frames
        .into_iter()
        .map(|im| gpui_image::from_rgba(im.width(), im.height(), im.into_raw()))
        .collect::<Option<Vec<_>>>()?;
    Some(DecodedAnimation {
        frames,
        clock: animation.clock,
    })
}
