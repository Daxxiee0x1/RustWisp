#![allow(dead_code)]
//! Ultra-low-memory Pure-Rust ISO-BMFF MP4 H.264 demuxer + OpenH264 streaming decoder.
//! Decodes ONE frame at a time on demand into a single reused RGBA buffer (zero multi-frame RAM retention),
//! supporting inline chat video playback, PTV video notes, video statuses, video lightbox, and looping MP4 GIFs.

use crate::audio_engine::{self, ActiveAudioPlayer};
use crate::gpui_image;
use anyhow::{Result, anyhow};
use gpui::RenderImage;
use openh264::decoder::Decoder;
use openh264::formats::YUVSource;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Clone)]
pub struct Mp4Sample {
    pub offset: u64,
    pub size: u32,
    pub duration_ms: u32,
    pub is_keyframe: bool,
}

#[derive(Clone)]
pub struct Mp4VideoTrack {
    pub nal_len_size: usize,
    pub sps_pps_annex_b: Vec<u8>,
    pub samples: Vec<Mp4Sample>,
    pub total_duration_ms: u64,
}

/// Lightweight zero-dep ISO-BMFF MP4 parser extracting H.264 (`avc1`/`avc3` + `avcC`) track metadata.
pub fn parse_mp4_h264_track(path: &Path) -> Result<Mp4VideoTrack> {
    let mut file = File::open(path)?;
    let file_len = file.metadata()?.len();
    if file_len == 0 || file_len > 256 * 1024 * 1024 {
        return Err(anyhow!("MP4 file size out of safe bounds"));
    }
    let mut buf = Vec::new();
    // Locate the `moov` box without reading `mdat` into memory (keeps RAM near zero).
    let moov_bytes = read_top_level_box(&mut file, file_len, b"moov")?
        .ok_or_else(|| anyhow!("MP4 missing moov atom"))?;
    buf.extend_from_slice(&moov_bytes);

    for (kind, payload) in iter_boxes(&buf) {
        if &kind == b"trak" {
            if let Some(track) = parse_trak(payload) {
                if !track.samples.is_empty() {
                    return Ok(track);
                }
            }
        }
    }
    if let Some(codec) = detect_non_h264_codec(&buf) {
        return Err(anyhow!(
            "Video uses {codec} codec (inline player supports H.264); use external player"
        ));
    }
    Err(anyhow!("No H.264 video track found in MP4"))
}

fn detect_non_h264_codec(moov: &[u8]) -> Option<&'static str> {
    for (kind, payload) in iter_boxes(moov) {
        if &kind == b"trak" {
            let Some(mdia) = find_box(payload, b"mdia") else {
                continue;
            };
            let Some(minf) = find_box(mdia, b"minf") else {
                continue;
            };
            let Some(stbl) = find_box(minf, b"stbl") else {
                continue;
            };
            let Some(stsd) = find_box(stbl, b"stsd") else {
                continue;
            };
            if stsd.len() >= 16 {
                for (ck, _) in iter_boxes(&stsd[8..]) {
                    match &ck {
                        b"hvc1" | b"hev1" => return Some("HEVC / H.265"),
                        b"vp09" => return Some("VP9"),
                        b"vp08" => return Some("VP8"),
                        b"av01" => return Some("AV1"),
                        b"mp4v" => return Some("MPEG-4 Visual"),
                        _ => {}
                    }
                }
            }
        }
    }
    None
}

fn read_top_level_box(file: &mut File, file_len: u64, target: &[u8; 4]) -> Result<Option<Vec<u8>>> {
    let mut pos = 0u64;
    let mut hdr = [0u8; 16];
    while pos + 8 <= file_len {
        file.seek(SeekFrom::Start(pos))?;
        file.read_exact(&mut hdr[..8])?;
        let size32 = u32::from_be_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]) as u64;
        let kind = [hdr[4], hdr[5], hdr[6], hdr[7]];
        let (box_size, header_len) = if size32 == 1 {
            if pos + 16 > file_len {
                break;
            }
            file.read_exact(&mut hdr[8..16])?;
            let sz64 = u64::from_be_bytes([
                hdr[8], hdr[9], hdr[10], hdr[11], hdr[12], hdr[13], hdr[14], hdr[15],
            ]);
            (sz64, 16u64)
        } else if size32 == 0 {
            (file_len - pos, 8u64)
        } else {
            (size32, 8u64)
        };
        if box_size < header_len || pos + box_size > file_len {
            break;
        }
        if &kind == target {
            let payload_len = (box_size - header_len) as usize;
            if payload_len > 16 * 1024 * 1024 {
                return Err(anyhow!("MP4 moov atom too large"));
            }
            let mut out = vec![0u8; payload_len];
            file.read_exact(&mut out)?;
            return Ok(Some(out));
        }
        pos += box_size;
    }
    Ok(None)
}

