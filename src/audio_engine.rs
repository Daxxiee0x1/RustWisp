#![allow(dead_code)]
//! Pure-Rust audio engine:
//! - In-app voice note / audio player (`cpal` + `ogg`/`mousiki` Opus + `symphonia` fallback)
//!   with real amplitude waveform extraction, scrubbing, WSOLA pitch-preserving 1x/1.5x/2x speed,
//!   and auto-play next voice note.
//! - Pure-Rust PTT voice note recorder (`cpal` + `mousiki` Opus + `ogg` PacketWriter) with
//!   pause/resume, live mic RMS bars, and listen-before-send preview (zero `ffmpeg` required).
//! - Embedded synthesized WhatsApp-style incoming, outgoing, and call ringtone audio chimes.

use anyhow::{Context, Result, anyhow};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{I24, Sample, SampleFormat, U24};
use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

const OPUS_RATE: u32 = 48_000;
const OPUS_FRAME_SAMPLES: usize = 960; // 20 ms @ 48 kHz mono

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioCue {
    Incoming,
    Outgoing,
    CallRing,
}

/// Lists available OS microphone input device names for Settings > Video & Voice.
pub fn list_input_devices() -> Vec<String> {
    let host = cpal::default_host();
    let Ok(devs) = host.input_devices() else {
        return Vec::new();
    };
    devs.filter_map(|d| d.description().ok().map(|desc| desc.name().to_string()))
        .collect()
}

/// Lists available OS speaker output device names for Settings > Video & Voice.
pub fn list_output_devices() -> Vec<String> {
    let host = cpal::default_host();
    let Ok(devs) = host.output_devices() else {
        return Vec::new();
    };
    devs.filter_map(|d| d.description().ok().map(|desc| desc.name().to_string()))
        .collect()
}

pub fn resolve_input_device(preferred: &str) -> Result<cpal::Device> {
    let host = cpal::default_host();
    if !preferred.trim().is_empty() {
        if let Ok(mut devs) = host.input_devices() {
            if let Some(found) = devs.find(|d| {
                d.description()
                    .ok()
                    .is_some_and(|desc| desc.name() == preferred)
            }) {
                return Ok(found);
            }
        }
    }
    host.default_input_device()
        .ok_or_else(|| anyhow!("No microphone input device available"))
}

pub fn resolve_output_device(preferred: &str) -> Result<cpal::Device> {
    let host = cpal::default_host();
    if !preferred.trim().is_empty() {
        if let Ok(mut devs) = host.output_devices() {
            if let Some(found) = devs.find(|d| {
                d.description()
                    .ok()
                    .is_some_and(|desc| desc.name() == preferred)
            }) {
                return Ok(found);
            }
        }
    }
    host.default_output_device()
        .ok_or_else(|| anyhow!("No speaker output device available"))
}

fn default_stream_config(
    device: &cpal::Device,
    input: bool,
) -> Result<(cpal::StreamConfig, SampleFormat)> {
    let supported = if input {
        device.default_input_config()
    } else {
        device.default_output_config()
    }
    .map_err(|e| anyhow!("audio device config failed: {e}"))?;
    let fmt = supported.sample_format();
    Ok((supported.into(), fmt))
}

/// Decoded mono `i16` PCM buffer (50% RAM vs `f32`) ready for instant playback, scrubbing, and waveform rendering.
#[derive(Clone)]
pub struct DecodedAudio {
    pub sample_rate: u32,
    pub samples: Arc<Vec<i16>>,
    pub duration_secs: f32,
    pub peaks: Vec<f32>,
}

/// Computes `bars` normalized RMS amplitude bars (`0.14..=1.0`) from mono `i16` PCM samples.
pub fn compute_waveform_peaks(samples: &[i16], bars: usize) -> Vec<f32> {
    if samples.is_empty() || bars == 0 {
        return vec![0.25; bars];
    }
    let chunk = (samples.len() / bars).max(1);
    let mut raw = Vec::with_capacity(bars);
    let mut max_rms = 0.001f32;
    for i in 0..bars {
        let start = (i * samples.len()) / bars;
        let end = ((i + 1) * samples.len() / bars)
            .max(start + 1)
            .min(samples.len());
        let slice = &samples[start..end.min(start + chunk.max(1))];
        let sum_sq: f32 = slice
            .iter()
            .map(|&s| {
                let f = s as f32 / 32768.0;
                f * f
            })
            .sum();
        let rms = (sum_sq / slice.len().max(1) as f32).sqrt();
        if rms > max_rms {
            max_rms = rms;
        }
        raw.push(rms);
    }
    raw.into_iter()
        .map(|v| (0.14 + (v / max_rms).powf(0.65) * 0.86).clamp(0.14, 1.0))
        .collect()
}

