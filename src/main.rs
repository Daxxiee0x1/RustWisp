#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod accounts;
mod anim_media;
mod audio_engine;
#[cfg(test)]
mod benchmarks;
mod chat_settings;
mod emoji_sprites;
mod file_preview;
mod formatting;
mod gpui_image;
mod image_editor;
mod media_cache;
mod memory;
mod message_text;
mod os_integration;
mod preview_layout;
mod profile;
mod runtime;
mod status;
mod sticker;
mod store;
mod tray;
mod types;
mod ui;
mod video_engine;
mod voip_audio;
mod voip_video;
mod wa_bridge;

use gpui::{
    App, Application, Bounds, TitlebarOptions, WindowBounds, WindowOptions, prelude::*, px, size,
};
use std::path::PathBuf;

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
        let _ = std::fs::create_dir_all(&dir);
        return dir;
    }

    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    if let Ok(home) = std::env::var("HOME") {
        let home_path = PathBuf::from(home);
        let dir = home_path.join(".local/share/rustwisp");
        let _ = std::fs::create_dir_all(&dir);
        return dir;
    }

    PathBuf::from(".")
}

struct Loading(&'static str);

impl Render for Loading {
    fn render(&mut self, _: &mut gpui::Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        gpui::div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(gpui::rgb(0x161717))
            .text_color(gpui::rgb(0xf0f2f5))
            .child(self.0)
    }
}

fn main() -> anyhow::Result<()> {
    let startup = profile::Timer::new("startup_to_root");
    Application::new()
        .with_assets(ui::assets::RustWispAssets)
        .run(move |cx: &mut App| {
            ui::text_input::bind_text_input_keys(cx);
            ui::app::bind_app_keys(cx);

            let bounds = Bounds::centered(None, size(px(1360.0), px(860.0)), cx);
            let _ = cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: Some(TitlebarOptions {
                        title: Some("RustWisp - Native Rust Desktop Messenger".into()),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                move |window, cx| {
                    let loading = cx.new(|_| Loading("Opening RustWisp…"));
                    let view = loading.clone();
                    window.spawn(cx, async move |cx| {
                        let data = cx.background_executor().spawn(async { ui::app::Startup::load(app_data_dir()) }).await;
                        let _ = cx.update(move |window, cx| {
                            match data {
                                Ok(data) => {
                                    window.replace_root(cx, |window, cx| ui::app::WaGpuiApp::new(data, window, cx));
                                    drop(startup);
                                }
                                Err(_) => view.update(cx, |view,cx| {
                                    view.0 = "Could not open local storage. Check permissions and free disk space, then restart.";
                                    cx.notify();
                                }),
                            }
                        });
                    }).detach();
                    loading
                },
            ).expect("Could not open RustWisp window");
            cx.activate(true);
        });

    Ok(())
}