fn iter_boxes(data: &[u8]) -> Vec<([u8; 4], &[u8])> {
    let mut out = Vec::new();
    let mut off = 0usize;
    while off + 8 <= data.len() {
        let size32 =
            u32::from_be_bytes([data[off], data[off + 1], data[off + 2], data[off + 3]]) as usize;
        let kind = [data[off + 4], data[off + 5], data[off + 6], data[off + 7]];
        let (box_size, hdr_len) = if size32 == 1 {
            if off + 16 > data.len() {
                break;
            }
            let sz64 = u64::from_be_bytes([
                data[off + 8],
                data[off + 9],
                data[off + 10],
                data[off + 11],
                data[off + 12],
                data[off + 13],
                data[off + 14],
                data[off + 15],
            ]) as usize;
            (sz64, 16)
        } else if size32 == 0 {
            (data.len() - off, 8)
        } else {
            (size32, 8)
        };
        if box_size < hdr_len || off + box_size > data.len() {
            break;
        }
        out.push((kind, &data[off + hdr_len..off + box_size]));
        off += box_size;
    }
    out
}

fn find_box<'a>(data: &'a [u8], target: &[u8; 4]) -> Option<&'a [u8]> {
    iter_boxes(data)
        .into_iter()
        .find(|(k, _)| k == target)
        .map(|(_, p)| p)
}

fn parse_trak(trak: &[u8]) -> Option<Mp4VideoTrack> {
    let mdia = find_box(trak, b"mdia")?;
    let hdlr = find_box(mdia, b"hdlr")?;
    if hdlr.len() < 12 || &hdlr[8..12] != b"vide" {
        return None;
    }
    let mdhd = find_box(mdia, b"mdhd")?;
    let timescale = parse_mdhd_timescale(mdhd).unwrap_or(90_000).max(1);
    let minf = find_box(mdia, b"minf")?;
    let stbl = find_box(minf, b"stbl")?;

    let stsd = find_box(stbl, b"stsd")?;
    let (nal_len_size, sps_pps_annex_b) = parse_stsd_avcc(stsd)?;

    let stsz = find_box(stbl, b"stsz")?;
    let sample_sizes = parse_stsz(stsz)?;
    if sample_sizes.is_empty() {
        return None;
    }

    let stsc = find_box(stbl, b"stsc")?;
    let stsc_entries = parse_stsc(stsc)?;
    let chunk_offsets = if let Some(stco) = find_box(stbl, b"stco") {
        parse_stco(stco)?
    } else if let Some(co64) = find_box(stbl, b"co64") {
        parse_co64(co64)?
    } else {
        return None;
    };

    let durations = find_box(stbl, b"stts")
        .map(|d| parse_stts(d, sample_sizes.len(), timescale))
        .unwrap_or_else(|| vec![33u32; sample_sizes.len()]);
    let keyframes: std::collections::HashSet<usize> =
        find_box(stbl, b"stss").map(parse_stss).unwrap_or_default();

    let mut sample_offsets = Vec::with_capacity(sample_sizes.len());
    let mut sample_idx = 0usize;
    for (chunk_idx, &chunk_off) in chunk_offsets.iter().enumerate() {
        let chunk_num = (chunk_idx + 1) as u32;
        let spc = stsc_entries
            .iter()
            .rev()
            .find(|(first_chunk, _)| chunk_num >= *first_chunk)
            .map(|(_, s)| *s as usize)
            .unwrap_or(1);
        let mut cur_off = chunk_off;
        for _ in 0..spc {
            if sample_idx >= sample_sizes.len() {
                break;
            }
            sample_offsets.push(cur_off);
            cur_off += sample_sizes[sample_idx] as u64;
            sample_idx += 1;
        }
    }

    let count = sample_offsets.len().min(sample_sizes.len());
    let mut samples = Vec::with_capacity(count);
    let mut total_duration_ms = 0u64;
    for i in 0..count {
        let dur = durations.get(i).copied().unwrap_or(33).clamp(16, 1000);
        total_duration_ms += dur as u64;
        samples.push(Mp4Sample {
            offset: sample_offsets[i],
            size: sample_sizes[i],
            duration_ms: dur,
            is_keyframe: i == 0 || keyframes.is_empty() || keyframes.contains(&(i + 1)),
        });
    }

    Some(Mp4VideoTrack {
        nal_len_size,
        sps_pps_annex_b,
        samples,
        total_duration_ms: total_duration_ms.max(100),
    })
}

