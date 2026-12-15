//! Real-time E2EE VoIP Webcam Video & Screen-Share Engine
//! (`whatsapp-rust` `VideoSource`/`VideoSink` + `openh264` + optional `nokhwa` camera + `xcap`).
//! Strictly zero idle memory: capture, encoder, and decoder tasks spawn only when video or screen-share is active
//! and immediately drop all frame buffers on stop or hangup.

use crate::types::VoipVideoSourceMode;
use crate::wa_bridge::WaEvent;
use anyhow::{Result, anyhow};
#[cfg(any(
    target_os = "windows",
    target_os = "macos",
    target_os = "linux",
    feature = "voip-camera"
))]
use openh264::OpenH264API;
use openh264::decoder::Decoder;
#[cfg(any(
    target_os = "windows",
    target_os = "macos",
    target_os = "linux",
    feature = "voip-camera"
))]
use openh264::encoder::{
    BitRate, Encoder, EncoderConfig, FrameRate, Profile, RateControlMode, SpsPpsStrategy, UsageType,
};
use openh264::formats::YUVSource;
#[cfg(any(
    target_os = "windows",
    target_os = "macos",
    target_os = "linux",
    feature = "voip-camera"
))]
use openh264::formats::{RgbaSliceU8, YUVBuffer};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
#[cfg(any(
    target_os = "windows",
    target_os = "macos",
    target_os = "linux",
    feature = "voip-camera"
))]
use std::sync::atomic::Ordering;
use tokio::sync::mpsc;
use whatsapp_rust::async_channel;
use whatsapp_rust::voip::VideoFrame;

/// Crisp HD 720p cap for decoded incoming peer video & screen shares.
const MAX_REMOTE_EDGE: u32 = 1280;
#[cfg(feature = "voip-camera")]
const CAMERA_TARGET_W: usize = 1280;
#[cfg(feature = "voip-camera")]
const CAMERA_TARGET_H: usize = 720;
#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
const SCREEN_TARGET_W: usize = 1280;
#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
const SCREEN_TARGET_H: usize = 720;
#[cfg(any(
    target_os = "windows",
    target_os = "macos",
    target_os = "linux",
    feature = "voip-camera"
))]
const LOCAL_PIP_W: u32 = 320;
#[cfg(any(
    target_os = "windows",
    target_os = "macos",
    target_os = "linux",
    feature = "voip-camera"
))]
const LOCAL_PIP_H: u32 = 180;

/// Spawns a `VideoSink` that decodes incoming 1:1 & multi-participant group H.264 Annex-B frames
/// into RGBA (one bounded `openh264::Decoder` per active remote participant) and forwards frames
/// keyed by `participant_jid` via non-blocking `try_send`.
pub fn spawn_remote_video_sink(
    event_tx: mpsc::Sender<WaEvent>,
) -> async_channel::Sender<VideoFrame> {
    let (tx, rx) = async_channel::bounded::<VideoFrame>(12);
    std::thread::spawn(move || {
        let mut decoders: std::collections::HashMap<String, Decoder> =
            std::collections::HashMap::new();
        let mut rgba_scratch = Vec::<u8>::new();
        while let Ok(frame) = rx.recv_blocking() {
            if frame.data.is_empty() {
                continue;
            }
            let participant_jid = frame
                .sender
                .as_ref()
                .map(ToString::to_string)
                .or_else(|| frame.device.as_ref().map(ToString::to_string))
                .or_else(|| frame.pid.map(|p| format!("pid:{p}")))
                .unwrap_or_else(|| "peer".to_string());
            if !decoders.contains_key(&participant_jid) {
                if decoders.len() >= 12 {
                    if let Some(evict) = decoders.keys().next().cloned() {
                        decoders.remove(&evict);
                    }
                }
                let Ok(dec) = Decoder::new() else {
                    continue;
                };
                decoders.insert(participant_jid.clone(), dec);
            }
            let Some(decoder) = decoders.get_mut(&participant_jid) else {
                continue;
            };
            if let Ok(Some(yuv)) = decoder.decode(&frame.data) {
                let (w, h) = yuv.dimensions();
                if w == 0 || h == 0 {
                    continue;
                }
                let need = w * h * 4;
                rgba_scratch.resize(need, 0);
                yuv.write_rgba8(&mut rgba_scratch[..need]);
                let (dw, dh, out_rgba) =
                    downscale_rgba(&rgba_scratch[..need], w as u32, h as u32, MAX_REMOTE_EDGE);
                let _ = event_tx.try_send(WaEvent::CallVideoFrame {
                    participant_jid,
                    width: dw,
                    height: dh,
                    rgba: out_rgba,
                });
            }
        }
    });
    tx
}