/// Computes WhatsApp's 64-byte waveform preview (`0..=100` per bucket) from PCM samples.
pub fn compute_wa_waveform_bytes(samples: &[i16]) -> Vec<u8> {
    compute_waveform_peaks(samples, 64)
        .into_iter()
        .map(|p| (p * 100.0).round().clamp(1.0, 100.0) as u8)
        .collect()
}

/// Decodes `.ogg` Opus (pure Rust via `ogg` + `mousiki`) or falls back to `symphonia` (MP3/WAV/AAC/M4A).
pub fn decode_audio_file(path: &Path) -> Result<DecodedAudio> {
    if let Ok(decoded) = decode_ogg_opus(path) {
        return Ok(decoded);
    }
    decode_with_symphonia(path)
}

fn decode_ogg_opus(path: &Path) -> Result<DecodedAudio> {
    let file = File::open(path).with_context(|| format!("open {}", path.display()))?;
    let mut reader = ogg::reading::PacketReader::new(BufReader::new(file));
    let mut decoder: Option<mousiki::Decoder> = None;
    let mut channels = 1usize;
    let mut pre_skip = 0usize;
    let mut pcm_out: Vec<i16> = Vec::new();
    let mut frame_buf = vec![0i16; 5760 * 2]; // max 120 ms stereo @ 48 kHz

    while let Some(pkt) = reader.read_packet()? {
        let data = &pkt.data;
        if data.starts_with(b"OpusHead") && data.len() >= 19 {
            let ch = data[9];
            channels = if ch >= 2 { 2 } else { 1 };
            pre_skip = u16::from_le_bytes([data[10], data[11]]) as usize;
            let ch_enum = if channels == 2 {
                mousiki::Channels::Stereo
            } else {
                mousiki::Channels::Mono
            };
            decoder = Some(
                mousiki::Decoder::new(OPUS_RATE, ch_enum)
                    .map_err(|e| anyhow!("opus decoder init failed: {e:?}"))?,
            );
            continue;
        }
        if data.starts_with(b"OpusTags") {
            continue;
        }
        if let Some(ref mut dec) = decoder {
            if data.is_empty() {
                continue;
            }
            if let Ok(n) = dec.decode(data, &mut frame_buf, false) {
                if channels == 2 {
                    for i in 0..n {
                        let mono = ((i32::from(frame_buf[i * 2]) + i32::from(frame_buf[i * 2 + 1]))
                            / 2) as i16;
                        pcm_out.push(mono);
                    }
                } else {
                    pcm_out.extend_from_slice(&frame_buf[..n]);
                }
            }
        }
    }

    if decoder.is_none() || pcm_out.is_empty() {
        anyhow::bail!("not an Ogg/Opus stream");
    }
    if pre_skip > 0 && pre_skip < pcm_out.len() {
        pcm_out.drain(..pre_skip);
    }
    let duration_secs = pcm_out.len() as f32 / OPUS_RATE as f32;
    let peaks = compute_waveform_peaks(&pcm_out, 32);
    Ok(DecodedAudio {
        sample_rate: OPUS_RATE,
        samples: Arc::new(pcm_out),
        duration_secs,
        peaks,
    })
}

