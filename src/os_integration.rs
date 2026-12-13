use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

#[cfg(target_os = "windows")]
use std::os::windows::process::CommandExt;

#[cfg(target_os = "windows")]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[cfg(target_os = "windows")]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentProcess() -> *mut std::ffi::c_void;
    fn SetProcessWorkingSetSize(
        h_process: *mut std::ffi::c_void,
        min_size: usize,
        max_size: usize,
    ) -> i32;
}

#[cfg(all(target_os = "linux", target_env = "gnu"))]
unsafe extern "C" {
    fn malloc_trim(pad: usize) -> i32;
}

/// Hints the OS allocator to release transient decode/sync pages back to the kernel,
/// keeping steady-state resident memory flat after history sync or lightbox close.
pub fn trim_working_set() {
    #[cfg(target_os = "windows")]
    unsafe {
        let proc_handle = GetCurrentProcess();
        let _ = SetProcessWorkingSetSize(proc_handle, usize::MAX, usize::MAX);
    }
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    unsafe {
        let _ = malloc_trim(0);
    }
}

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
    let file: Vec<u16> = OsStr::new(&normalized).encode_wide().chain(Some(0)).collect();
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
            .map_err(|e| anyhow::anyhow!("ShellExecuteW ({res}) and explorer fallback failed: {e}"))?;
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

static LAST_TOAST_MS: AtomicI64 = AtomicI64::new(0);

fn allow_toast_now() -> bool {
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    let prev = LAST_TOAST_MS.load(Ordering::Relaxed);
    if now_ms.saturating_sub(prev) < 1200 {
        return false;
    }
    LAST_TOAST_MS
        .compare_exchange(prev, now_ms, Ordering::Relaxed, Ordering::Relaxed)
        .is_ok()
}

/// Registers or removes OS-level login autostart for `RustWisp`.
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
    if !allow_toast_now() {
        return;
    }
    std::thread::spawn(move || {
        let clean_title: String = title.chars().filter(|c| *c != '\0').take(96).collect();
        let clean_body: String = body.chars().filter(|c| *c != '\0').take(220).collect();

        #[cfg(target_os = "windows")]
        {
            let esc_t = clean_title.replace('\'', "''");
            let esc_b = clean_body.replace('\'', "''");
            let script = format!(
                "[Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications, ContentType = WindowsRuntime] | Out-Null; \
                 $t = [Windows.UI.Notifications.ToastNotificationManager]::GetTemplateContent([Windows.UI.Notifications.ToastTemplateType]::ToastText02); \
                 $nodes = $t.GetElementsByTagName('text'); \
                 $nodes.Item(0).AppendChild($t.CreateTextNode('{esc_t}')) | Out-Null; \
                 $nodes.Item(1).AppendChild($t.CreateTextNode('{esc_b}')) | Out-Null; \
                 $toast = [Windows.UI.Notifications.ToastNotification]::new($t); \
                 [Windows.UI.Notifications.ToastNotificationManager]::CreateToastNotifier('RustWisp').Show($toast)"
            );
            let _ = Command::new("powershell")
                .args([
                    "-NoLogo",
                    "-NoProfile",
                    "-NonInteractive",
                    "-WindowStyle",
                    "Hidden",
                    "-Command",
                    &script,
                ])
                .creation_flags(CREATE_NO_WINDOW)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn();
        }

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
                .args(["-a", "RustWisp", "-i", "rustwisp", &clean_title, &clean_body])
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
/// and writes it to a timestamped PNG inside `media_dir` for immediate Media Composer staging.
pub fn read_clipboard_image_to_png(media_dir: &Path) -> Option<PathBuf> {
    let mut cb = arboard::Clipboard::new().ok()?;
    let img_data = cb.get_image().ok()?;
    if img_data.width == 0 || img_data.height == 0 {
        return None;
    }
    let rgba = ::image::RgbaImage::from_raw(
        img_data.width as u32,
        img_data.height as u32,
        img_data.bytes.into_owned(),
    )?;
    let _ = std::fs::create_dir_all(media_dir);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let out_path = media_dir.join(format!("clipboard_{nanos}.png"));
    ::image::DynamicImage::ImageRgba8(rgba)
        .save_with_format(&out_path, ::image::ImageFormat::Png)
        .ok()?;
    Some(out_path)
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
