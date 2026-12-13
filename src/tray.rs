//! Native OS System Tray integration:
//! - Windows & macOS: `tray-icon 0.21`
//! - Linux (Wayland/Hyprland/Omarchy Waybar, KDE, GNOME, Parrot MATE/XFCE): pure-Rust D-Bus
//!   StatusNotifierItem + Ayatana AppIndicator via `ksni 0.3` (zero GTK3 / C-header deps).
//! Dynamically paints an unread notification badge directly onto the 32x32 RGBA tray icon and
//! delivers clicks/menu actions over an unbounded tokio channel (0% idle CPU, zero polling).

use std::sync::{Arc, OnceLock};
use tokio::sync::{mpsc, Mutex};

#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
const TRAY_ICON_PNG: &[u8] = include_bytes!("../assets/rustwisp_tray_32.png");

#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
static BASE_TRAY_RGBA: OnceLock<Vec<u8>> = OnceLock::new();

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(not(any(target_os = "windows", target_os = "macos", target_os = "linux")), allow(dead_code))]
pub enum TrayAction {
    ShowWindow,
    ToggleMuteNotifications,
    QuitApp,
}

#[cfg(target_os = "linux")]
struct LinuxWaTray {
    unread: i64,
    tx: mpsc::UnboundedSender<TrayAction>,
}

#[cfg(target_os = "linux")]
impl ksni::Tray for LinuxWaTray {
    fn id(&self) -> String {
        "rustwisp".to_string()
    }

    fn title(&self) -> String {
        if self.unread > 0 {
            format!("RustWisp · {} unread", self.unread)
        } else {
            "RustWisp".to_string()
        }
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        vec![ksni::Icon {
            width: 32,
            height: 32,
            data: rgba_to_argb32(&render_tray_rgba(self.unread)),
        }]
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        let _ = self.tx.send(TrayAction::ShowWindow);
    }

    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use ksni::menu::*;
        vec![
            StandardItem {
                label: "Open RustWisp".to_string(),
                activate: Box::new(|this: &mut Self| {
                    let _ = this.tx.send(TrayAction::ShowWindow);
                }),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "Toggle desktop alerts".to_string(),
                activate: Box::new(|this: &mut Self| {
                    let _ = this.tx.send(TrayAction::ToggleMuteNotifications);
                }),
                ..Default::default()
            }
            .into(),
            MenuItem::Separator,
            StandardItem {
                label: "Quit RustWisp".to_string(),
                activate: Box::new(|this: &mut Self| {
                    let _ = this.tx.send(TrayAction::QuitApp);
                }),
                ..Default::default()
            }
            .into(),
        ]
    }
}

pub struct SystemTrayHandle {
    #[cfg(any(target_os = "windows", target_os = "macos"))]
    tray: Option<tray_icon::TrayIcon>,
    #[cfg(target_os = "linux")]
    linux_tray: Option<ksni::blocking::Handle<LinuxWaTray>>,
    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    last_badge: i64,
    pub rx: Arc<Mutex<mpsc::UnboundedReceiver<TrayAction>>>,
}

impl SystemTrayHandle {
    pub fn new() -> Self {
        let (_tx, rx) = mpsc::unbounded_channel::<TrayAction>();
        #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
        let tx = _tx;

        #[cfg(any(target_os = "windows", target_os = "macos"))]
        let tray = {
            use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
            use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};

            let menu = Menu::new();
            let item_open = MenuItem::with_id("open", "Open RustWisp", true, None);
            let item_mute = MenuItem::with_id("mute", "Toggle desktop alerts", true, None);
            let item_sep = PredefinedMenuItem::separator();
            let item_quit = MenuItem::with_id("quit", "Quit RustWisp", true, None);
            let _ = menu.append_items(&[&item_open, &item_mute, &item_sep, &item_quit]);

            let tx_menu = tx.clone();
            MenuEvent::set_event_handler(Some(move |ev: MenuEvent| {
                match ev.id.as_ref() {
                    "open" => {
                        let _ = tx_menu.send(TrayAction::ShowWindow);
                    }
                    "mute" => {
                        let _ = tx_menu.send(TrayAction::ToggleMuteNotifications);
                    }
                    "quit" => {
                        let _ = tx_menu.send(TrayAction::QuitApp);
                    }
                    _ => {}
                }
            }));

            let tx_click = tx.clone();
            TrayIconEvent::set_event_handler(Some(move |ev: TrayIconEvent| match ev {
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                }
                | TrayIconEvent::DoubleClick {
                    button: MouseButton::Left,
                    ..
                } => {
                    let _ = tx_click.send(TrayAction::ShowWindow);
                }
                _ => {}
            }));

