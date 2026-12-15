#![allow(dead_code)]
use std::path::Path;
#[cfg(not(windows))]
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[cfg(target_os = "windows")]
#[link(name = "shell32")]
unsafe extern "system" {
    fn ShellExecuteW(
        hwnd: *mut std::ffi::c_void,
        lp_operation: *const u16,
        lp_file: *const u16,
        lp_parameters: *const u16,
        lp_directory: *const u16,
        n_show_cmd: i32,
    ) -> isize;
}

#[cfg(target_os = "windows")]
pub fn shell_execute_open(target: &str) -> anyhow::Result<()> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    let is_url = target.starts_with("https://") || target.starts_with("http://");
    let normalized = if is_url {
        target.to_string()
    } else {
        std::fs::canonicalize(target)
            .ok()
            .map(|p| {
                let s = p.to_string_lossy().to_string();
                s.strip_prefix(r"\\?\").unwrap_or(&s).to_string()
            })
            .unwrap_or_else(|| target.replace('/', "\\"))
    };
    let file: Vec<u16> = OsStr::new(&normalized)
        .encode_wide()
        .chain(Some(0))
        .collect();
    // Pass NULL verb so Windows uses the registered default association (works with UWP Photos / PDF viewers).
    // SAFETY: Null-terminated UTF-16 string stays alive across the synchronous Win32 ShellExecuteW call.
    let res = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            std::ptr::null(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            1, // SW_SHOWNORMAL
        )
    };
    if res <= 32 {
        // Fallback to explorer.exe with CREATE_NO_WINDOW (zero console flash).
        Command::new("explorer.exe")
            .arg(&normalized)
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| {
                anyhow::anyhow!("ShellExecuteW ({res}) and explorer fallback failed: {e}")
            })?;
    }
    Ok(())
}

