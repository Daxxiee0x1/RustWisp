//! Pure-Rust VoIP audio I/O bridge (`cpal 0.18` + `ringbuf 0.6`) for `whatsapp-rust` VoIP calls.
//! Streams are created lazily when a call starts and torn down automatically when the call drops
//! its channels, so idle CPU and RAM usage outside active calls is strictly 0.

use anyhow::{Result, anyhow};
use cpal::traits::{DeviceTrait, StreamTrait};
use cpal::{I24, Sample, SampleFormat, U24};
use ringbuf::HeapRb;
use ringbuf::traits::{Consumer as _, Producer as _, Split as _};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use whatsapp_rust::async_channel;

const WA_RATE: u32 = 16_000;
const FRAME_SAMPLES: usize = 960; // 60 ms @ 16 kHz mono

/// Lock-free shared audio energy telemetry for acoustic echo suppression (AES)
/// and real-time active-speaker ring indicators in the call HUD.
#[derive(Default)]
pub struct VoipAudioLevels {
    local_rms_bits: AtomicU32,
    remote_rms_bits: AtomicU32,
}

impl VoipAudioLevels {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub fn set_local_rms(&self, v: f32) {
        self.local_rms_bits.store(v.to_bits(), Ordering::Relaxed);
    }

    pub fn set_remote_rms(&self, v: f32) {
        self.remote_rms_bits.store(v.to_bits(), Ordering::Relaxed);
    }

    pub fn local_rms(&self) -> f32 {
        f32::from_bits(self.local_rms_bits.load(Ordering::Relaxed))
    }

    pub fn remote_rms(&self) -> f32 {
        f32::from_bits(self.remote_rms_bits.load(Ordering::Relaxed))
    }

    pub fn local_speaking(&self) -> bool {
        self.local_rms() > 0.025
    }

    pub fn remote_speaking(&self) -> bool {
        self.remote_rms() > 0.022
    }
}

fn frame_rms(samples: &[i16]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let mut acc = 0.0f64;
    for &s in samples {
        let n = s as f64 / 32768.0;
        acc += n * n;
    }
    (acc / samples.len() as f64).sqrt() as f32
}

/// Pure-Rust voice DSP: 80 Hz DC/rumble high-pass + adaptive noise gate + adaptive AGC +
/// double-talk-aware far-end Acoustic Echo Suppression (AES) + soft-knee limiter.
struct MicVoiceDsp {
    prev_in: f32,
    prev_out: f32,
    gate_gain: f32,
    echo_gain: f32,
    agc_gain: f32,
    noise_floor: f32,
}

impl MicVoiceDsp {
    fn new() -> Self {
        Self {
            prev_in: 0.0,
            prev_out: 0.0,
            gate_gain: 1.0,
            echo_gain: 1.0,
            agc_gain: 1.0,
            noise_floor: 0.006,
        }
    }

