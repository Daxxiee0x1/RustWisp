#![allow(dead_code)]
//! Exact 2025/2026 WhatsApp Web color tokens, per-chat themes, sender colors, and native OS typography for GPUI.

use crate::types::{AppTheme, ChatColorTheme, PaletteStyle, WallpaperPreset};
use gpui::{Hsla, Rgba, rgb, rgba};

#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub bg_app: Rgba,
    pub bg_rail: Rgba,
    pub bg_list: Rgba,
    pub bg_chrome: Rgba,
    pub bg_popover: Rgba,
    pub bg_hover: Rgba,
    pub bg_selected: Rgba,
    pub bg_outgoing: Rgba,
    pub bg_incoming: Rgba,
    pub bg_card_inner: Rgba,
    pub bg_quote: Rgba,
    pub bg_date_pill: Rgba,
    pub bg_gutter: Rgba,
    pub bg_scrim: Rgba,
    pub border_hairline: Rgba,
    pub accent: Rgba,
    pub accent_dim: Rgba,
    pub on_accent: Rgba,
    pub text_primary: Rgba,
    pub text_secondary: Rgba,
    pub text_muted: Rgba,
    pub tick_read: Rgba,
    pub mention_blue: Rgba,
    pub danger: Rgba,
    pub is_dark: bool,
}

impl Palette {
    pub fn directory(mut self) -> Self {
        if self.is_dark {
            self.bg_list = rgb(0x161717);
            self.bg_chrome = rgb(0x2e2f2f);
            self.bg_hover = rgb(0x232424);
            self.text_primary = rgb(0xf5f5f5);
            self.text_secondary = rgb(0xa3a3a3);
            self.accent = rgb(0x21c063);
            self.border_hairline = rgb(0x414141);
        }
        self
    }

    pub fn for_theme(theme: AppTheme, style: PaletteStyle, wallpaper: WallpaperPreset) -> Self {
        match (theme, style) {
            (AppTheme::Dark, PaletteStyle::Refreshed) => {
                let bg_app = match wallpaper {
                    WallpaperPreset::Default => rgb(0x0E0F10),
                    WallpaperPreset::MidnightSlate => rgb(0x10141C),
                    WallpaperPreset::ForestCharcoal => rgb(0x0C1612),
                    WallpaperPreset::WarmStone => rgb(0x181513),
                };
                Self {
                    bg_app,
                    bg_rail: rgb(0x1D1F1F),
                    bg_list: rgb(0x161717),
                    bg_chrome: rgb(0x1E2021),
                    bg_popover: rgb(0x242627),
                    bg_hover: rgb(0x2C2F30),
                    bg_selected: rgb(0x2E3131),
                    bg_outgoing: rgb(0x144D37),
                    bg_incoming: rgb(0x242626),
                    bg_card_inner: rgb(0x191B1C),
                    bg_quote: rgba(0x00000038),
                    bg_date_pill: rgb(0x1F2223),
                    bg_gutter: rgb(0x0E0F0F),
                    bg_scrim: rgba(0x00000085),
                    border_hairline: rgb(0x303234),
                    accent: rgb(0x21C063),
                    accent_dim: rgb(0x103526),
                    on_accent: rgb(0x0B140F),
                    text_primary: rgb(0xF1F2F3),
                    text_secondary: rgb(0xD1D7DB),
                    text_muted: rgb(0xB0BCC2),
                    tick_read: rgb(0x53BDEB),
                    mention_blue: rgb(0x53BDEB),
                    danger: rgb(0xF15C6D),
                    is_dark: true,
                }
            }
            (AppTheme::Dark, PaletteStyle::ClassicTeal) => {
                let bg_app = match wallpaper {
                    WallpaperPreset::Default => rgb(0x0B141A),
                    WallpaperPreset::MidnightSlate => rgb(0x0E141E),
                    WallpaperPreset::ForestCharcoal => rgb(0x0B1815),
                    WallpaperPreset::WarmStone => rgb(0x171513),
                };
                Self {
                    bg_app,
                    bg_rail: rgb(0x202C33),
                    bg_list: rgb(0x111B21),
                    bg_chrome: rgb(0x202C33),
                    bg_popover: rgb(0x233138),
                    bg_hover: rgb(0x2A3942),
                    bg_selected: rgb(0x2A3942),
                    bg_outgoing: rgb(0x005C4B),
                    bg_incoming: rgb(0x202C33),
                    bg_card_inner: rgb(0x152127),
                    bg_quote: rgba(0x00000038),
                    bg_date_pill: rgb(0x182229),
                    bg_gutter: rgb(0x0C1317),
                    bg_scrim: rgba(0x00000085),
                    border_hairline: rgb(0x29363E),
                    accent: rgb(0x00A884),
                    accent_dim: rgb(0x0A332C),
                    on_accent: rgb(0x0B141A),
                    text_primary: rgb(0xE9EDEF),
                    text_secondary: rgb(0xD1D7DB),
                    text_muted: rgb(0xBAC9D2),
                    tick_read: rgb(0x53BDEB),
                    mention_blue: rgb(0x53BDEB),
                    danger: rgb(0xF76E7D),
                    is_dark: true,
                }
            }
            (AppTheme::Light, _) => {
                let bg_app = match wallpaper {
                    WallpaperPreset::Default => rgb(0xEFEAE2),
                    WallpaperPreset::MidnightSlate => rgb(0xE5EBF2),
                    WallpaperPreset::ForestCharcoal => rgb(0xE4EFE9),
                    WallpaperPreset::WarmStone => rgb(0xF2EEE6),
                };
                Self {
                    bg_app,
                    bg_rail: rgb(0xF0F2F5),
                    bg_list: rgb(0xFFFFFF),
                    bg_chrome: rgb(0xF0F2F5),
                    bg_popover: rgb(0xFFFFFF),
                    bg_hover: rgb(0xF5F6F6),
                    bg_selected: rgb(0xF0F2F5),
                    bg_outgoing: rgb(0xD9FDD3),
                    bg_incoming: rgb(0xFFFFFF),
                    bg_card_inner: rgb(0xF0F2F5),
                    bg_quote: rgba(0x00000010),
                    bg_date_pill: rgb(0xFFFFFF),
                    bg_gutter: rgb(0xF0F2F5),
                    bg_scrim: rgba(0x00000057),
                    border_hairline: rgb(0xE9EDEF),
                    accent: rgb(0x0B7A43),
                    accent_dim: rgb(0xD9F7E5),
                    on_accent: rgb(0xFFFFFF),
                    text_primary: rgb(0x111B21),
                    text_secondary: rgb(0x3B4A54),
                    text_muted: rgb(0x54656F),
                    tick_read: rgb(0x0B84F3),
                    mention_blue: rgb(0x027EB5),
                    danger: rgb(0xBE2435),
                    is_dark: false,
                }
            }
        }
    }