fn parse_mdhd_timescale(d: &[u8]) -> Option<u32> {
    let version = *d.first()?;
    if version == 1 && d.len() >= 24 {
        Some(u32::from_be_bytes([d[20], d[21], d[22], d[23]]))
    } else if d.len() >= 16 {
        Some(u32::from_be_bytes([d[12], d[13], d[14], d[15]]))
    } else {
        None
    }
}

fn parse_stsd_avcc(stsd: &[u8]) -> Option<(usize, Vec<u8>)> {
    if stsd.len() < 16 {
        return None;
    }
    // Skip version(1) + flags(3) + entry_count(4)
    for (kind, entry) in iter_boxes(&stsd[8..]) {
        if &kind == b"avc1" || &kind == b"avc3" {
            // VisualSampleEntry has 78 bytes before child boxes
            if entry.len() <= 78 {
                continue;
            }
            if let Some(avcc) = find_box(&entry[78..], b"avcC") {
                return parse_avcc(avcc);
            }
        }
    }
    None
}

fn parse_avcc(avcc: &[u8]) -> Option<(usize, Vec<u8>)> {
    if avcc.len() < 7 {
        return None;
    }
    let nal_len_size = ((avcc[4] & 0x03) as usize) + 1;
    let num_sps = (avcc[5] & 0x1f) as usize;
    let mut pos = 6usize;
    let mut annex_b = Vec::new();
    for _ in 0..num_sps {
        if pos + 2 > avcc.len() {
            return None;
        }
        let len = u16::from_be_bytes([avcc[pos], avcc[pos + 1]]) as usize;
        pos += 2;
        if pos + len > avcc.len() {
            return None;
        }
        annex_b.extend_from_slice(&[0, 0, 0, 1]);
        annex_b.extend_from_slice(&avcc[pos..pos + len]);
        pos += len;
    }
    if pos >= avcc.len() {
        return Some((nal_len_size, annex_b));
    }
    let num_pps = avcc[pos] as usize;
    pos += 1;
    for _ in 0..num_pps {
        if pos + 2 > avcc.len() {
            break;
        }
        let len = u16::from_be_bytes([avcc[pos], avcc[pos + 1]]) as usize;
        pos += 2;
        if pos + len > avcc.len() {
            break;
        }
        annex_b.extend_from_slice(&[0, 0, 0, 1]);
        annex_b.extend_from_slice(&avcc[pos..pos + len]);
        pos += len;
    }
    Some((nal_len_size, annex_b))
}

fn parse_stsz(d: &[u8]) -> Option<Vec<u32>> {
    if d.len() < 12 {
        return None;
    }
    let uniform = u32::from_be_bytes([d[4], d[5], d[6], d[7]]);
    let count = u32::from_be_bytes([d[8], d[9], d[10], d[11]]) as usize;
    if count > 200_000 {
        return None;
    }
    if uniform != 0 {
        return Some(vec![uniform; count]);
    }
    if d.len() < 12 + count * 4 {
        return None;
    }
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let off = 12 + i * 4;
        out.push(u32::from_be_bytes([
            d[off],
            d[off + 1],
            d[off + 2],
            d[off + 3],
        ]));
    }
    Some(out)
}