    fn process(&mut self, frame: &mut [i16], remote_rms: f32) -> f32 {
        // 1st-order high-pass filter (~80 Hz at 16 kHz) removes DC offset and desk rumble.
        let alpha = 0.969f32;
        for s in frame.iter_mut() {
            let x = *s as f32 / 32768.0;
            let y = alpha * (self.prev_out + x - self.prev_in);
            self.prev_in = x;
            self.prev_out = y;
            *s = (y.clamp(-1.0, 1.0) * 32767.0) as i16;
        }
        let raw_rms = frame_rms(frame);
        // Track ambient noise floor during quiet frames and apply adaptive noise gate.
        if raw_rms < self.noise_floor * 1.6 {
            self.noise_floor = (self.noise_floor * 0.96 + raw_rms * 0.04).clamp(0.002, 0.025);
        }
        let gate_thresh = (self.noise_floor * 1.45).max(0.007);
        let target_gate = if raw_rms < gate_thresh { 0.16 } else { 1.0 };
        self.gate_gain += (target_gate - self.gate_gain) * 0.35;
        // Far-end Acoustic Echo Suppression (AES): duck mic bleed when peer audio is loud.
        //    and near-end user isn't clearly double-talking above the speaker echo.
        let target_echo = if remote_rms > 0.045 && raw_rms < remote_rms * 0.85 {
            0.15
        } else if remote_rms > 0.03 && raw_rms < remote_rms * 0.55 {
            0.35
        } else {
            1.0
        };
        self.echo_gain += (target_echo - self.echo_gain) * 0.4;
        // Automatic Gain Control (AGC) when user is actively speaking (not during echo).
        if raw_rms > gate_thresh * 1.4 && target_echo > 0.9 {
            let desired = (0.14 / raw_rms.max(0.015)).clamp(0.65, 2.2);
            let rate = if desired < self.agc_gain { 0.28 } else { 0.08 };
            self.agc_gain += (desired - self.agc_gain) * rate;
        }
        let total_gain = (self.gate_gain * self.echo_gain * self.agc_gain).clamp(0.10, 2.2);
        // Gain application + soft-knee limiter to prevent VoIP talkspurt clipping.
        for s in frame.iter_mut() {
            let scaled = (*s as f32 / 32768.0) * total_gain;
            let limited = if scaled.abs() > 0.88 {
                scaled.signum() * (0.88 + 0.12 * ((scaled.abs() - 0.88) / 0.12).tanh())
            } else {
                scaled
            };
            *s = (limited.clamp(-1.0, 1.0) * 32767.0) as i16;
        }
        (raw_rms * total_gain).min(1.0)
    }
}

fn resample_into(src: &[i16], src_rate: u32, dst_rate: u32, pos: &mut f64, out: &mut Vec<i16>) {
    if src.is_empty() {
        return;
    }
    let step = src_rate as f64 / dst_rate as f64;
    let mut p = *pos;
    while p < src.len() as f64 {
        let i = p as usize;
        let frac = p - i as f64;
        let a = src[i] as f64;
        let b = if i + 1 < src.len() {
            src[i + 1] as f64
        } else {
            a
        };
        out.push((a + (b - a) * frac).round() as i16);
        p += step;
    }
    *pos = p - src.len() as f64;
}

fn default_config(
    device: &cpal::Device,
    input: bool,
) -> Result<(cpal::StreamConfig, SampleFormat)> {
    let supported = if input {
        device.default_input_config()
    } else {
        device.default_output_config()
    }
    .map_err(|e| anyhow!("audio device config failed: {e}"))?;
    let format = supported.sample_format();
    Ok((supported.into(), format))
}

pub fn spawn_mic_with_dsp(
    preferred: &str,
    levels: Arc<VoipAudioLevels>,
) -> Result<async_channel::Receiver<Vec<i16>>> {
    let device = crate::audio_engine::resolve_input_device(preferred)?;
    let (config, format) = default_config(&device, true)?;
    let src_rate = config.sample_rate;
    let channels = config.channels as usize;

    let (tx, rx) = async_channel::bounded::<Vec<i16>>(4);
    let ring = HeapRb::<i16>::new(src_rate as usize);
    let (prod, mut cons) = ring.split();
    let alive = Arc::new(AtomicBool::new(true));

    let alive_drain = Arc::clone(&alive);
    let tx_drain = tx.clone();
    tokio::spawn(async move {
        let mut pop_buf = vec![0i16; (src_rate as usize / 4).max(FRAME_SAMPLES)];
        let mut acc: Vec<i16> = Vec::with_capacity(FRAME_SAMPLES * 2);
        let mut pos = 0.0f64;
        let mut dsp = MicVoiceDsp::new();
        loop {
            if !alive_drain.load(Ordering::Relaxed) || tx_drain.is_closed() {
                break;
            }
            let n = cons.pop_slice(&mut pop_buf);
            if n == 0 {
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
                continue;
            }
            resample_into(&pop_buf[..n], src_rate, WA_RATE, &mut pos, &mut acc);
            while acc.len() >= FRAME_SAMPLES {
                let rest = acc.split_off(FRAME_SAMPLES);
                let mut frame = std::mem::replace(&mut acc, rest);
                let out_rms = dsp.process(&mut frame, levels.remote_rms());
                levels.set_local_rms(out_rms);
                let _ = tx_drain.try_send(frame);
            }
        }
        levels.set_local_rms(0.0);
    });

    let teardown = tx;
    let alive_thread = alive;
    std::thread::spawn(move || {
        if let Ok(stream) = build_input_stream(&device, &config, format, channels, prod) {
            if stream.play().is_ok() {
                while !teardown.is_closed() && alive_thread.load(Ordering::Relaxed) {
                    std::thread::park_timeout(std::time::Duration::from_millis(200));
                }
            }
        }
        alive_thread.store(false, Ordering::Relaxed);
    });

    Ok(rx)
}

