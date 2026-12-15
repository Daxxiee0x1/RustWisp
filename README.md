<p align="center">
  <img src="assets/rustwisp.png" alt="RustWisp logo" width="112" height="112" />
</p>

<h1 align="center">RustWisp</h1>

<p align="center">
  A native desktop client for WhatsApp, written in Rust with GPUI.<br />
  No Electron, Chromium, or embedded WebView.
</p>

<p align="center">
  <a href="https://github.com/Daxxiee0x1/RustWisp/actions/workflows/ci.yml"><img src="https://github.com/Daxxiee0x1/RustWisp/actions/workflows/ci.yml/badge.svg?branch=main" alt="Build checks" /></a>
  <a href="https://github.com/Daxxiee0x1/RustWisp/releases"><img src="https://img.shields.io/github/v/release/Daxxiee0x1/RustWisp?color=21C063" alt="Latest GitHub release" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-MIT-21C063" alt="MIT license" /></a>
</p>

<p align="center">
  <a href="#downloads">Downloads</a> ·
  <a href="#first-use">First use</a> ·
  <a href="#privacy-blur">Privacy Blur</a> ·
  <a href="#keyboard-shortcuts">Shortcuts</a> ·
  <a href="#build-from-source">Build from source</a>
</p>

RustWisp connects to WhatsApp as a linked device using [whatsapp-rust](https://github.com/oxidezap/whatsapp-rust). It renders conversations directly with [GPUI](https://www.gpui.rs/), the UI framework developed by Zed Industries. You can switch between personal and business accounts, preview documents in a conversation, and hide messages while sharing your screen.

**RustWisp is an independent, unofficial client.** It is not affiliated with or endorsed by WhatsApp LLC or Meta Platforms, Inc. WhatsApp protocol changes can affect compatibility. Use it at your own risk.

## Downloads

Choose a build from [GitHub Releases](https://github.com/Daxxiee0x1/RustWisp/releases). This README describes the **1.0.3 source tree**. If that version is not listed yet, the latest published build may have a different interface or feature set.

| Platform | Installer | Other downloads |
| --- | --- | --- |
| Windows 10/11, x64 | `rustwisp-windows-x64-setup.exe` | `rustwisp-windows-x64.exe` (portable) |
| Linux, x64 | `rustwisp-linux-x64.deb` (Debian/Ubuntu) | `RustWisp-linux-x64.AppImage`, `rustwisp-linux-x64.tar.gz` |
| macOS, Apple Silicon | `RustWisp-macos-arm64-setup.pkg` | `RustWisp-macos-arm64.dmg` |
| macOS, Intel | `RustWisp-macos-x64-setup.pkg` | `RustWisp-macos-x64.dmg` |

To verify a download, compare its SHA-256 digest with the matching entry in `SHA256SUMS.txt` from the **same release**.

| Platform | Example command |
| --- | --- |
| Windows (PowerShell) | `Get-FileHash .\rustwisp-windows-x64-setup.exe -Algorithm SHA256` |
| Linux | `sha256sum RustWisp-linux-x64.AppImage` |
| macOS | `shasum -a 256 RustWisp-macos-arm64.dmg` |

<details>
<summary>Install with Scoop, WinGet, or Homebrew</summary>

The [release workflow](.github/workflows/release.yml) generates package manifests from the built files. Use these commands only after the matching release is available and the manifests contain SHA-256 hashes. If a hash still looks like `${WIN_EXE_SHA}`, use the direct downloads instead.

**Windows: Scoop**

```powershell
scoop bucket add rustwisp https://github.com/Daxxiee0x1/RustWisp
scoop install rustwisp/rustwisp
```

**Windows: WinGet** (from a local checkout with local manifests enabled)

```powershell
winget install --manifest .\winget
```

**macOS: Homebrew**

```bash
brew tap Daxxiee0x1/rustwisp https://github.com/Daxxiee0x1/RustWisp
brew install --cask Daxxiee0x1/rustwisp/rustwisp
```

</details>

## First use

1. Open RustWisp and wait for the QR code.
2. On your phone, open WhatsApp and select **Linked devices → Link a device**.
3. Scan the QR code shown by RustWisp and let your chats sync.

If the QR code expires, scan the new one. To revoke access, remove the RustWisp session from **Linked devices** on your phone.

## Features

| Area | What you can do |
| --- | --- |
| Messaging | Reply, edit, react, mention people, vote in polls, star messages, and search conversations. |
| Media | Record voice notes, send photos and videos with captions, edit images, create stickers, and choose HD or SD quality. |
| Documents | Preview PDFs, Word documents, spreadsheets, presentations, EPUB books, Markdown, and source files. Browse ZIP, 7z, and RAR archives. |
| Calls | Make voice and video calls and share your screen where supported. |
| Accounts | Switch between accounts with separate local data and search across accounts. |
| Updates | View status updates, channels, and communities. |
| Business | Manage labels, quick replies, business hours, greeting messages, and catalog items on eligible accounts. |
| Desktop | Use the system tray, keyboard shortcuts, chat themes, app lock, and Privacy Blur. |

Feature availability depends on your account, operating system, permissions, and build options. Document previews may differ from the original application's rendering. Local voice transcription requires a separately configured `whisper-cli`.

## Privacy Blur

Open the **eye icon** in the sidebar to choose what to hide. Messages, chat-list previews, contact and group names, profile pictures, inline media, gallery thumbnails, and draft text have separate switches.

To hide **only message text**, turn on **Enable Privacy Blur** and **All messages in chat**. Leave the other content switches off. Select **Soft**, **Heavy**, or **Solid** under **Blur intensity**.

With **Reveal on hover** enabled, move the pointer over a message bubble or sticker to reveal it. Moving over empty space in the same row does not reveal the message. Move the pointer away to hide it again. Turn off **Reveal on hover** if you want messages to stay masked while presenting.

RustWisp measures the original content before drawing the blur. Switching it on or off preserves bubble dimensions, line breaks, media placement, timestamps, and delivery ticks.

> Privacy Blur masks what appears on screen. It does not encrypt local files, remove messages, or change what recipients see.

## Keyboard shortcuts

| Action | Windows / Linux | macOS |
| --- | --- | --- |
| Toggle Privacy Blur | `Ctrl+Shift+B` or `Alt+X` | `Cmd+Shift+B` |
| Search the current chat or supported document | `Ctrl+F` | `Cmd+F` |
| Open Power Features | `Ctrl+Shift+F` | `Cmd+Shift+F` |
| Start a new chat | `Ctrl+Alt+N` | `Cmd+Option+N` |
| Archive or unarchive the active chat | `Ctrl+Alt+E` | `Cmd+Option+E` |
| Pin or unpin the active chat | `Ctrl+Alt+P` | `Cmd+Option+P` |
| Mark the active chat as unread | `Ctrl+Alt+Shift+U` | `Cmd+Option+Shift+U` |
| Edit the last sent text message with an empty composer | `Ctrl+Up` | `Cmd+Up` |

## Local data

RustWisp stores account information, linked-device data, SQLite databases, and cached media under your user profile. The portable Windows executable also uses this location.

| Platform | Default directory |
| --- | --- |
| Windows | `%APPDATA%\RustWisp` |
| Linux | `~/.local/share/rustwisp` |
| macOS | `~/Library/Application Support/RustWisp` |

Keep these directories private. When reporting an issue, do not attach session files, QR codes, databases, or private messages.

## Build from source

Install [Rust stable with Cargo](https://rustup.rs/), Git, and the platform dependencies below. Run the build commands from the directory containing `Cargo.toml`.

```bash
git clone https://github.com/Daxxiee0x1/RustWisp.git
cd RustWisp
```

The platform scripts enable `voip-camera` and `voip-opus`. A plain `cargo build` does not enable either feature.

### Windows

For an x64 MSVC build, install Visual Studio Build Tools with **Desktop development with C++** and make sure CMake is on `PATH`. The x64 GNU toolchain also needs a working CMake generator such as Ninja.

```powershell
.\build-windows.ps1
```

The script writes `dist\rustwisp.exe`. With Inno Setup 6 or 7 installed, it also creates `dist\rustwisp-setup.exe`.

### Linux

On Debian or Ubuntu, install the build dependencies used by [CI](.github/workflows/ci.yml):

```bash
sudo apt-get update
sudo apt-get install -y build-essential pkg-config cmake libasound2-dev libv4l-dev libclang-dev \
  libxcb1-dev libxcb-shape0-dev libxcb-xfixes0-dev libxkbcommon-dev \
  libxkbcommon-x11-dev libfontconfig1-dev libvulkan-dev libwayland-dev
bash build-linux.sh
```

The script creates `dist/rustwisp-linux.tar.gz`. To also install the binary to `~/.local/bin` and add a desktop launcher, run `bash build-linux.sh --install`.

### macOS

Install the Xcode Command Line Tools and CMake. With Homebrew installed:

```bash
xcode-select --install
brew install cmake
bash build-macos.sh
```

The script creates `dist/RustWisp.app` and, when `hdiutil` is available, `dist/RustWisp-macOS.dmg`.

### Cargo features

| Feature | Effect |
| --- | --- |
| `voip-camera` | Enables native webcam capture through `nokhwa`. |
| `voip-opus` | Enables the `libopus` audio adapter for calls. |
| `passkey` | Enables passkey linking support in `whatsapp-rust`. |
| `low-ram` | Halves the raster cache target. It does not switch renderers or cap total process memory. |

For example, to build with both call features and the smaller cache:

```bash
cargo build --locked --release --features voip-camera,voip-opus,low-ram
```

## Development

The 1.0.3 source uses Rust 2024, GPUI 0.2.2, and [whatsapp-rust at `90a60d6b`](https://github.com/oxidezap/whatsapp-rust/tree/90a60d6b575fb5414626947b235eb9dc5efe5ba1). [Cargo.lock](Cargo.lock) records the exact dependency versions.

| Path | Responsibility |
| --- | --- |
| [`src/ui/`](src/ui/) | GPUI views, chat panes, message layout, and interactions |
| [`src/ui/message_view/privacy.rs`](src/ui/message_view/privacy.rs) | Per-bubble hover targets and masked rendering |
| [`src/wa_bridge.rs`](src/wa_bridge.rs) | Commands and events between the desktop app and `whatsapp-rust` |
| [`src/store/`](src/store/) | Local SQLite storage and migrations |
| [`compat/xattr/`](compat/xattr/) | Local Cargo patch for a transitive GPUI dependency; keep this directory in the checkout |
| [`tools/core-check/`](tools/core-check/) | Core tests that run without the GPUI and VoIP stack |

Run the same feature check as CI, then the core test suite:

```bash
cargo check --features voip-camera,voip-opus
cargo test --manifest-path tools/core-check/Cargo.toml --locked --lib
```

Core tests do not exercise desktop interactions. For changes to Privacy Blur, compare short messages, multiline text, emoji, documents, and captioned photos with blur on and off. Check that hovering over a bubble reveals only that message and that the conversation does not shift.

## License

RustWisp is available under the [MIT License](LICENSE). See the [third-party notices](https://github.com/Daxxiee0x1/RustWisp/blob/main/THIRD_PARTY_NOTICES.md) for dependency attributions.
