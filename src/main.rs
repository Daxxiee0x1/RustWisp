#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod accounts;
mod anim_media;
mod audio_engine;
mod emoji_sprites;
mod file_preview;
mod formatting;
mod image_editor;
mod media_cache;
mod os_integration;
mod store;
mod tray;
mod types;
mod ui;
mod video_engine;
mod voip_audio;
mod voip_video;
mod wa_bridge;

use anyhow::Context;
use std::path::PathBuf;

const APP_ICON_PNG: &[u8] = include_bytes!("../assets/rustwisp.png");

fn load_app_icon() -> Option<iced::window::Icon> {
    let decoded = ::image::load_from_memory(APP_ICON_PNG).ok()?.to_rgba8();
    let (w, h) = decoded.dimensions();
    iced::window::icon::from_rgba(decoded.into_raw(), w, h).ok()
}

fn app_data_dir() -> PathBuf {
    #[cfg(target_os = "windows")]
    if let Ok(appdata) = std::env::var("APPDATA") {
        let base = PathBuf::from(appdata);
        let dir = base.join("RustWisp");
        let legacy = base.join("wa-native-rust");
        if !dir.exists() && legacy.exists() {
            let _ = std::fs::rename(&legacy, &dir);
        }
        let _ = std::fs::create_dir_all(&dir);
        return dir;
    }

    #[cfg(target_os = "macos")]
    if let Ok(home) = std::env::var("HOME") {
        let home_path = PathBuf::from(home);
        let dir = home_path.join("Library/Application Support/RustWisp");
        let legacy = home_path.join(".local/share/wa-native-rust");
        if !dir.exists() && legacy.exists() {
            if let Some(parent) = dir.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = std::fs::rename(&legacy, &dir);
        }
        let _ = std::fs::create_dir_all(&dir);
        return dir;
    }

    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    if let Ok(home) = std::env::var("HOME") {
        let home_path = PathBuf::from(home);
        let dir = home_path.join(".local/share/rustwisp");
        let legacy = home_path.join(".local/share/wa-native-rust");
        if !dir.exists() && legacy.exists() {
            let _ = std::fs::rename(&legacy, &dir);
        }
        let _ = std::fs::create_dir_all(&dir);
        return dir;
    }

    PathBuf::from(".")
}

fn main() -> anyhow::Result<()> {
    // Prefer integrated low-power GPU adapter unless user explicitly overrides it,
    // avoiding discrete-GPU spin-up (+100 MB VRAM/RAM and 5-15W idle draw).
    if std::env::var_os("WGPU_POWER_PREF").is_none() {
        // SAFETY: Called once at process start before any background threads are spawned.
        unsafe {
            std::env::set_var("WGPU_POWER_PREF", "low");
        }
    }
    // On Windows, jump straight to native DX12 unless overridden - skips Vulkan ICD & OpenGL
    // driver probing which otherwise adds 400-1200ms to cold startup before the first frame.
    #[cfg(target_os = "windows")]
    if std::env::var_os("WGPU_BACKEND").is_none() {
        // SAFETY: Called once at process start before any background threads are spawned.
        unsafe {
            std::env::set_var("WGPU_BACKEND", "dx12");
        }
    }

    let root_data_dir = app_data_dir();
    let registry = accounts::AccountRegistry::load_or_init(&root_data_dir);
    let active_paths = registry.paths_for(&root_data_dir, &registry.active_id);

    let db = store::sqlite::LocalStore::open(&active_paths.messages_db)
        .context("failed to initialize local SQLite WAL store")?;
    let initial_settings = db.load_settings();
    let initial_poll_secrets = db.load_poll_secrets();
    let wa_handle = wa_bridge::spawn_whatsapp_worker(
        active_paths.session_db.clone(),
        active_paths.media_dir.clone(),
        initial_settings.auto_download_config(),
        initial_poll_secrets,
        initial_settings.link_platform_mode,
    );

    #[cfg_attr(not(target_os = "linux"), allow(unused_mut))]
    let mut win_settings = iced::window::Settings {
        size: iced::Size::new(1340.0, 840.0),
        icon: load_app_icon(),
        exit_on_close_request: false,
        ..Default::default()
    };
    #[cfg(target_os = "linux")]
    {
        win_settings.platform_specific.application_id = "rustwisp".to_string();
    }

    iced::application(
        "RustWisp",
        ui::app::WaDesktopApp::update,
        ui::app::WaDesktopApp::view,
    )
    .subscription(ui::app::WaDesktopApp::subscription)
    .theme(ui::app::WaDesktopApp::theme)
    .window(win_settings)
    .run_with(move || {
        ui::app::WaDesktopApp::new(db, wa_handle, root_data_dir, registry, active_paths)
    })
    .context("iced native desktop runtime exited with error")?;

    Ok(())
}