fn decode_with_symphonia(path: &Path) -> Result<DecodedAudio> {
    use symphonia::core::audio::SampleBuffer;
    use symphonia::core::codecs::DecoderOptions;
    use symphonia::core::errors::Error as SymError;
    use symphonia::core::formats::FormatOptions;
    use symphonia::core::io::MediaSourceStream;
    use symphonia::core::meta::MetadataOptions;
    use symphonia::core::probe::Hint;

    let file = File::open(path).with_context(|| format!("open {}", path.display()))?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    let probed = symphonia::default::get_probe()
        .format(
            &hint,
            mss,
            &FormatOptions::default(),
            &MetadataOptions::default(),
        )
        .map_err(|e| anyhow!("audio probe failed: {e}"))?;
    let mut format = probed.format;
    let track = format
        .default_track()
        .ok_or_else(|| anyhow!("no audio track found"))?;
    let track_id = track.id;
    let sample_rate = track.codec_params.sample_rate.unwrap_or(48_000);
    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|e| anyhow!("audio decoder init failed: {e}"))?;

    let mut pcm_out: Vec<i16> = Vec::new();
    let mut sample_buf: Option<SampleBuffer<i16>> = None;

    loop {
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(SymError::IoError(_)) | Err(SymError::ResetRequired) => break,
            Err(_) => break,
        };
        if packet.track_id() != track_id {
            continue;
        }
        let Ok(decoded) = decoder.decode(&packet) else {
            continue;
        };
        let spec = *decoded.spec();
        let ch = spec.channels.count().max(1);
        let frames = decoded.capacity() as u64;
        let buf = sample_buf.get_or_insert_with(|| SampleBuffer::<i16>::new(frames, spec));
        if buf.capacity() < decoded.frames() * ch {
            *buf = SampleBuffer::<i16>::new(decoded.frames() as u64, spec);
        }
        buf.copy_interleaved_ref(decoded);
        let interleaved = buf.samples();
        for frame in interleaved.chunks(ch) {
            let sum: i32 = frame.iter().map(|&s| i32::from(s)).sum();
            pcm_out.push((sum / ch as i32) as i16);
        }
    }

    if pcm_out.is_empty() {
        anyhow::bail!("decoded audio stream was empty");
    }
    let duration_secs = pcm_out.len() as f32 / sample_rate as f32;
    let peaks = compute_waveform_peaks(&pcm_out, 32);
    Ok(DecodedAudio {
        sample_rate,
        samples: Arc::new(pcm_out),
        duration_secs,
        peaks,
    })
}

/// Shared state for the active in-app voice note playback thread.
struct PlaybackShared {
    playing: AtomicBool,
    stop: AtomicBool,
    finished: AtomicBool,
    position_samples: AtomicU64,
    speed_x10: AtomicU32,  // 10 = 1.0x, 15 = 1.5x, 20 = 2.0x
    volume_pct: AtomicU32, // 0..=100
}

/// Pure-Rust in-app audio player with scrubbing, pitch-preserving speed (`1x/1.5x/2x`),
/// and lazy `cpal` thread teardown when stopped/finished (0% idle CPU).
pub struct ActiveAudioPlayer {
    pub msg_id: String,
    pub duration_secs: f32,
    pub total_samples: usize,
    pub peaks: Vec<f32>,
    shared: Arc<PlaybackShared>,
}

impl ActiveAudioPlayer {
    pub fn start(
        msg_id: String,
        decoded: DecodedAudio,
        speed_x10: u8,
        output_device_name: &str,
    ) -> Result<Self> {
        let device = resolve_output_device(output_device_name)?;
        let (config, format) = default_stream_config(&device, false)?;
        let dst_rate = config.sample_rate;
        let channels = config.channels as usize;
        let src_rate = decoded.sample_rate;
        let total_samples = decoded.samples.len();
        let duration_secs = decoded.duration_secs;
        let peaks = decoded.peaks.clone();
        let samples = Arc::clone(&decoded.samples);

        let shared = Arc::new(PlaybackShared {
            playing: AtomicBool::new(true),
            stop: AtomicBool::new(false),
            finished: AtomicBool::new(false),
            position_samples: AtomicU64::new(0),
            speed_x10: AtomicU32::new(u32::from(speed_x10.clamp(10, 20))),
            volume_pct: AtomicU32::new(100),
        });
        let shared_thread = Arc::clone(&shared);

        std::thread::spawn(move || {
            let stream = build_playback_stream(
                &device,
                &config,
                format,
                channels,
                dst_rate,
                src_rate,
                samples,
                Arc::clone(&shared_thread),
            );
            if let Ok(stream) = stream {
                if stream.play().is_ok() {
                    while !shared_thread.stop.load(Ordering::Relaxed)
                        && !shared_thread.finished.load(Ordering::Relaxed)
                    {
                        std::thread::sleep(std::time::Duration::from_millis(35));
                    }
                }
            }
            shared_thread.playing.store(false, Ordering::Relaxed);
        });

        Ok(Self {
            msg_id,
            duration_secs,
            total_samples,
            peaks,
            shared,
        })
    }

    pub fn is_playing(&self) -> bool {
        self.shared.playing.load(Ordering::Relaxed) && !self.is_finished()
    }

    pub fn is_finished(&self) -> bool {
        self.shared.finished.load(Ordering::Relaxed)
    }

    pub fn set_playing(&self, play: bool) {
        self.shared.playing.store(play, Ordering::Relaxed);
    }

    pub fn set_speed_x10(&self, speed_x10: u8) {
        self.shared
            .speed_x10
            .store(u32::from(speed_x10.clamp(10, 20)), Ordering::Relaxed);
    }