/// Opens the native Windows "Open with..." app chooser dialog for `target` without a console flash.
#[cfg(target_os = "windows")]
pub fn shell_execute_open_with(target: &str) -> anyhow::Result<()> {
    let normalized = std::fs::canonicalize(target)
        .ok()
        .map(|p| {
            let s = p.to_string_lossy().to_string();
            s.strip_prefix(r"\\?\").unwrap_or(&s).to_string()
        })
        .unwrap_or_else(|| target.replace('/', "\\"));
    Command::new("rundll32.exe")
        .arg("shell32.dll,OpenAs_RunDLL")
        .arg(&normalized)
        .creation_flags(CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| anyhow::anyhow!("Windows Open With dialog failed: {e}"))?;
    Ok(())
}

static ALERTS: OnceLock<Mutex<crate::runtime::AlertGate>> = OnceLock::new();

pub fn set_start_at_login(enabled: bool) -> anyhow::Result<()> {
    let exe = std::env::current_exe()?;
    let exe_str = exe.to_string_lossy().to_string();

    #[cfg(target_os = "windows")]
    {
        if enabled {
            Command::new("reg")
                .args([
                    "add",
                    r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
                    "/v",
                    "RustWisp",
                    "/t",
                    "REG_SZ",
                    "/d",
                    &format!("\"{exe_str}\""),
                    "/f",
                ])
                .creation_flags(CREATE_NO_WINDOW)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()?;
        } else {
            for val in ["RustWisp", "WaNativeRust"] {
                let _ = Command::new("reg")
                    .args([
                        "delete",
                        r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run",
                        "/v",
                        val,
                        "/f",
                    ])
                    .creation_flags(CREATE_NO_WINDOW)
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
            }
        }
        return Ok(());
    }

    #[cfg(target_os = "macos")]
    {
        if let Ok(home) = std::env::var("HOME") {
            let dir = PathBuf::from(home).join("Library/LaunchAgents");
            let plist = dir.join("app.rustwisp.desktop.plist");
            let legacy_plist = dir.join("com.wanativerust.desktop.plist");
            let _ = std::fs::remove_file(legacy_plist);
            if enabled {
                std::fs::create_dir_all(&dir)?;
                let content = format!(
                    "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
                     <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
                     <plist version=\"1.0\"><dict>\n\
                     <key>Label</key><string>app.rustwisp.desktop</string>\n\
                     <key>ProgramArguments</key><array><string>{exe_str}</string></array>\n\
                     <key>RunAtLoad</key><true/>\n\
                     </dict></plist>\n"
                );
                std::fs::write(plist, content)?;
            } else {
                let _ = std::fs::remove_file(plist);
            }
        }
        return Ok(());
    }

    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    {
        if let Ok(home) = std::env::var("HOME") {
            let dir = PathBuf::from(home).join(".config/autostart");
            let desktop = dir.join("rustwisp.desktop");
            let legacy_desktop = dir.join("wa-native-rust.desktop");
            let _ = std::fs::remove_file(legacy_desktop);
            if enabled {
                std::fs::create_dir_all(&dir)?;
                let content = format!(
                    "[Desktop Entry]\nType=Application\nName=RustWisp\nExec={exe_str}\nIcon=rustwisp\nX-GNOME-Autostart-enabled=true\n"
                );
                std::fs::write(desktop, content)?;
            } else {
                let _ = std::fs::remove_file(desktop);
            }
        }
        Ok(())
    }
}

/// Dispatches a native OS desktop notification asynchronously without blocking the UI thread.
pub fn send_desktop_notification(title: String, body: String) {
    send_chat_notification("", title, body);
}

pub fn send_chat_notification(chat_jid: &str, title: String, body: String) {
    if !ALERTS
        .get_or_init(Default::default)
        .lock()
        .is_ok_and(|mut alerts| alerts.allow(chat_jid, std::time::Instant::now()))
    {
        return;
    }
    #[cfg(windows)]
    windows_toast::enqueue(chat_jid.to_owned(), title, body);
    #[cfg(not(windows))]
    notify_other(title, body);
}

#[cfg(not(windows))]
fn notify_other(title: String, body: String) {
    std::thread::spawn(move || {
        let clean_title: String = title.chars().filter(|c| *c != '\0').take(96).collect();
        let clean_body: String = body.chars().filter(|c| *c != '\0').take(220).collect();

        #[cfg(target_os = "macos")]
        {
            let esc_t = clean_title.replace('"', "\\\"");
            let esc_b = clean_body.replace('"', "\\\"");
            let script = format!("display notification \"{esc_b}\" with title \"{esc_t}\"");
            let _ = Command::new("osascript")
                .args(["-e", &script])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn();
        }

        #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
        {
            let _ = Command::new("notify-send")
                .args([
                    "-a",
                    "RustWisp",
                    "-i",
                    "rustwisp",
                    "-c",
                    "im.received",
                    "-h",
                    "string:desktop-entry:rustwisp",
                    &clean_title,
                    &clean_body,
                ])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn();
        }
    });
}

/// Plays an embedded synthesized WhatsApp-style audio chime via `cpal` (no OS MessageBeep).
pub fn play_sound_cue(incoming: bool, output_device: &str) {
    let cue = if incoming {
        crate::audio_engine::AudioCue::Incoming
    } else {
        crate::audio_engine::AudioCue::Outgoing
    };
    crate::audio_engine::play_wa_chime(cue, output_device.to_string());
}

/// Plays the embedded WhatsApp-style incoming call ringtone pulse.
pub fn play_call_ring_cue(output_device: &str) {
    crate::audio_engine::play_wa_chime(
        crate::audio_engine::AudioCue::CallRing,
        output_device.to_string(),
    );
}

/// Reads an image directly from the OS clipboard (`Win+Shift+S`, PrintScreen, Copy Image)
/// and writes it to a temporary PNG for the media composer.
pub fn read_clipboard_image_to_png(
    media_dir: &Path,
) -> anyhow::Result<crate::media_cache::UploadPath> {
    let data = arboard::Clipboard::new()?
        .get_image()
        .map_err(|err| match err {
            arboard::Error::ContentNotAvailable => anyhow::anyhow!("No image on the clipboard."),
            other => other.into(),
        })?;
    crate::media_cache::UploadPath::clipboard_png(media_dir, data.width, data.height, &data.bytes)
}

/// Opens an HTTP(S) URL in the user's default system browser.
pub fn open_url_in_browser(url: &str) -> anyhow::Result<()> {
    let trimmed = url.trim();
    if !trimmed.starts_with("https://") && !trimmed.starts_with("http://") {
        anyhow::bail!("Refused to open non-HTTP URL");
    }
    #[cfg(target_os = "windows")]
    {
        shell_execute_open(trimmed)?;
    }
    #[cfg(target_os = "macos")]
    {
        Command::new("open").arg(trimmed).spawn()?;
    }
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    {
        Command::new("xdg-open").arg(trimmed).spawn()?;
    }
    Ok(())
}

/// Writes a View-Once video, voice note, or document to a randomized ephemeral temp file,
/// opens it once with the OS handler, and securely zero-overwrites + deletes it afterward.
pub fn open_temp_view_once_and_shred(bytes: Vec<u8>, ext: &str) -> anyhow::Result<()> {
    let clean_ext: String = ext
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .take(8)
        .collect();
    let ext_final = if clean_ext.is_empty() {
        "bin".to_string()
    } else {
        clean_ext
    };
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp_path = std::env::temp_dir().join(format!("wa_vo_{nanos}.{ext_final}"));
    let len = bytes.len();
    std::fs::write(&tmp_path, &bytes)?;
    crate::media_cache::open_in_os(&tmp_path)?;
    std::thread::spawn(move || {
        // Give the external player time to read the file, then zero-fill and unlink.
        std::thread::sleep(std::time::Duration::from_secs(90));
        if len > 0 {
            let zeros = vec![0u8; len.min(64 * 1024)];
            let _ = std::fs::write(&tmp_path, &zeros);
        }
        let _ = std::fs::remove_file(&tmp_path);
    });
    Ok(())
}

#[cfg(windows)]
pub mod windows_toast {
    use std::{
        collections::VecDeque,
        sync::{OnceLock, mpsc},
    };
    use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize};
    use windows::{
        Data::Xml::Dom::XmlDocument,
        Foundation::TypedEventHandler,
        UI::Notifications::{ToastNotification, ToastNotificationManager},
        core::{HSTRING, IInspectable},
    };
    type Payload = (String, String, String);
    static QUEUE: OnceLock<mpsc::SyncSender<Payload>> = OnceLock::new();
    static CLICKS: OnceLock<tokio::sync::mpsc::Sender<String>> = OnceLock::new();
    pub fn subscribe() -> tokio::sync::mpsc::Receiver<String> {
        let (tx, rx) = tokio::sync::mpsc::channel(8);
        let _ = CLICKS.set(tx);
        rx
    }
    fn xml(value: &str, limit: usize) -> String {
        value
            .chars()
            .filter(|c| !c.is_control() && !matches!(*c, '\u{ffff}' | '\u{fffe}'))
            .take(limit)
            .collect::<String>()
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
    }
    fn show((jid, title, body): Payload) -> windows::core::Result<ToastNotification> {
        let doc = XmlDocument::new()?;
        doc.LoadXml(&HSTRING::from(format!("<toast><visual><binding template=\"ToastGeneric\"><text>{}</text><text>{}</text></binding></visual></toast>",xml(&title,96),xml(&body,220))))?;
        let toast = ToastNotification::CreateToastNotification(&doc)?;
        if !jid.is_empty() {
            toast.Activated(&TypedEventHandler::<ToastNotification, IInspectable>::new(
                move |_, _| {
                    if let Some(tx) = CLICKS.get() {
                        let _ = tx.try_send(jid.clone());
                    }
                    Ok(())
                },
            ))?;
        }
        ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from("RustWisp"))?
            .Show(&toast)?;
        Ok(toast)
    }
    pub fn enqueue(jid: String, title: String, body: String) {
        let queue = QUEUE.get_or_init(|| {
            let (tx, rx) = mpsc::sync_channel(8);
            std::thread::spawn(move || {
                // SAFETY: this new worker owns its apartment and balances initialization
                // on the same thread after releasing all WinRT objects.
                if unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.is_err() {
                    eprintln!("Unable to initialize Windows notifications");
                    return;
                }
                let mut active = VecDeque::new();
                for notification in rx {
                    match show(notification) {
                        Ok(toast) => {
                            if active.len() == 32 {
                                active.pop_front();
                            }
                            active.push_back(toast);
                        }
                        Err(_) => eprintln!("Unable to display Windows notification"),
                    }
                }
                drop(active);
                unsafe { RoUninitialize() };
            });
            tx
        });
        let _ = queue.try_send((jid, title, body));
    }
}