    pub fn with_chat_theme(mut self, chat_theme: ChatColorTheme) -> Self {
        match (chat_theme, self.is_dark) {
            (ChatColorTheme::Default, _) => self,
            (ChatColorTheme::Emerald, true) => {
                self.bg_outgoing = rgb(0x0E583C);
                self.bg_app = rgb(0x0B1310);
                self.accent = rgb(0x25C973);
                self
            }
            (ChatColorTheme::Emerald, false) => {
                self.bg_outgoing = rgb(0xD0F7E0);
                self.bg_app = rgb(0xEBF5EF);
                self
            }
            (ChatColorTheme::OceanBlue, true) => {
                self.bg_outgoing = rgb(0x143E6B);
                self.bg_app = rgb(0x0C1119);
                self.accent = rgb(0x479EF5);
                self
            }
            (ChatColorTheme::OceanBlue, false) => {
                self.bg_outgoing = rgb(0xD5EAFF);
                self.bg_app = rgb(0xEBF1F9);
                self
            }
            (ChatColorTheme::RoyalViolet, true) => {
                self.bg_outgoing = rgb(0x3D256E);
                self.bg_app = rgb(0x110E19);
                self.accent = rgb(0x9C72F5);
                self
            }
            (ChatColorTheme::RoyalViolet, false) => {
                self.bg_outgoing = rgb(0xEBE0FF);
                self.bg_app = rgb(0xF3EEFB);
                self
            }
            (ChatColorTheme::SunsetCoral, true) => {
                self.bg_outgoing = rgb(0x6B2D24);
                self.bg_app = rgb(0x170F0E);
                self.accent = rgb(0xF47458);
                self
            }
            (ChatColorTheme::SunsetCoral, false) => {
                self.bg_outgoing = rgb(0xFFE2DB);
                self.bg_app = rgb(0xF9F0EE);
                self
            }
            (ChatColorTheme::RosePink, true) => {
                self.bg_outgoing = rgb(0x692246);
                self.bg_app = rgb(0x170D13);
                self.accent = rgb(0xF268A6);
                self
            }
            (ChatColorTheme::RosePink, false) => {
                self.bg_outgoing = rgb(0xFFDCEB);
                self.bg_app = rgb(0xF9EFF4);
                self
            }
            (ChatColorTheme::AmberGold, true) => {
                self.bg_outgoing = rgb(0x5E4312);
                self.bg_app = rgb(0x16120B);
                self.accent = rgb(0xE8B23A);
                self
            }
            (ChatColorTheme::AmberGold, false) => {
                self.bg_outgoing = rgb(0xFFF0C9);
                self.bg_app = rgb(0xF8F4EA);
                self
            }
            (ChatColorTheme::SlateMono, true) => {
                self.bg_outgoing = rgb(0x2F363B);
                self.bg_app = rgb(0x0E1012);
                self
            }
            (ChatColorTheme::SlateMono, false) => {
                self.bg_outgoing = rgb(0xE1E6EA);
                self.bg_app = rgb(0xF1F3F5);
                self
            }
            (ChatColorTheme::TealBreeze, true) => {
                self.bg_outgoing = rgb(0x0B4F54);
                self.bg_app = rgb(0x091315);
                self.accent = rgb(0x22C5C9);
                self
            }
            (ChatColorTheme::TealBreeze, false) => {
                self.bg_outgoing = rgb(0xD3F6F7);
                self.bg_app = rgb(0xEAF5F6);
                self
            }
            (ChatColorTheme::ForestNight, true) => {
                self.bg_outgoing = rgb(0x153F2B);
                self.bg_app = rgb(0x09110D);
                self.accent = rgb(0x2AC774);
                self
            }
            (ChatColorTheme::ForestNight, false) => {
                self.bg_outgoing = rgb(0xD4F0DE);
                self.bg_app = rgb(0xEBF3EE);
                self
            }
        }
    }