fn parse_stsc(d: &[u8]) -> Option<Vec<(u32, u32)>> {
    if d.len() < 8 {
        return None;
    }
    let count = u32::from_be_bytes([d[4], d[5], d[6], d[7]]) as usize;
    if d.len() < 8 + count * 12 {
        return None;
    }
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let off = 8 + i * 12;
        let first_chunk = u32::from_be_bytes([d[off], d[off + 1], d[off + 2], d[off + 3]]);
        let spc = u32::from_be_bytes([d[off + 4], d[off + 5], d[off + 6], d[off + 7]]);
        out.push((first_chunk, spc));
    }
    Some(out)
}

fn parse_stco(d: &[u8]) -> Option<Vec<u64>> {
    if d.len() < 8 {
        return None;
    }
    let count = u32::from_be_bytes([d[4], d[5], d[6], d[7]]) as usize;
    if d.len() < 8 + count * 4 {
        return None;
    }
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let off = 8 + i * 4;
        out.push(u32::from_be_bytes([d[off], d[off + 1], d[off + 2], d[off + 3]]) as u64);
    }
    Some(out)
}

fn parse_co64(d: &[u8]) -> Option<Vec<u64>> {
    if d.len() < 8 {
        return None;
    }
    let count = u32::from_be_bytes([d[4], d[5], d[6], d[7]]) as usize;
    if d.len() < 8 + count * 8 {
        return None;
    }
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let off = 8 + i * 8;
        out.push(u64::from_be_bytes([
            d[off],
            d[off + 1],
            d[off + 2],
            d[off + 3],
            d[off + 4],
            d[off + 5],
            d[off + 6],
            d[off + 7],
        ]));
    }
    Some(out)
}

fn parse_stts(d: &[u8], total_samples: usize, timescale: u32) -> Vec<u32> {
    let mut out = Vec::with_capacity(total_samples);
    if d.len() < 8 {
        return vec![33; total_samples];
    }
    let count = u32::from_be_bytes([d[4], d[5], d[6], d[7]]) as usize;
    for i in 0..count {
        let off = 8 + i * 8;
        if off + 8 > d.len() {
            break;
        }
        let sample_count =
            u32::from_be_bytes([d[off], d[off + 1], d[off + 2], d[off + 3]]) as usize;
        let delta = u32::from_be_bytes([d[off + 4], d[off + 5], d[off + 6], d[off + 7]]);
        let ms = ((delta as u64 * 1000) / timescale as u64).clamp(16, 1000) as u32;
        for _ in 0..sample_count {
            if out.len() >= total_samples {
                return out;
            }
            out.push(ms);
        }
    }
    while out.len() < total_samples {
        out.push(33);
    }
    out
}

fn parse_stss(d: &[u8]) -> std::collections::HashSet<usize> {
    let mut set = std::collections::HashSet::new();
    if d.len() < 8 {
        return set;
    }
    let count = u32::from_be_bytes([d[4], d[5], d[6], d[7]]) as usize;
    for i in 0..count {
        let off = 8 + i * 4;
        if off + 4 > d.len() {
            break;
        }
        let num = u32::from_be_bytes([d[off], d[off + 1], d[off + 2], d[off + 3]]) as usize;
        set.insert(num);
    }
    set
}

fn avcc_sample_to_annex_b(
    raw: &[u8],
    nal_len_size: usize,
    prepend_sps_pps: Option<&[u8]>,
    out: &mut Vec<u8>,
) {
    out.clear();
    if let Some(hdr) = prepend_sps_pps {
        out.extend_from_slice(hdr);
    }
    let mut pos = 0usize;
    while pos + nal_len_size <= raw.len() {
        let mut len = 0usize;
        for b in &raw[pos..pos + nal_len_size] {
            len = (len << 8) | (*b as usize);
        }
        pos += nal_len_size;
        if len == 0 || pos + len > raw.len() {
            break;
        }
        out.extend_from_slice(&[0, 0, 0, 1]);
        out.extend_from_slice(&raw[pos..pos + len]);
        pos += len;
    }
}