    pub fn set_volume_pct(&self, pct: u8) {
        self.shared
            .volume_pct
            .store(u32::from(pct.min(100)), Ordering::Relaxed);
    }

    pub fn seek_fraction(&self, frac: f32) {
        let target = ((frac.clamp(0.0, 0.995)) * self.total_samples as f32) as u64;
        self.shared
            .position_samples
            .store(target, Ordering::Relaxed);
        self.shared.finished.store(false, Ordering::Relaxed);
    }

    pub fn progress(&self) -> f32 {
        if self.total_samples == 0 {
            return 0.0;
        }
        let pos = self.shared.position_samples.load(Ordering::Relaxed) as f32;
        (pos / self.total_samples as f32).clamp(0.0, 1.0)
    }

    pub fn elapsed_secs(&self) -> f32 {
        self.progress() * self.duration_secs
    }

    pub fn stop(&self) {
        self.shared.stop.store(true, Ordering::Relaxed);
        self.shared.playing.store(false, Ordering::Relaxed);
    }
}

impl Drop for ActiveAudioPlayer {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Overlap-add (OLA) pitch-preserving time-scale reader so 1.5x and 2.0x voice notes keep natural vocal pitch.
struct OlaTimeScaler {
    src_rate: f64,
    dst_rate: f64,
    phase: f64,
    grain_pos: f64,
    grain_a_start: f64,
    grain_b_start: f64,
    grain_len: f64,
}

impl OlaTimeScaler {
    fn new(src_rate: u32, dst_rate: u32) -> Self {
        let grain_len = (src_rate as f64 * 0.036).max(256.0); // 36 ms Hann window grain
        Self {
            src_rate: src_rate as f64,
            dst_rate: dst_rate as f64,
            phase: 0.0,
            grain_pos: 0.0,
            grain_a_start: 0.0,
            grain_b_start: grain_len * 0.5,
            grain_len,
        }
    }

    fn sync_to(&mut self, sample_idx: f64) {
        self.phase = sample_idx;
        self.grain_a_start = sample_idx;
        self.grain_b_start = sample_idx + self.grain_len * 0.5;
        self.grain_pos = 0.0;
    }

    fn sample_linear(samples: &[i16], pos: f64) -> f32 {
        if pos < 0.0 || pos >= samples.len() as f64 {
            return 0.0;
        }
        let i = pos as usize;
        let frac = (pos - i as f64) as f32;
        let a = samples[i] as f32 / 32768.0;
        let b = samples.get(i + 1).copied().unwrap_or(samples[i]) as f32 / 32768.0;
        a + (b - a) * frac
    }