/// Spawns a VoIP video source for either `Camera` (native HD 720p webcam via `nokhwa` when built
/// with `--features voip-camera`) or explicit `ScreenShare`. Never silently falls back from Camera
/// to ScreenShare so the user's desktop is never broadcast unexpectedly.
pub fn spawn_video_source(
    mode: VoipVideoSourceMode,
    keyframe_requested: Arc<AtomicBool>,
    stop_flag: Arc<AtomicBool>,
    event_tx: mpsc::Sender<WaEvent>,
) -> Result<(async_channel::Receiver<Vec<u8>>, VoipVideoSourceMode)> {
    match mode {
        VoipVideoSourceMode::Camera => {
            #[cfg(feature = "voip-camera")]
            {
                match spawn_camera_source(
                    Arc::clone(&keyframe_requested),
                    Arc::clone(&stop_flag),
                    event_tx,
                ) {
                    Ok(rx) => Ok((rx, VoipVideoSourceMode::Camera)),
                    Err(e) => Err(anyhow!(
                        "Your camera is unavailable ({e}). Call continues receive-only; use Screen share if needed."
                    )),
                }
            }
            #[cfg(not(feature = "voip-camera"))]
            {
                let _ = (keyframe_requested, stop_flag, event_tx);
                Err(anyhow!(
                    "Your camera is unavailable (camera capture was not enabled in this build; use Screen share)."
                ))
            }
        }
        VoipVideoSourceMode::ScreenShare => {
            let rx = spawn_screen_share_source_with_preview(
                keyframe_requested,
                stop_flag,
                Some(event_tx),
            )?;
            Ok((rx, VoipVideoSourceMode::ScreenShare))
        }
    }
}