    /// Applies a validated `#RRGGBB` custom background color override if provided.
    pub fn with_custom_bg_hex(mut self, hex: &str) -> Self {
        if let Some(c) = parse_hex_color(hex) {
            self.bg_app = c;
        }
        self
    }
}

pub fn parse_hex_color(raw: &str) -> Option<Rgba> {
    let s = raw.trim().trim_start_matches('#');
    if s.len() != 6 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let hex = u32::from_str_radix(s, 16).ok()?;
    Some(rgb(hex))
}

pub fn file_badge_color(ext: &str) -> Rgba {
    match ext.to_ascii_uppercase().as_str() {
        "PDF" => rgb(0xDB4437),
        "DOC" | "DOCX" => rgb(0x2B73DB),
        "XLS" | "XLSX" | "CSV" => rgb(0x1E9159),
        "PPT" | "PPTX" => rgb(0xD9632A),
        "ZIP" | "RAR" | "7Z" => rgb(0xC08615),
        "MP3" | "WAV" | "OGG" | "M4A" => rgb(0xE06D18),
        "MP4" | "MOV" | "WEBM" | "MKV" => rgb(0x7752DB),
        _ => rgb(0x547083),
    }
}

/// Native WhatsApp Web system font family per OS.
pub fn system_font_family() -> &'static str {
    #[cfg(target_os = "windows")]
    {
        "Segoe UI"
    }
    #[cfg(target_os = "macos")]
    {
        ".AppleSystemUIFont"
    }
    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    {
        "Ubuntu"
    }
}

/// Deterministic 12-color WhatsApp group sender palette (matches WA Web's vivid sender names).
pub fn sender_name_color(sender_key: &str, is_dark: bool) -> Rgba {
    let hash: usize = sender_key.bytes().fold(5381usize, |acc, b| {
        acc.wrapping_mul(33).wrapping_add(b as usize)
    });
    const DARK: [u32; 12] = [
        0x54DA9E, 0x5DC2FA, 0xFAA24F, 0xC091FD, 0xFB7897, 0xF2CE51, 0x47D4D4, 0xA0DF5D, 0xFA8872,
        0x8BB8FD, 0xE98CD7, 0x73DEBC,
    ];
    const LIGHT: [u32; 12] = [
        0x05825B, 0x0E6FB5, 0xBE5D0A, 0x7540B9, 0xC22A59, 0x9E7704, 0x037E83, 0x49860E, 0xBE412E,
        0x2E63BF, 0xA1318C, 0x0C846F,
    ];
    let table = if is_dark { &DARK } else { &LIGHT };
    rgb(table[hash % table.len()])
}

/// WhatsApp Business label color table (indices 0..=19).
pub fn label_color(idx: i32) -> Rgba {
    const COLORS: [u32; 8] = [
        0x00A6F5, 0xFAB814, 0xF2618F, 0x8F70F5, 0x26C77A, 0xF77A2E, 0x00BDAD, 0xE04545,
    ];
    let i = idx.unsigned_abs() as usize % COLORS.len();
    rgb(COLORS[i])
}

pub fn argb_to_hsla(argb: u32) -> Hsla {
    let r = ((argb >> 16) & 0xFF) as u32;
    let g = ((argb >> 8) & 0xFF) as u32;
    let b = (argb & 0xFF) as u32;
    rgb((r << 16) | (g << 8) | b).into()
}