            let rgba = render_tray_rgba(0);
            Icon::from_rgba(rgba, 32, 32).ok().and_then(|icon| {
                TrayIconBuilder::new()
                    .with_icon(icon)
                    .with_tooltip("RustWisp")
                    .with_menu(Box::new(menu))
                    .build()
                    .ok()
            })
        };

        #[cfg(target_os = "linux")]
        let linux_tray = {
            use ksni::blocking::TrayMethods;
            LinuxWaTray { unread: 0, tx }.spawn().ok()
        };

        Self {
            #[cfg(any(target_os = "windows", target_os = "macos"))]
            tray,
            #[cfg(target_os = "linux")]
            linux_tray,
            #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
            last_badge: 0,
            rx: Arc::new(Mutex::new(rx)),
        }
    }

    pub fn update_unread(&mut self, unread: i64) {
        #[cfg(any(target_os = "windows", target_os = "macos"))]
        {
            let clamped = unread.max(0);
            if clamped == self.last_badge {
                return;
            }
            self.last_badge = clamped;
            if let Some(ref tray) = self.tray {
                let tip = if clamped > 0 {
                    format!("RustWisp · {clamped} unread")
                } else {
                    "RustWisp".to_string()
                };
                let _ = tray.set_tooltip(Some(tip));
                let rgba = render_tray_rgba(clamped);
                if let Ok(icon) = tray_icon::Icon::from_rgba(rgba, 32, 32) {
                    let _ = tray.set_icon(Some(icon));
                }
            }
        }
        #[cfg(target_os = "linux")]
        {
            let clamped = unread.max(0);
            if clamped == self.last_badge {
                return;
            }
            self.last_badge = clamped;
            if let Some(ref handle) = self.linux_tray {
                handle.update(move |t| {
                    t.unread = clamped;
                });
            }
        }
        #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
        {
            let _ = unread;
        }
    }
}

/// Renders the embedded 32x32 RustWisp Logo 03 RGBA icon with an optional top-right red unread dot.
#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
fn render_tray_rgba(unread: i64) -> Vec<u8> {
    let base = BASE_TRAY_RGBA.get_or_init(|| {
        if let Ok(img) = ::image::load_from_memory(TRAY_ICON_PNG) {
            let resized = if img.width() == 32 && img.height() == 32 {
                img.to_rgba8()
            } else {
                img.resize_exact(32, 32, ::image::imageops::FilterType::Lanczos3)
                    .to_rgba8()
            };
            return resized.into_raw();
        }
        vec![0u8; 32 * 32 * 4]
    });
    let mut rgba = base.clone();
    if unread > 0 {
        for y in 0..32i32 {
            for x in 0..32i32 {
                let bx = x as f32 - 24.5;
                let by = y as f32 - 7.5;
                let bdist = (bx * bx + by * by).sqrt();
                if bdist <= 6.8 {
                    let idx = ((y * 32 + x) * 4) as usize;
                    if bdist <= 5.4 {
                        rgba[idx] = 0xEF;
                        rgba[idx + 1] = 0x3B;
                        rgba[idx + 2] = 0x4E;
                        rgba[idx + 3] = 0xFF;
                    } else {
                        rgba[idx] = 0xFF;
                        rgba[idx + 1] = 0xFF;
                        rgba[idx + 2] = 0xFF;
                        rgba[idx + 3] = 0xFF;
                    }
                }
            }
        }
    }
    rgba
}

#[cfg(target_os = "linux")]
fn rgba_to_argb32(rgba: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(rgba.len());
    for px in rgba.chunks_exact(4) {
        out.push(px[3]);
        out.push(px[0]);
        out.push(px[1]);
        out.push(px[2]);
    }
    out
}
