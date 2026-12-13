<p align="center">
  <img src="assets/rustwisp.png" alt="RustWisp Logo" width="128" height="128" />
</p>

<h1 align="center">RustWisp</h1>

<p align="center">
  <strong>A pure-Rust native desktop client for WhatsApp.</strong><br/>
  Zero Chromium. Zero Electron. Zero Edge WebView2. Zero telemetry.
</p>

<p align="center">
  <img alt="License: MIT" src="https://img.shields.io/badge/License-MIT-21C063?style=flat-square" />
  <img alt="Language: Rust" src="https://img.shields.io/badge/Rust-2024%20Edition-161717?style=flat-square&logo=rust" />
  <img alt="Platforms: Windows | Linux | macOS" src="https://img.shields.io/badge/OS-Windows%20%7C%20Linux%20%7C%20macOS-1DAA61?style=flat-square" />
  <img alt="Zero Telemetry" src="https://img.shields.io/badge/Telemetry-Zero-21C063?style=flat-square" />
</p>

---

## Why RustWisp?

Official desktop wrappers and browser tabs for `web.whatsapp.com` routinely consume **400 MB to 1.2 GB of RAM** while idle. **RustWisp** rebuilds the WhatsApp Personal & Business desktop client on native GPU rendering (`iced` + `wgpu`) and the pure-Rust multi-device protocol stack ([`oxidezap/whatsapp-rust`](https://github.com/oxidezap/whatsapp-rust)).

- **Ultra-Low Footprint**: Bounded SQLite WAL cache (`2 MiB`), LRU texture caps, integrated low-power GPU preference, and zero idle polling loops.
- **Strictly Zero Telemetry**: No analytics, no crash reporters, no OpenTelemetry/WAM metrics. Optional GIF search stays disabled unless you explicitly enter your own API key.
- **Full Native Media & VoIP**: Pure-Rust Ogg/Opus voice recording & playback, 1080p Lightbox H.264 MP4 playback (`openh264`), E2EE 1:1 & group voice/720p HD video calls with acoustic echo suppression + AGC, and 720p screen sharing without `ffmpeg`.

---

## Features

| Area | Capabilities |
|---|---|
| **Messaging** | E2EE 1:1 & group chats, Markdown formatting, replies, edits, revoke, reactions, stars, message pinning, disappearing timers, polls & quizzes (with live vote decryption), events, threaded comments, server-scheduled messages, `@mentions`, `:shortcode` autocomplete, view-once media, PTV video notes, static location, contact cards, OpenGraph link previews, offline local voice transcription (`whisper-cli`), full `.txt` chat export. |
| **Media & Lightbox** | Drag-and-drop multi-file staging carousel with reorder & per-item captions, **HD / SD toggle**, clipboard screenshot paste (`Ctrl+V`) with crop/redact/draw/arrow/rotate + **Sticker Maker** (background cutout, circle mask, text stamp), **native 1080p bilinear video lightbox** (`50%-400%` photo zoom) with bottom media filmstrip, inline PDF/DOCX/XLSX/ZIP/code viewer, batch expired-media reupload. |
| **Calls (Pure-Rust VoIP)** | 1:1 & group E2EE voice & **720p HD webcam/screen-share** calls (`voip-mlow` + `voip-relay-native`), explicit camera-unavailable receive-only alert (no accidental desktop broadcast), call links, multi-participant gallery grid, PiP self-view, raise hand, reactions, waiting-room admit/deny, adaptive noise gate + AES + AGC. |
| **Ecosystem** | Status (Stories) text/photo/video/voice publisher, segmented status rings, likes & viewers tracking, Channels (Newsletters) with directory/insights/polls/add-ons/admin mute, Communities & linked subgroup stats/removal, Multi-Account Switcher (isolated Personal + Business sessions). |
| **WhatsApp Business** | Labels (chat & message), Quick Replies (`/shortcut`), Away & Greeting auto-reply rules, Mon-Sun Business Hours schedule editor, Business Profile & cover photo editor, Contact Notes, Catalog Manager (create/delete/browse/collections), Shopping Cart + Orders, Compliance lookup, Business AI auto-reply control. |
| **Desktop UX & Privacy** | Standalone hover-to-reveal **Privacy Blur** (`Ctrl+Shift+B`), App Lock passcode, self-only read receipts when read receipts are off, native System Tray with unread badge & minimize-to-tray, WCAG AA verified Charcoal Dark / Classic Teal / Light themes, custom wallpapers & chat themes. |

---

## Downloads

Prebuilt binaries are published automatically on the **[Releases](../../releases)** page for every version tag (`v*`):

| Platform | Artifact | Notes |
|---|---|---|
| **Windows 10 / 11 (x64)** | `rustwisp-windows-x64.exe` | **Direct runnable app**: download and double-click (zero unzip, zero runtime deps) |
| **Windows 10 / 11 (x64)** | `rustwisp-windows-x64-setup.exe` | **Windows Setup Installer** (Start Menu, Desktop shortcut, Uninstaller) |
| **Linux (x64)** | `RustWisp-linux-x64.AppImage` | **Direct 1-click app** for any Linux distro (Arch, Ubuntu, Fedora, Parrot, etc.) |
| **Linux (Debian / Ubuntu / Parrot)** | `rustwisp-linux-x64.deb` | **Linux Setup Installer** (`sudo apt install ./rustwisp-linux-x64.deb`) |
| **Linux (Universal Portable)** | `rustwisp-linux-x64.tar.gz` | Standalone binary + `.desktop` + hicolor PNG/SVG icons |
| **macOS (Apple Silicon M1-M4)** | `RustWisp-macos-arm64.dmg` / `RustWisp-macos-arm64-setup.pkg` | Drag-to-Applications `.dmg` or click-through `.pkg` Setup Installer |
| **macOS (Intel)** | `RustWisp-macos-x64.dmg` / `RustWisp-macos-x64-setup.pkg` | Drag-to-Applications `.dmg` or click-through `.pkg` Setup Installer |

Verify downloads against `SHA256SUMS.txt` attached to each release.

---

## Package Manager Install (Zero Browser Warning)

Installing via CLI package managers avoids browser quarantine / Mark-of-the-Web prompts on Windows and macOS.

### Windows: Scoop (Instant, Zero SmartScreen Pop-up)
```powershell
scoop bucket add rustwisp https://github.com/Daxxiee0x1/RustWisp
scoop install rustwisp/rustwisp
```

### Windows: Winget
Manifests in `winget/` are auto-generated with verified SHA-256 hashes on every release:
```powershell
# Install directly from local/cloned manifest (enable local manifests once):
winget settings --enable LocalManifestFiles
winget install --manifest ./winget
```
*(Once submitted to `microsoft/winget-pkgs`, users simply run `winget install RustWisp.RustWisp`.)*

### macOS: Homebrew Cask Tap (Zero Gatekeeper Warning)
```bash
brew tap Daxxiee0x1/rustwisp https://github.com/Daxxiee0x1/RustWisp
brew install --cask --no-quarantine Daxxiee0x1/rustwisp/rustwisp
```

---

## Build from Source

Requires **Rust 1.95+** (`https://rustup.rs`).

### Windows 10 / 11
Requires Visual Studio Build Tools (*Desktop development with C++*). Optional: Inno Setup 7 (or 6) for `setup.exe`.
```powershell
powershell -ExecutionPolicy Bypass -File .\build-windows.ps1
```

### Linux (Arch / Debian / Ubuntu / Fedora)
Install audio, webcam & desktop helper packages first (`alsa-lib`/`libasound2-dev`, `v4l-utils`/`libv4l-dev`, `clang`/`libclang-dev`, `pkg-config`, `libnotify`, and `grim` on Wayland):
```bash
chmod +x build-linux.sh
./build-linux.sh --install
```

### macOS
```bash
chmod +x build-macos.sh
./build-macos.sh
```

### Optional Cargo Features
- `--features low-ram`: CPU `tiny-skia` renderer (avoids ~80 MB GPU driver overhead).
- `--features voip-camera`: Native 720p HD webcam capture via `nokhwa` (enabled by default in release scripts & GitHub releases).
- `--features voip-opus`: `libopus` PCM adapter for VoIP (requires CMake/libopus).
- `--features passkey`: SHORTCAKE passkey linking support.

---

## Disclaimer

RustWisp is an independent, unofficial client powered by [`oxidezap/whatsapp-rust`](https://github.com/oxidezap/whatsapp-rust) and is **not affiliated with, endorsed by, or connected to WhatsApp LLC or Meta Platforms, Inc.** Use at your own risk.

## License

Licensed under the **[MIT License](LICENSE)**. See [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) for upstream crate attributions.