fn build_input_stream<P>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    format: SampleFormat,
    channels: usize,
    mut prod: P,
) -> Result<cpal::Stream>
where
    P: ringbuf::traits::Producer<Item = i16> + Send + 'static,
{
    macro_rules! build {
        ($t:ty) => {{
            let mut mono: Vec<i16> = Vec::with_capacity(2048);
            device
                .build_input_stream(
                    config.clone(),
                    move |data: &[$t], _| {
                        mono.clear();
                        for frame in data.chunks(channels) {
                            let mut sum = 0i32;
                            for &s in frame {
                                sum += i16::from_sample(s) as i32;
                            }
                            mono.push((sum / channels.max(1) as i32) as i16);
                        }
                        let _ = prod.push_slice(&mono);
                    },
                    |_e| {},
                    None,
                )
                .map_err(|e| anyhow!("build input stream: {e}"))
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

pub fn spawn_speaker_with_dsp(
    preferred: &str,
    levels: Arc<VoipAudioLevels>,
) -> Result<async_channel::Sender<Vec<i16>>> {
    let device = crate::audio_engine::resolve_output_device(preferred)?;
    let (config, format) = default_config(&device, false)?;
    let dst_rate = config.sample_rate;
    let channels = config.channels as usize;

    let ring = HeapRb::<i16>::new(dst_rate as usize);
    let (mut prod, cons) = ring.split();

    // Pre-roll ~100 ms of silence on Windows WASAPI to absorb shared-mode scheduling jitter.
    #[cfg(target_os = "windows")]
    {
        let _ = prod.push_slice(&vec![0i16; dst_rate as usize / 10]);
    }

    let (tx, rx) = async_channel::bounded::<Vec<i16>>(64);
    let teardown = Arc::new(AtomicBool::new(false));
    let teardown_drain = Arc::clone(&teardown);

    tokio::spawn(async move {
        let mut resampled: Vec<i16> = Vec::with_capacity(4096);
        let mut pos = 0.0f64;
        while let Ok(frame) = rx.recv().await {
            levels.set_remote_rms(frame_rms(&frame));
            resampled.clear();
            resample_into(&frame, WA_RATE, dst_rate, &mut pos, &mut resampled);
            let _ = prod.push_slice(&resampled);
        }
        levels.set_remote_rms(0.0);
        teardown_drain.store(true, Ordering::Relaxed);
    });

    std::thread::spawn(move || {
        if let Ok(stream) = build_output_stream(&device, &config, format, channels, cons) {
            if stream.play().is_ok() {
                while !teardown.load(Ordering::Relaxed) {
                    std::thread::park_timeout(std::time::Duration::from_millis(200));
                }
            }
        }
    });

    Ok(tx)
}

fn build_output_stream<C>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    format: SampleFormat,
    channels: usize,
    mut cons: C,
) -> Result<cpal::Stream>
where
    C: ringbuf::traits::Consumer<Item = i16> + Send + 'static,
{
    macro_rules! build {
        ($t:ty) => {{
            device
                .build_output_stream(
                    config.clone(),
                    move |data: &mut [$t], _| {
                        for frame in data.chunks_mut(channels) {
                            let s: i16 = cons.try_pop().unwrap_or(0);
                            let v = <$t>::from_sample(s);
                            for out in frame.iter_mut() {
                                *out = v;
                            }
                        }
                    },
                    |_e| {},
                    None,
                )
                .map_err(|e| anyhow!("build output stream: {e}"))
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