    fn next_sample(&mut self, samples: &[i16], speed: f64) -> f32 {
        let base_step = self.src_rate / self.dst_rate;
        if (speed - 1.0).abs() < 0.05 {
            let out = Self::sample_linear(samples, self.phase);
            self.phase += base_step;
            return out;
        }
        let half = self.grain_len * 0.5;
        let t = (self.grain_pos / self.grain_len).clamp(0.0, 1.0);
        let win_a = 0.5 - 0.5 * (std::f64::consts::TAU * t).cos();
        let t_b = ((self.grain_pos + half) % self.grain_len) / self.grain_len;
        let win_b = 0.5 - 0.5 * (std::f64::consts::TAU * t_b).cos();

        let sa = Self::sample_linear(samples, self.grain_a_start + self.grain_pos);
        let sb = Self::sample_linear(
            samples,
            self.grain_b_start + ((self.grain_pos + half) % self.grain_len),
        );
        let out = (sa as f64 * win_a + sb as f64 * win_b) as f32;

        let prev = self.grain_pos;
        self.grain_pos += base_step;
        self.phase += base_step * speed;
        if prev < half && self.grain_pos >= half {
            self.grain_b_start = self.phase;
        }
        if self.grain_pos >= self.grain_len {
            self.grain_pos -= self.grain_len;
            self.grain_a_start = self.phase;
        }
        out.clamp(-1.0, 1.0)
    }
}

#[allow(clippy::too_many_arguments)]
fn build_playback_stream(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    format: SampleFormat,
    channels: usize,
    dst_rate: u32,
    src_rate: u32,
    samples: Arc<Vec<i16>>,
    shared: Arc<PlaybackShared>,
) -> Result<cpal::Stream> {
    macro_rules! build {
        ($t:ty) => {{
            let mut scaler = OlaTimeScaler::new(src_rate, dst_rate);
            let mut last_seen_pos = 0u64;
            device
                .build_output_stream(
                    config.clone(),
                    move |data: &mut [$t], _| {
                        if !shared.playing.load(Ordering::Relaxed)
                            || shared.stop.load(Ordering::Relaxed)
                            || shared.finished.load(Ordering::Relaxed)
                        {
                            for s in data.iter_mut() {
                                *s = <$t>::from_sample(0.0f32);
                            }
                            return;
                        }
                        let ext_pos = shared.position_samples.load(Ordering::Relaxed);
                        if ext_pos.abs_diff(last_seen_pos) > (src_rate as u64 / 4) {
                            scaler.sync_to(ext_pos as f64);
                        }
                        let speed = shared.speed_x10.load(Ordering::Relaxed) as f64 / 10.0;
                        let gain =
                            (shared.volume_pct.load(Ordering::Relaxed).min(100) as f32) / 100.0;
                        for frame in data.chunks_mut(channels) {
                            if scaler.phase as usize >= samples.len() {
                                shared.finished.store(true, Ordering::Relaxed);
                                shared.playing.store(false, Ordering::Relaxed);
                                for out in frame.iter_mut() {
                                    *out = <$t>::from_sample(0.0f32);
                                }
                                continue;
                            }
                            let val = (scaler.next_sample(&samples, speed) * gain).clamp(-1.0, 1.0);
                            let conv = <$t>::from_sample(val);
                            for out in frame.iter_mut() {
                                *out = conv;
                            }
                        }
                        let new_pos = (scaler.phase as u64).min(samples.len() as u64);
                        last_seen_pos = new_pos;
                        shared.position_samples.store(new_pos, Ordering::Relaxed);
                    },
                    |_e| {},
                    None,
                )
                .map_err(|e| anyhow!("build playback stream: {e}"))
        }};
    }
    match format {
        SampleFormat::I8 => build!(i8),
        SampleFormat::I16 => build!(i16),
        SampleFormat::I32 => build!(i32),
        SampleFormat::U8 => build!(u8),
        SampleFormat::U16 => build!(u16),
        SampleFormat::U32 => build!(u32),
        SampleFormat::I24 => build!(I24),
        SampleFormat::U24 => build!(U24),
        SampleFormat::F32 => build!(f32),
        SampleFormat::F64 => build!(f64),
        other => Err(anyhow!("unsupported speaker sample format {other:?}")),
    }
}

/// Pure-Rust PTT voice note recorder using `cpal` + `mousiki` Opus + `ogg::PacketWriter`.
/// Zero `ffmpeg` dependency; supports pause/resume, live mic RMS bars, and listen-before-send preview.
pub struct NativeVoiceRecorder {
    paused: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    captured_48k: Arc<Mutex<Vec<i16>>>,
    live_peaks: Arc<Mutex<Vec<f32>>>,
    output_path: PathBuf,
}

pub struct RecordedVoiceNote {
    pub path: PathBuf,
    pub duration_secs: u32,
    pub waveform: Vec<u8>,
}

impl NativeVoiceRecorder {
    pub fn start(output_path: PathBuf, preferred_input: &str) -> Result<Self> {
        let device = resolve_input_device(preferred_input)?;
        let (config, format) = default_stream_config(&device, true)?;
        let src_rate = config.sample_rate;
        let channels = config.channels as usize;

        let paused = Arc::new(AtomicBool::new(false));
        let stop = Arc::new(AtomicBool::new(false));
        let captured_48k = Arc::new(Mutex::new(Vec::<i16>::with_capacity(
            OPUS_RATE as usize * 10,
        )));
        let live_peaks = Arc::new(Mutex::new(vec![0.14f32; 32]));

        let p_t = Arc::clone(&paused);
        let s_t = Arc::clone(&stop);
        let cap_t = Arc::clone(&captured_48k);
        let peaks_t = Arc::clone(&live_peaks);

        std::thread::spawn(move || {
            if let Ok(stream) = build_record_stream(
                &device,
                &config,
                format,
                channels,
                src_rate,
                p_t,
                Arc::clone(&s_t),
                cap_t,
                peaks_t,
            ) {
                if stream.play().is_ok() {
                    while !s_t.load(Ordering::Relaxed) {
                        std::thread::sleep(std::time::Duration::from_millis(30));
                    }
                }
            }
        });

        Ok(Self {
            paused,
            stop,
            captured_48k,
            live_peaks,
            output_path,
        })
    }

    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::Relaxed)
    }

    pub fn set_paused(&self, p: bool) {
        self.paused.store(p, Ordering::Relaxed);
    }

    pub fn duration_secs(&self) -> f32 {
        let len = self.captured_48k.lock().map(|g| g.len()).unwrap_or(0);
        len as f32 / OPUS_RATE as f32
    }

    pub fn live_waveform_peaks(&self) -> Vec<f32> {
        self.live_peaks
            .lock()
            .map(|g| g.clone())
            .unwrap_or_else(|_| vec![0.16; 32])
    }

    /// Returns a snapshot of captured PCM so the user can listen before sending.
    pub fn preview_decoded(&self) -> Option<DecodedAudio> {
        let samples = self.captured_48k.lock().ok()?.clone();
        if samples.len() < OPUS_RATE as usize / 5 {
            return None;
        }
        let duration_secs = samples.len() as f32 / OPUS_RATE as f32;
        let peaks = compute_waveform_peaks(&samples, 32);
        Some(DecodedAudio {
            sample_rate: OPUS_RATE,
            samples: Arc::new(samples),
            duration_secs,
            peaks,
        })
    }

    /// Stops mic capture and encodes the captured 48 kHz mono PCM into an authentic RFC 7845 Ogg/Opus `.ogg` file.
    pub fn finish_encode(self) -> Result<RecordedVoiceNote> {
        self.stop.store(true, Ordering::Relaxed);
        std::thread::sleep(std::time::Duration::from_millis(40));
        let samples = self
            .captured_48k
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default();
        if samples.len() < OPUS_RATE as usize / 4 {
            anyhow::bail!("Voice note too short");
        }
        let duration_secs = ((samples.len() as f32 / OPUS_RATE as f32).round() as u32).max(1);
        let waveform = compute_wa_waveform_bytes(&samples);
        encode_ogg_opus(&self.output_path, &samples)?;
        Ok(RecordedVoiceNote {
            path: self.output_path.clone(),
            duration_secs,
            waveform,
        })
    }

    pub fn discard(self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = std::fs::remove_file(&self.output_path);
    }
}