#[cfg(feature = "voip-camera")]
fn spawn_camera_source(
    keyframe_requested: Arc<AtomicBool>,
    stop_flag: Arc<AtomicBool>,
    event_tx: mpsc::Sender<WaEvent>,
) -> Result<async_channel::Receiver<Vec<u8>>> {
    use nokhwa::Camera;
    use nokhwa::pixel_format::RgbAFormat;
    use nokhwa::utils::{CameraIndex, RequestedFormat, RequestedFormatType};

    let requested =
        RequestedFormat::new::<RgbAFormat>(RequestedFormatType::AbsoluteHighestFrameRate);
    let probe = Camera::new(CameraIndex::Index(0), requested)
        .map_err(|e| anyhow!("webcam open failed: {e}"))?;
    drop(probe);

    let (tx, rx) = async_channel::bounded::<Vec<u8>>(3);
    std::thread::spawn(move || {
        let requested =
            RequestedFormat::new::<RgbAFormat>(RequestedFormatType::AbsoluteHighestFrameRate);
        let Ok(mut cam) = Camera::new(CameraIndex::Index(0), requested) else {
            return;
        };
        if cam.open_stream().is_err() {
            return;
        }
        let config = EncoderConfig::new()
            .bitrate(BitRate::from_bps(1_850_000))
            .max_frame_rate(FrameRate::from_hz(24.0))
            .usage_type(UsageType::CameraVideoRealTime)
            .rate_control_mode(RateControlMode::Bitrate)
            .sps_pps_strategy(SpsPpsStrategy::ConstantId)
            .profile(Profile::Baseline);
        let Ok(mut encoder) = Encoder::with_api_config(OpenH264API::from_source(), config) else {
            return;
        };

        let mut scaled_rgba = vec![0u8; CAMERA_TARGET_W * CAMERA_TARGET_H * 4];
        let mut pip_rgba = vec![0u8; (LOCAL_PIP_W * LOCAL_PIP_H * 4) as usize];
        let mut frame_no = 0u64;
        while !stop_flag.load(Ordering::Relaxed) && !tx.is_closed() {
            let tick_start = std::time::Instant::now();
            if let Ok(buf) = cam.frame() {
                if let Ok(decoded) = buf.decode_image::<RgbAFormat>() {
                    let (sw, sh) = (decoded.width(), decoded.height());
                    let raw = decoded.as_raw();
                    if sw > 0 && sh > 0 {
                        blit_fit_bilinear_rgba(
                            raw,
                            sw as usize,
                            sh as usize,
                            &mut scaled_rgba,
                            CAMERA_TARGET_W,
                            CAMERA_TARGET_H,
                        );
                        if frame_no % 2 == 0 {
                            blit_fit_bilinear_rgba(
                                &scaled_rgba,
                                CAMERA_TARGET_W,
                                CAMERA_TARGET_H,
                                &mut pip_rgba,
                                LOCAL_PIP_W as usize,
                                LOCAL_PIP_H as usize,
                            );
                            let _ = event_tx.try_send(WaEvent::LocalCallVideoFrame {
                                width: LOCAL_PIP_W,
                                height: LOCAL_PIP_H,
                                rgba: pip_rgba.clone(),
                            });
                        }
                        if keyframe_requested.swap(false, Ordering::AcqRel) || frame_no % 48 == 0 {
                            encoder.force_intra_frame();
                        }
                        let yuv = YUVBuffer::from_rgba8_source(RgbaSliceU8::new(
                            &scaled_rgba,
                            (CAMERA_TARGET_W, CAMERA_TARGET_H),
                        ));
                        if let Ok(bitstream) = encoder.encode(&yuv) {
                            let au = bitstream.to_vec();
                            if !au.is_empty() {
                                let _ = tx.try_send(au);
                            }
                        }
                        frame_no = frame_no.wrapping_add(1);
                    }
                }
            }
            let elapsed = tick_start.elapsed();
            let frame_budget = std::time::Duration::from_millis(41); // ~24 fps HD camera budget
            if elapsed < frame_budget {
                std::thread::sleep(frame_budget - elapsed);
            }
        }
        let _ = cam.stop_stream();
    });
    Ok(rx)
}