fn downscale_rgba_if_needed(rgba: &[u8], w: u32, h: u32, max_edge: u32) -> (u32, u32, Vec<u8>) {
    if w <= max_edge && h <= max_edge {
        return (w, h, rgba.to_vec());
    }
    let scale = (max_edge as f32 / w.max(h) as f32).min(1.0);
    let nw = ((w as f32 * scale).round() as u32).max(2);
    let nh = ((h as f32 * scale).round() as u32).max(2);
    let sw = w as usize;
    let sh = h as usize;
    let dw = nw as usize;
    let dh = nh as usize;
    let mut out = vec![0u8; (nw * nh * 4) as usize];
    let ratio_x = sw as f32 / dw as f32;
    let ratio_y = sh as f32 / dh as f32;
    // Area/box-average downscaling preserves crisp UI text & eliminates blocky aliasing.
    for y in 0..dh {
        let y0 = ((y as f32 * ratio_y).floor() as usize).min(sh - 1);
        let y1 = (((y + 1) as f32 * ratio_y).ceil() as usize).clamp(y0 + 1, sh);
        for x in 0..dw {
            let x0 = ((x as f32 * ratio_x).floor() as usize).min(sw - 1);
            let x1 = (((x + 1) as f32 * ratio_x).ceil() as usize).clamp(x0 + 1, sw);
            let mut r = 0u32;
            let mut g = 0u32;
            let mut b = 0u32;
            let mut a = 0u32;
            let cnt = ((y1 - y0) * (x1 - x0)) as u32;
            for sy in y0..y1 {
                let row_base = sy * sw;
                for sx in x0..x1 {
                    let src = (row_base + sx) * 4;
                    r += u32::from(rgba[src]);
                    g += u32::from(rgba[src + 1]);
                    b += u32::from(rgba[src + 2]);
                    a += u32::from(rgba[src + 3]);
                }
            }
            let dst = (y * dw + x) * 4;
            out[dst] = (r / cnt) as u8;
            out[dst + 1] = (g / cnt) as u8;
            out[dst + 2] = (b / cnt) as u8;
            out[dst + 3] = (a / cnt) as u8;
        }
    }
    (nw, nh, out)
}

/// Single-frame streaming inline video player (max ~1.5 MB RAM while active, 0 bytes when dropped).
pub struct InlineVideoPlayer {
    pub id: String,
    pub path: PathBuf,
    track: Mp4VideoTrack,
    file: File,
    decoder: Decoder,
    sample_idx: usize,
    elapsed_ms: u64,
    accum_ms: u64,
    pub playing: bool,
    pub looping: bool,
    pub muted: bool,
    pub volume_pct: u8,
    shred_on_drop: bool,
    audio: Option<ActiveAudioPlayer>,
    max_edge: u32,
    raw_buf: Vec<u8>,
    annex_buf: Vec<u8>,
    rgba_scratch: Vec<u8>,
    current_handle: Option<Arc<RenderImage>>,
}

impl InlineVideoPlayer {
    pub fn status_poster(path: PathBuf) -> Result<(Arc<RenderImage>, Vec<u8>, u32)> {
        // Looping mode opens only the video stream, without seizing an audio device.
        let mut player = Self::open("status-poster".into(), path, true, 640)?;
        for _ in 0..12 {
            if player.current_handle.is_some() || player.decode_next_frame() {
                break;
            }
        }
        let frame = player
            .current_handle
            .take()
            .ok_or_else(|| anyhow!("No decodable video frame"))?;
        let size = frame.size(0);
        let mut pixels = frame
            .as_bytes(0)
            .ok_or_else(|| anyhow!("Empty frame"))?
            .to_vec();
        for pixel in pixels.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
        let rgba = image::RgbaImage::from_raw(size.width.0 as u32, size.height.0 as u32, pixels)
            .ok_or_else(|| anyhow!("Invalid frame dimensions"))?;
        let thumb =
            crate::media_cache::encode_jpeg_thumbnail(&image::DynamicImage::ImageRgba8(rgba), 160)?;
        let seconds = player
            .track
            .total_duration_ms
            .div_ceil(1000)
            .clamp(1, u32::MAX as u64);
        Ok((frame, thumb, seconds as u32))
    }