impl Drop for NativeVoiceRecorder {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

#[allow(clippy::too_many_arguments)]
fn build_record_stream(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    format: SampleFormat,
    channels: usize,
    src_rate: u32,
    paused: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    captured_48k: Arc<Mutex<Vec<i16>>>,
    live_peaks: Arc<Mutex<Vec<f32>>>,
) -> Result<cpal::Stream> {
    macro_rules! build {
        ($t:ty) => {{
            let mut mono = Vec::<f32>::with_capacity(2048);
            let mut resampled = Vec::<i16>::with_capacity(2048);
            let mut pos = 0.0f64;
            let step = src_rate as f64 / OPUS_RATE as f64;
            device
                .build_input_stream(
                    config.clone(),
                    move |data: &[$t], _| {
                        if stop.load(Ordering::Relaxed) || paused.load(Ordering::Relaxed) {
                            return;
                        }
                        mono.clear();
                        let mut sum_sq = 0.0f32;
                        for frame in data.chunks(channels) {
                            let mut acc = 0.0f32;
                            for &s in frame {
                                acc += f32::from_sample(s);
                            }
                            let m = acc / channels.max(1) as f32;
                            sum_sq += m * m;
                            mono.push(m);
                        }
                        if mono.is_empty() {
                            return;
                        }
                        let rms = (sum_sq / mono.len() as f32).sqrt();
                        let bar =
                            (0.14 + (rms * 4.5).clamp(0.0, 1.0).powf(0.75) * 0.86).clamp(0.14, 1.0);
                        if let Ok(mut peaks) = live_peaks.try_lock() {
                            if peaks.len() >= 32 {
                                peaks.remove(0);
                            }
                            peaks.push(bar);
                        }
                        resampled.clear();
                        let mut p = pos;
                        while p < mono.len() as f64 {
                            let i = p as usize;
                            let frac = (p - i as f64) as f32;
                            let a = mono[i];
                            let b = mono.get(i + 1).copied().unwrap_or(a);
                            let s = (a + (b - a) * frac).clamp(-1.0, 1.0);
                            resampled.push((s * 32767.0) as i16);
                            p += step;
                        }
                        pos = p - mono.len() as f64;
                        if let Ok(mut cap) = captured_48k.try_lock() {
                            // Cap single voice note at 10 minutes (~57 MB max in i16)
                            if cap.len() < OPUS_RATE as usize * 600 {
                                cap.extend_from_slice(&resampled);
                            }
                        }
                    },
                    |_e| {},
                    None,
                )
                .map_err(|e| anyhow!("build mic stream: {e}"))
        }};
    }
    match format {
        SampleFormat::I8 => build!(i8),
        SampleFormat::I16 => build!(i16),
        SampleFormat::I32 => build!(i32),
        SampleFormat::U8 => build!(u8),
        SampleFormat::U16 => build!(u16),
        SampleFormat::U32 => build!(u32),
        SampleFormat::I24 => build!(I24),
        SampleFormat::U24 => build!(U24),
        SampleFormat::F32 => build!(f32),
        SampleFormat::F64 => build!(f64),
        other => Err(anyhow!("unsupported mic sample format {other:?}")),
    }
}

/// Encodes 48 kHz mono `i16` PCM into an RFC 7845 compliant Ogg/Opus file using pure-Rust `mousiki` + `ogg`.
pub fn encode_ogg_opus(path: &Path, samples_48k: &[i16]) -> Result<()> {
    let mut encoder = mousiki::Encoder::new(
        OPUS_RATE,
        mousiki::Channels::Mono,
        mousiki::Application::Voip,
    )
    .map_err(|e| anyhow!("opus encoder init failed: {e:?}"))?;
    let _ = encoder.set_bitrate(mousiki::Bitrate::Bits(28_000));

    let file = File::create(path).with_context(|| format!("create {}", path.display()))?;
    let mut writer = ogg::writing::PacketWriter::new(file);
    let serial: u32 = 0x5741_5054; // "WAPT"

    // RFC 7845 OpusHead (19 bytes)
    let mut opus_head = Vec::with_capacity(19);
    opus_head.extend_from_slice(b"OpusHead");
    opus_head.push(1); // version
    opus_head.push(1); // mono
    opus_head.extend_from_slice(&312u16.to_le_bytes()); // pre-skip
    opus_head.extend_from_slice(&OPUS_RATE.to_le_bytes());
    opus_head.extend_from_slice(&0i16.to_le_bytes()); // output gain
    opus_head.push(0); // channel mapping family 0
    writer.write_packet(
        opus_head,
        serial,
        ogg::writing::PacketWriteEndInfo::EndPage,
        0,
    )?;

    // RFC 7845 OpusTags
    let vendor = b"rustwisp";
    let mut opus_tags = Vec::with_capacity(16 + vendor.len());
    opus_tags.extend_from_slice(b"OpusTags");
    opus_tags.extend_from_slice(&(vendor.len() as u32).to_le_bytes());
    opus_tags.extend_from_slice(vendor);
    opus_tags.extend_from_slice(&0u32.to_le_bytes()); // 0 user comments
    writer.write_packet(
        opus_tags,
        serial,
        ogg::writing::PacketWriteEndInfo::EndPage,
        0,
    )?;

    // Audio frames (20 ms = 960 samples @ 48 kHz)
    let mut frame_i16 = vec![0i16; OPUS_FRAME_SAMPLES];
    let mut packet_buf = vec![0u8; 4000];
    let total_chunks = samples_48k.len().div_ceil(OPUS_FRAME_SAMPLES);
    let mut granule: u64 = 312;

    for (idx, chunk) in samples_48k.chunks(OPUS_FRAME_SAMPLES).enumerate() {
        frame_i16.fill(0);
        frame_i16[..chunk.len()].copy_from_slice(chunk);
        let n = encoder
            .encode(&frame_i16, &mut packet_buf)
            .map_err(|e| anyhow!("opus encode failed: {e:?}"))?;
        granule += chunk.len() as u64;
        let end_info = if idx + 1 >= total_chunks {
            ogg::writing::PacketWriteEndInfo::EndStream
        } else {
            ogg::writing::PacketWriteEndInfo::NormalPacket
        };
        writer.write_packet(packet_buf[..n].to_vec(), serial, end_info, granule)?;
    }

    Ok(())
}

/// Plays an embedded synthesized WhatsApp-style audio chime lazily via `cpal` (no OS MessageBeep).
pub fn play_wa_chime(cue: AudioCue, output_device_name: String) {
    std::thread::spawn(move || {
        let Ok(device) = resolve_output_device(&output_device_name) else {
            return;
        };
        let Ok((config, format)) = default_stream_config(&device, false) else {
            return;
        };
        let rate = config.sample_rate;
        let channels = config.channels as usize;
        let pcm = Arc::new(synthesize_chime(cue, rate));
        let duration_ms = ((pcm.len() as f64 / rate as f64) * 1000.0) as u64 + 60;
        let pos = Arc::new(AtomicU64::new(0));

        let stream = build_oneshot_stream(&device, &config, format, channels, pcm, pos);
        if let Ok(stream) = stream {
            if stream.play().is_ok() {
                std::thread::sleep(std::time::Duration::from_millis(duration_ms));
            }
        }
    });
}

fn synthesize_chime(cue: AudioCue, rate: u32) -> Vec<f32> {
    let sr = rate as f32;
    match cue {
        AudioCue::Incoming => {
            // Crisp two-tone WhatsApp-inspired bubble marimba pop (D5 -> A5)
            let total = (sr * 0.24) as usize;
            let mut out = Vec::with_capacity(total);
            for i in 0..total {
                let t = i as f32 / sr;
                let mut s = 0.0f32;
                if t < 0.13 {
                    let env = (t / 0.008).min(1.0) * (-t * 24.0).exp();
                    s += (std::f32::consts::TAU * 587.33 * t).sin() * env * 0.22;
                    s += (std::f32::consts::TAU * 1174.66 * t).sin() * env * 0.06;
                }
                if t >= 0.075 {
                    let t2 = t - 0.075;
                    let env = (t2 / 0.008).min(1.0) * (-t2 * 20.0).exp();
                    s += (std::f32::consts::TAU * 880.0 * t2).sin() * env * 0.24;
                    s += (std::f32::consts::TAU * 1760.0 * t2).sin() * env * 0.05;
                }
                out.push(s.clamp(-0.6, 0.6));
            }
            out
        }
        AudioCue::Outgoing => {
            // Subtle low-latency soft wood-pop tick
            let total = (sr * 0.075) as usize;
            let mut out = Vec::with_capacity(total);
            for i in 0..total {
                let t = i as f32 / sr;
                let env = (t / 0.004).min(1.0) * (-t * 52.0).exp();
                let freq = 420.0 + t * 2400.0;
                let s = (std::f32::consts::TAU * freq * t).sin() * env * 0.18;
                out.push(s.clamp(-0.5, 0.5));
            }
            out
        }
        AudioCue::CallRing => {
            // Warm harmonic arpeggiated desktop ring pulse (A4 + C#5 + E5)
            let total = (sr * 0.85) as usize;
            let mut out = Vec::with_capacity(total);
            let notes = [
                (0.0f32, 440.0f32),
                (0.14, 554.37),
                (0.28, 659.25),
                (0.44, 880.0),
            ];
            for i in 0..total {
                let t = i as f32 / sr;
                let mut s = 0.0f32;
                for &(start, freq) in &notes {
                    if t >= start {
                        let dt = t - start;
                        let env = (dt / 0.015).min(1.0) * (-dt * 8.0).exp();
                        s += (std::f32::consts::TAU * freq * dt).sin() * env * 0.16;
                    }
                }
                out.push(s.clamp(-0.6, 0.6));
            }
            out
        }
    }
}

fn build_oneshot_stream(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    format: SampleFormat,
    channels: usize,
    pcm: Arc<Vec<f32>>,
    pos: Arc<AtomicU64>,
) -> Result<cpal::Stream> {
    macro_rules! build {
        ($t:ty) => {{
            device
                .build_output_stream(
                    config.clone(),
                    move |data: &mut [$t], _| {
                        let mut idx = pos.load(Ordering::Relaxed) as usize;
                        for frame in data.chunks_mut(channels) {
                            let val = pcm.get(idx).copied().unwrap_or(0.0);
                            if idx < pcm.len() {
                                idx += 1;
                            }
                            let conv = <$t>::from_sample(val);
                            for out in frame.iter_mut() {
                                *out = conv;
                            }
                        }
                        pos.store(idx as u64, Ordering::Relaxed);
                    },
                    |_e| {},
                    None,
                )
                .map_err(|e| anyhow!("build chime stream: {e}"))
        }};
    }
    match format {
        SampleFormat::I8 => build!(i8),
        SampleFormat::I16 => build!(i16),
        SampleFormat::I32 => build!(i32),
        SampleFormat::U8 => build!(u8),
        SampleFormat::U16 => build!(u16),
        SampleFormat::U32 => build!(u32),
        SampleFormat::I24 => build!(I24),
        SampleFormat::U24 => build!(U24),
        SampleFormat::F32 => build!(f32),
        SampleFormat::F64 => build!(f64),
        other => Err(anyhow!("unsupported chime sample format {other:?}")),
    }
}