/// Spawns a real desktop screen-share `VideoSource` emitting H.264 Constrained Baseline Annex-B AUs.
/// Responds to `keyframe_requested` (set on `CallEvent::VideoKeyframeNeeded`) with an immediate IDR.
#[cfg(any(target_os = "windows", target_os = "macos"))]
pub fn spawn_screen_share_source_with_preview(
    keyframe_requested: Arc<AtomicBool>,
    stop_flag: Arc<AtomicBool>,
    preview_tx: Option<mpsc::Sender<WaEvent>>,
) -> Result<async_channel::Receiver<Vec<u8>>> {
    let monitors = xcap::Monitor::all().map_err(|e| anyhow!("screen enumerate failed: {e}"))?;
    if monitors.is_empty() {
        return Err(anyhow!("No display monitor found for screen sharing"));
    }
    let (tx, rx) = async_channel::bounded::<Vec<u8>>(3);
    std::thread::spawn(move || {
        let config = EncoderConfig::new()
            .bitrate(BitRate::from_bps(2_200_000))
            .max_frame_rate(FrameRate::from_hz(15.0))
            .usage_type(UsageType::ScreenContentRealTime)
            .rate_control_mode(RateControlMode::Bitrate)
            .sps_pps_strategy(SpsPpsStrategy::ConstantId)
            .profile(Profile::Baseline);
        let Ok(mut encoder) = Encoder::with_api_config(OpenH264API::from_source(), config) else {
            return;
        };
        let Ok(monitors) = xcap::Monitor::all() else {
            return;
        };
        let Some(monitor) = monitors
            .iter()
            .find(|m| m.is_primary().unwrap_or(false))
            .or_else(|| monitors.first())
        else {
            return;
        };

        let mut scaled_rgba = vec![0u8; SCREEN_TARGET_W * SCREEN_TARGET_H * 4];
        let mut pip_rgba = vec![0u8; (LOCAL_PIP_W * LOCAL_PIP_H * 4) as usize];
        let mut frame_no = 0u64;
        while !stop_flag.load(Ordering::Relaxed) && !tx.is_closed() {
            let tick_start = std::time::Instant::now();
            if let Ok(img) = monitor.capture_image() {
                let (sw, sh) = (img.width(), img.height());
                let raw = img.as_raw();
                if sw > 0 && sh > 0 {
                    blit_fit_bilinear_rgba(
                        raw,
                        sw as usize,
                        sh as usize,
                        &mut scaled_rgba,
                        SCREEN_TARGET_W,
                        SCREEN_TARGET_H,
                    );
                    if let Some(ref ptx) = preview_tx {
                        if frame_no % 2 == 0 {
                            blit_fit_bilinear_rgba(
                                &scaled_rgba,
                                SCREEN_TARGET_W,
                                SCREEN_TARGET_H,
                                &mut pip_rgba,
                                LOCAL_PIP_W as usize,
                                LOCAL_PIP_H as usize,
                            );
                            let _ = ptx.try_send(WaEvent::LocalCallVideoFrame {
                                width: LOCAL_PIP_W,
                                height: LOCAL_PIP_H,
                                rgba: pip_rgba.clone(),
                            });
                        }
                    }
                    if keyframe_requested.swap(false, Ordering::AcqRel) || frame_no % 45 == 0 {
                        encoder.force_intra_frame();
                    }
                    let yuv = YUVBuffer::from_rgba8_source(RgbaSliceU8::new(
                        &scaled_rgba,
                        (SCREEN_TARGET_W, SCREEN_TARGET_H),
                    ));
                    if let Ok(bitstream) = encoder.encode(&yuv) {
                        let au = bitstream.to_vec();
                        if !au.is_empty() {
                            let _ = tx.try_send(au);
                        }
                    }
                    frame_no = frame_no.wrapping_add(1);
                }
            }
            let elapsed = tick_start.elapsed();
            let frame_budget = std::time::Duration::from_millis(66); // ~15 fps HD screen-share budget
            if elapsed < frame_budget {
                std::thread::sleep(frame_budget - elapsed);
            }
        }
    });
    Ok(rx)
}