    pub fn open(id: String, path: PathBuf, looping: bool, max_edge: u32) -> Result<Self> {
        Self::open_with_audio(id, path, looping, max_edge, "", false)
    }

    pub fn open_with_audio(
        id: String,
        path: PathBuf,
        looping: bool,
        max_edge: u32,
        output_device_name: &str,
        shred_on_drop: bool,
    ) -> Result<Self> {
        let track = parse_mp4_h264_track(&path)?;
        let file = File::open(&path)?;
        let decoder = Decoder::new().map_err(|e| anyhow!("H.264 decoder init failed: {e}"))?;
        let audio = if !looping {
            audio_engine::decode_audio_file(&path)
                .ok()
                .and_then(|decoded| {
                    ActiveAudioPlayer::start(format!("vid-{}", id), decoded, 10, output_device_name)
                        .ok()
                })
        } else {
            None
        };
        if let Some(ref a) = audio {
            if looping {
                a.set_volume_pct(0);
            }
        }
        let mut player = Self {
            id,
            path,
            track,
            file,
            decoder,
            sample_idx: 0,
            elapsed_ms: 0,
            accum_ms: 0,
            playing: true,
            looping,
            muted: looping,
            volume_pct: 100,
            shred_on_drop,
            audio,
            max_edge: max_edge.clamp(128, 1920),
            raw_buf: Vec::new(),
            annex_buf: Vec::new(),
            rgba_scratch: Vec::new(),
            current_handle: None,
        };
        let _ = player.decode_next_frame();
        Ok(player)
    }

    /// Dynamically upgrades or adjusts decoded output resolution (e.g. inline 960px -> Lightbox 1920px).
    pub fn set_max_edge(&mut self, max_edge: u32) {
        let next = max_edge.clamp(128, 1920);
        if self.max_edge != next {
            self.max_edge = next;
            // Re-decode from nearest keyframe if paused so Lightbox shows native HD immediately.
            if !self.playing {
                let frac = self.progress();
                self.seek_fraction(frac);
            }
        }
    }

    pub fn current_handle(&self) -> Option<&Arc<RenderImage>> {
        self.current_handle.as_ref()
    }

    pub fn progress(&self) -> f32 {
        (self.elapsed_ms as f32 / self.track.total_duration_ms.max(1) as f32).clamp(0.0, 1.0)
    }

    pub fn duration_secs(&self) -> u32 {
        (self.track.total_duration_ms / 1000) as u32
    }

    pub fn position_secs(&self) -> u32 {
        (self.elapsed_ms / 1000) as u32
    }

    pub fn toggle_play(&mut self) {
        if !self.playing && self.sample_idx >= self.track.samples.len() {
            self.seek_fraction(0.0);
        }
        self.playing = !self.playing;
        if let Some(ref a) = self.audio {
            a.set_playing(self.playing);
        }
    }

    pub fn toggle_mute(&mut self) -> bool {
        self.muted = !self.muted;
        if let Some(ref a) = self.audio {
            a.set_volume_pct(if self.muted { 0 } else { self.volume_pct });
        }
        self.muted
    }

    pub fn set_volume_pct(&mut self, pct: u8) {
        self.volume_pct = pct.min(100);
        self.muted = self.volume_pct == 0;
        if let Some(ref a) = self.audio {
            a.set_volume_pct(if self.muted { 0 } else { self.volume_pct });
        }
    }

    pub fn seek_fraction(&mut self, frac: f32) {
        let target_ms = (frac.clamp(0.0, 1.0) * self.track.total_duration_ms as f32) as u64;
        let mut acc = 0u64;
        let mut target_idx = 0usize;
        for (i, s) in self.track.samples.iter().enumerate() {
            if acc >= target_ms {
                target_idx = i;
                break;
            }
            acc += s.duration_ms as u64;
            target_idx = i;
        }
        // Snap backward to nearest keyframe so OpenH264 starts cleanly with zero artifacts.
        let mut kf_idx = target_idx;
        while kf_idx > 0 && !self.track.samples[kf_idx].is_keyframe {
            kf_idx -= 1;
        }
        self.sample_idx = kf_idx;
        self.elapsed_ms = self.track.samples[..kf_idx]
            .iter()
            .map(|s| s.duration_ms as u64)
            .sum();
        self.accum_ms = 0;
        if let Ok(fresh) = Decoder::new() {
            self.decoder = fresh;
        }
        if let Some(ref a) = self.audio {
            a.seek_fraction(frac.clamp(0.0, 1.0));
            a.set_playing(self.playing);
        }
        let _ = self.decode_next_frame();
    }