/// Pure-Rust Linux desktop screen share supporting BOTH Wayland (Arch/Omarchy/Hyprland/Sway via `grim`
/// raw PPM stdout streaming) AND X11 (Parrot/MATE/XFCE/i3 via direct `x11rb` root-window capture),
/// with zero C-header dependencies.
#[cfg(target_os = "linux")]
pub fn spawn_screen_share_source_with_preview(
    keyframe_requested: Arc<AtomicBool>,
    stop_flag: Arc<AtomicBool>,
    preview_tx: Option<mpsc::Sender<WaEvent>>,
) -> Result<async_channel::Receiver<Vec<u8>>> {
    enum LinuxBackend {
        GrimWayland,
        X11,
    }

    let is_wayland = std::env::var_os("WAYLAND_DISPLAY").is_some();
    let has_grim = is_wayland
        && std::process::Command::new("grim")
            .arg("-h")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok();

    let backend = if has_grim {
        LinuxBackend::GrimWayland
    } else if x11rb::connect(None).is_ok() {
        LinuxBackend::X11
    } else if is_wayland {
        return Err(anyhow!(
            "Wayland screen share needs `grim` installed (e.g. `sudo pacman -S grim` on Arch/Omarchy or `sudo apt install grim`)."
        ));
    } else {
        return Err(anyhow!(
            "No X11 display or Wayland `grim` backend available for screen sharing."
        ));
    };

    let (tx, rx) = async_channel::bounded::<Vec<u8>>(3);
    std::thread::spawn(move || {
        let config = EncoderConfig::new()
            .bitrate(BitRate::from_bps(2_200_000))
            .max_frame_rate(FrameRate::from_hz(15.0))
            .usage_type(UsageType::ScreenContentRealTime)
            .rate_control_mode(RateControlMode::Bitrate)
            .sps_pps_strategy(SpsPpsStrategy::ConstantId)
            .profile(Profile::Baseline);
        let Ok(mut encoder) = Encoder::with_api_config(OpenH264API::from_source(), config) else {
            return;
        };

        let mut x11_conn = match backend {
            LinuxBackend::X11 => x11rb::connect(None).ok(),
            LinuxBackend::GrimWayland => None,
        };

        let mut scaled_rgba = vec![0u8; SCREEN_TARGET_W * SCREEN_TARGET_H * 4];
        let mut pip_rgba = vec![0u8; (LOCAL_PIP_W * LOCAL_PIP_H * 4) as usize];
        let mut frame_no = 0u64;

        while !stop_flag.load(Ordering::Relaxed) && !tx.is_closed() {
            let tick_start = std::time::Instant::now();
            let captured: Option<(u32, u32, Vec<u8>)> = match backend {
                LinuxBackend::GrimWayland => capture_wayland_grim_rgba(),
                LinuxBackend::X11 => x11_conn
                    .as_mut()
                    .and_then(|(conn, screen_num)| capture_x11_rgba(conn, *screen_num)),
            };

            if let Some((sw, sh, raw_rgba)) = captured {
                if sw > 0 && sh > 0 {
                    blit_fit_bilinear_rgba(
                        &raw_rgba,
                        sw as usize,
                        sh as usize,
                        &mut scaled_rgba,
                        SCREEN_TARGET_W,
                        SCREEN_TARGET_H,
                    );
                    if let Some(ref ptx) = preview_tx {
                        if frame_no % 2 == 0 {
                            blit_fit_bilinear_rgba(
                                &scaled_rgba,
                                SCREEN_TARGET_W,
                                SCREEN_TARGET_H,
                                &mut pip_rgba,
                                LOCAL_PIP_W as usize,
                                LOCAL_PIP_H as usize,
                            );
                            let _ = ptx.try_send(WaEvent::LocalCallVideoFrame {
                                width: LOCAL_PIP_W,
                                height: LOCAL_PIP_H,
                                rgba: pip_rgba.clone(),
                            });
                        }
                    }
                    if keyframe_requested.swap(false, Ordering::AcqRel) || frame_no % 45 == 0 {
                        encoder.force_intra_frame();
                    }
                    let yuv = YUVBuffer::from_rgba8_source(RgbaSliceU8::new(
                        &scaled_rgba,
                        (SCREEN_TARGET_W, SCREEN_TARGET_H),
                    ));
                    if let Ok(bitstream) = encoder.encode(&yuv) {
                        let au = bitstream.to_vec();
                        if !au.is_empty() {
                            let _ = tx.try_send(au);
                        }
                    }
                    frame_no = frame_no.wrapping_add(1);
                }
            }

            let elapsed = tick_start.elapsed();
            let frame_budget = std::time::Duration::from_millis(66);
            if elapsed < frame_budget {
                std::thread::sleep(frame_budget - elapsed);
            }
        }
    });
    Ok(rx)
}

#[cfg(target_os = "linux")]
fn capture_wayland_grim_rgba() -> Option<(u32, u32, Vec<u8>)> {
    let output = std::process::Command::new("grim")
        .args(["-t", "ppm", "-"])
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    parse_p6_ppm_to_rgba(&output.stdout)
}

#[cfg(target_os = "linux")]
fn parse_p6_ppm_to_rgba(data: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    if !data.starts_with(b"P6") {
        return None;
    }
    let mut pos = 2usize;
    let mut nums = [0u32; 3];
    for slot in &mut nums {
        while pos < data.len() {
            if data[pos] == b'#' {
                while pos < data.len() && data[pos] != b'\n' {
                    pos += 1;
                }
            } else if data[pos].is_ascii_whitespace() {
                pos += 1;
            } else {
                break;
            }
        }
        let start = pos;
        while pos < data.len() && data[pos].is_ascii_digit() {
            pos += 1;
        }
        *slot = std::str::from_utf8(&data[start..pos]).ok()?.parse().ok()?;
    }
    if pos < data.len() && data[pos].is_ascii_whitespace() {
        pos += 1;
    }
    let (w, h, maxval) = (nums[0], nums[1], nums[2]);
    if w == 0 || h == 0 || maxval == 0 || maxval > 255 {
        return None;
    }
    let rgb = &data[pos..];
    let px_count = (w as usize).checked_mul(h as usize)?;
    if rgb.len() < px_count * 3 {
        return None;
    }
    let mut rgba = Vec::with_capacity(px_count * 4);
    for chunk in rgb[..px_count * 3].chunks_exact(3) {
        rgba.push(chunk[0]);
        rgba.push(chunk[1]);
        rgba.push(chunk[2]);
        rgba.push(255);
    }
    Some((w, h, rgba))
}

#[cfg(target_os = "linux")]
fn capture_x11_rgba<C: x11rb::connection::Connection>(
    conn: &C,
    screen_num: usize,
) -> Option<(u32, u32, Vec<u8>)> {
    use x11rb::protocol::xproto::{ConnectionExt as _, ImageFormat};
    let screen = conn.setup().roots.get(screen_num)?;
    let w = screen.width_in_pixels;
    let h = screen.height_in_pixels;
    if w == 0 || h == 0 {
        return None;
    }
    let reply = conn
        .get_image(ImageFormat::Z_PIXMAP, screen.root, 0, 0, w, h, !0)
        .ok()?
        .reply()
        .ok()?;
    let raw = reply.data;
    let px_count = (w as usize) * (h as usize);
    if raw.len() < px_count * 4 {
        return None;
    }
    let mut rgba = Vec::with_capacity(px_count * 4);
    for px in raw[..px_count * 4].chunks_exact(4) {
        // X11 ZPixmap is BGRA on little-endian hosts -> convert to RGBA.
        rgba.push(px[2]);
        rgba.push(px[1]);
        rgba.push(px[0]);
        rgba.push(255);
    }
    Some((u32::from(w), u32::from(h), rgba))
}

#[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
pub fn spawn_screen_share_source_with_preview(
    _keyframe_requested: Arc<AtomicBool>,
    _stop_flag: Arc<AtomicBool>,
    _preview_tx: Option<mpsc::Sender<WaEvent>>,
) -> Result<async_channel::Receiver<Vec<u8>>> {
    Err(anyhow!(
        "Screen capture is not supported on this target OS."
    ))
}

fn downscale_rgba(rgba: &[u8], w: u32, h: u32, max_edge: u32) -> (u32, u32, Vec<u8>) {
    if w <= max_edge && h <= max_edge {
        return (w, h, rgba.to_vec());
    }
    let scale = (max_edge as f32 / w.max(h) as f32).min(1.0);
    let nw = (((w as f32 * scale).round() as u32) & !1).max(2);
    let nh = (((h as f32 * scale).round() as u32) & !1).max(2);
    let mut out = vec![0u8; (nw * nh * 4) as usize];
    blit_box_bilinear_rgba(
        rgba,
        w as usize,
        h as usize,
        &mut out,
        nw as usize,
        nh as usize,
    );
    (nw, nh, out)
}

/// Aspect-ratio-preserving box/bilinear downscale into a fixed `dw x dh` frame with dark
/// letterboxing so desktop UI text and camera faces stay sharp and never stretch or alias.
#[cfg(any(
    target_os = "windows",
    target_os = "macos",
    target_os = "linux",
    feature = "voip-camera"
))]
fn blit_fit_bilinear_rgba(src: &[u8], sw: usize, sh: usize, dst: &mut [u8], dw: usize, dh: usize) {
    if sw == 0
        || sh == 0
        || dw == 0
        || dh == 0
        || src.len() < sw * sh * 4
        || dst.len() < dw * dh * 4
    {
        return;
    }
    if sw == dw && sh == dh {
        dst[..dw * dh * 4].copy_from_slice(&src[..sw * sh * 4]);
        return;
    }
    let scale = (dw as f64 / sw as f64).min(dh as f64 / sh as f64);
    let fit_w = ((sw as f64 * scale).round() as usize).clamp(1, dw);
    let fit_h = ((sh as f64 * scale).round() as usize).clamp(1, dh);
    let off_x = (dw - fit_w) / 2;
    let off_y = (dh - fit_h) / 2;

    if off_x > 0 || off_y > 0 {
        for px in dst[..dw * dh * 4].chunks_exact_mut(4) {
            px[0] = 12;
            px[1] = 14;
            px[2] = 16;
            px[3] = 255;
        }
    }
    blit_box_bilinear_subrect(src, sw, sh, dst, dw, off_x, off_y, fit_w, fit_h);
}