    /// Advances playback by `dt_ms`; returns true when a new frame was decoded.
    pub fn advance(&mut self, dt_ms: u64) -> bool {
        if !self.playing || self.track.samples.is_empty() {
            return false;
        }
        // When synchronized audio is playing, steer video clock gently toward audio clock for A-V sync.
        let effective_dt = if let Some(ref a) = self.audio {
            if a.is_playing() {
                let audio_ms = (a.elapsed_secs() * 1000.0) as u64;
                let drift = audio_ms as i64 - self.elapsed_ms as i64;
                if drift > 120 {
                    (dt_ms + (drift as u64).min(120)).min(220)
                } else if drift < -120 {
                    dt_ms / 2
                } else {
                    dt_ms
                }
            } else {
                dt_ms
            }
        } else {
            dt_ms
        };
        self.accum_ms = self.accum_ms.saturating_add(effective_dt);
        let mut updated = false;
        let mut steps = 0usize;
        while steps < 3 {
            if self.sample_idx >= self.track.samples.len() {
                if self.looping {
                    self.sample_idx = 0;
                    self.elapsed_ms = 0;
                    if let Ok(fresh) = Decoder::new() {
                        self.decoder = fresh;
                    }
                    if let Some(ref a) = self.audio {
                        a.seek_fraction(0.0);
                        a.set_playing(true);
                    }
                } else {
                    self.playing = false;
                    if let Some(ref a) = self.audio {
                        a.set_playing(false);
                    }
                    break;
                }
            }
            let frame_dur = self.track.samples[self.sample_idx].duration_ms as u64;
            if self.accum_ms < frame_dur {
                break;
            }
            self.accum_ms -= frame_dur;
            self.elapsed_ms = (self.elapsed_ms + frame_dur).min(self.track.total_duration_ms);
            if self.decode_next_frame() {
                updated = true;
            }
            steps += 1;
        }
        updated
    }

    fn decode_next_frame(&mut self) -> bool {
        if self.sample_idx >= self.track.samples.len() {
            return false;
        }
        let s = self.track.samples[self.sample_idx].clone();
        self.sample_idx += 1;
        if s.size == 0 || s.size > 4 * 1024 * 1024 {
            return false;
        }
        self.raw_buf.resize(s.size as usize, 0);
        if self.file.seek(SeekFrom::Start(s.offset)).is_err()
            || self.file.read_exact(&mut self.raw_buf).is_err()
        {
            return false;
        }
        let prepend = if s.is_keyframe {
            Some(self.track.sps_pps_annex_b.as_slice())
        } else {
            None
        };
        avcc_sample_to_annex_b(
            &self.raw_buf,
            self.track.nal_len_size,
            prepend,
            &mut self.annex_buf,
        );
        if let Ok(Some(yuv)) = self.decoder.decode(&self.annex_buf) {
            let (w, h) = yuv.dimensions();
            if w > 0 && h > 0 {
                let need = w * h * 4;
                self.rgba_scratch.resize(need, 0);
                yuv.write_rgba8(&mut self.rgba_scratch[..need]);
                let (dw, dh, px) = downscale_rgba_if_needed(
                    &self.rgba_scratch[..need],
                    w as u32,
                    h as u32,
                    self.max_edge,
                );
                self.current_handle = gpui_image::from_rgba(dw, dh, px);
                return true;
            }
        }
        false
    }
}

impl Drop for InlineVideoPlayer {
    fn drop(&mut self) {
        if let Some(a) = self.audio.take() {
            a.stop();
        }
        if self.shred_on_drop {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}