fn blit_box_bilinear_rgba(src: &[u8], sw: usize, sh: usize, dst: &mut [u8], dw: usize, dh: usize) {
    if sw == 0
        || sh == 0
        || dw == 0
        || dh == 0
        || src.len() < sw * sh * 4
        || dst.len() < dw * dh * 4
    {
        return;
    }
    blit_box_bilinear_subrect(src, sw, sh, dst, dw, 0, 0, dw, dh);
}

fn blit_box_bilinear_subrect(
    src: &[u8],
    sw: usize,
    sh: usize,
    dst: &mut [u8],
    dst_stride_w: usize,
    off_x: usize,
    off_y: usize,
    fit_w: usize,
    fit_h: usize,
) {
    let ratio_x = sw as f32 / fit_w as f32;
    let ratio_y = sh as f32 / fit_h as f32;
    if ratio_x >= 1.15 || ratio_y >= 1.15 {
        // Area/box-average downscaling: eliminates jagged text aliasing on 1080p/1440p screens.
        for dy in 0..fit_h {
            let y0 = ((dy as f32 * ratio_y).floor() as usize).min(sh - 1);
            let y1 = (((dy + 1) as f32 * ratio_y).ceil() as usize).clamp(y0 + 1, sh);
            let dst_row = (off_y + dy) * dst_stride_w;
            for dx in 0..fit_w {
                let x0 = ((dx as f32 * ratio_x).floor() as usize).min(sw - 1);
                let x1 = (((dx + 1) as f32 * ratio_x).ceil() as usize).clamp(x0 + 1, sw);
                let mut r = 0u32;
                let mut g = 0u32;
                let mut b = 0u32;
                let mut a = 0u32;
                let count = ((y1 - y0) * (x1 - x0)) as u32;
                for sy in y0..y1 {
                    let row_base = sy * sw;
                    for sx in x0..x1 {
                        let si = (row_base + sx) * 4;
                        r += u32::from(src[si]);
                        g += u32::from(src[si + 1]);
                        b += u32::from(src[si + 2]);
                        a += u32::from(src[si + 3]);
                    }
                }
                let di = (dst_row + off_x + dx) * 4;
                dst[di] = (r / count) as u8;
                dst[di + 1] = (g / count) as u8;
                dst[di + 2] = (b / count) as u8;
                dst[di + 3] = (a / count) as u8;
            }
        }
    } else {
        // Smooth bilinear interpolation for near-1:1 or upscaled frames.
        for dy in 0..fit_h {
            let fy = ((dy as f32 + 0.5) * ratio_y - 0.5).clamp(0.0, (sh - 1) as f32);
            let y0 = fy.floor() as usize;
            let y1 = (y0 + 1).min(sh - 1);
            let wy = fy - y0 as f32;
            let iwy = 1.0 - wy;
            let dst_row = (off_y + dy) * dst_stride_w;
            for dx in 0..fit_w {
                let fx = ((dx as f32 + 0.5) * ratio_x - 0.5).clamp(0.0, (sw - 1) as f32);
                let x0 = fx.floor() as usize;
                let x1 = (x0 + 1).min(sw - 1);
                let wx = fx - x0 as f32;
                let iwx = 1.0 - wx;
                let p00 = (y0 * sw + x0) * 4;
                let p10 = (y0 * sw + x1) * 4;
                let p01 = (y1 * sw + x0) * 4;
                let p11 = (y1 * sw + x1) * 4;
                let di = (dst_row + off_x + dx) * 4;
                for c in 0..4 {
                    let top = src[p00 + c] as f32 * iwx + src[p10 + c] as f32 * wx;
                    let bot = src[p01 + c] as f32 * iwx + src[p11 + c] as f32 * wx;
                    dst[di + c] = (top * iwy + bot * wy).round().clamp(0.0, 255.0) as u8;
                }
            }
        }
    }
}
