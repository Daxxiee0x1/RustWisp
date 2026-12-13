use crate::types::{AppTheme, ChatColorTheme, PaletteStyle, WallpaperPreset};
use iced::Color;

#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub bg_app: Color,
    pub bg_list: Color,
    pub bg_chrome: Color,
    pub bg_popover: Color,
    pub bg_hover: Color,
    pub bg_outgoing: Color,
    pub bg_incoming: Color,
    pub bg_card_inner: Color,
    pub bg_quote: Color,
    pub bg_date_pill: Color,
    pub bg_scrim: Color,
    pub doodle_ink: Color,
    pub border_subtle: Color,
    pub accent: Color,
    pub accent_dim: Color,
    pub on_accent: Color,
    pub text_primary: Color,
    pub text_muted: Color,
    pub tick_read: Color,
    pub highlight_flash: Color,
    pub danger: Color,
}

impl Palette {
    pub fn for_theme(theme: AppTheme, style: PaletteStyle, wallpaper: WallpaperPreset) -> Self {
        match (theme, style) {
            (AppTheme::Dark, PaletteStyle::Refreshed) => {
                // 2025/2026 WhatsApp Web neutral charcoal dark refresh (#161717 / #242626 / #144d37 / #21c063).
                let bg_app = match wallpaper {
                    WallpaperPreset::Default => Color::from_rgb(0.055, 0.059, 0.063),
                    WallpaperPreset::MidnightSlate => Color::from_rgb(0.063, 0.078, 0.110),
                    WallpaperPreset::ForestCharcoal => Color::from_rgb(0.047, 0.086, 0.071),
                    WallpaperPreset::WarmStone => Color::from_rgb(0.094, 0.082, 0.075),
                };
                Self {
                    bg_app,
                    bg_list: Color::from_rgb(0.086, 0.090, 0.090),
                    bg_chrome: Color::from_rgb(0.118, 0.125, 0.129),
                    bg_popover: Color::from_rgb(0.141, 0.149, 0.153),
                    bg_hover: Color::from_rgb(0.173, 0.184, 0.188),
                    bg_outgoing: Color::from_rgb(0.078, 0.302, 0.216),
                    bg_incoming: Color::from_rgb(0.141, 0.149, 0.149),
                    bg_card_inner: Color::from_rgb(0.098, 0.106, 0.110),
                    bg_quote: Color::from_rgba(0.0, 0.0, 0.0, 0.22),
                    bg_date_pill: Color::from_rgb(0.122, 0.133, 0.137),
                    bg_scrim: Color::from_rgba(0.0, 0.0, 0.0, 0.52),
                    doodle_ink: Color::from_rgba(1.0, 1.0, 1.0, 0.045),
                    border_subtle: Color::from_rgb(0.188, 0.196, 0.204),
                    accent: Color::from_rgb(0.129, 0.753, 0.388),
                    accent_dim: Color::from_rgb(0.063, 0.208, 0.149),
                    on_accent: Color::from_rgb(0.043, 0.078, 0.059),
                    text_primary: Color::from_rgb(0.945, 0.949, 0.953),
                    text_muted: Color::from_rgb(0.690, 0.737, 0.761),
                    tick_read: Color::from_rgb(0.325, 0.741, 0.922),
                    highlight_flash: Color::from_rgba(0.129, 0.753, 0.388, 0.24),
                    danger: Color::from_rgb(0.945, 0.361, 0.427),
                }
            }
            (AppTheme::Dark, PaletteStyle::ClassicTeal) => {
                let bg_app = match wallpaper {
                    WallpaperPreset::Default => Color::from_rgb(0.043, 0.078, 0.102),
                    WallpaperPreset::MidnightSlate => Color::from_rgb(0.055, 0.078, 0.118),
                    WallpaperPreset::ForestCharcoal => Color::from_rgb(0.043, 0.094, 0.082),
                    WallpaperPreset::WarmStone => Color::from_rgb(0.090, 0.082, 0.075),
                };
                Self {
                    bg_app,
                    bg_list: Color::from_rgb(0.067, 0.106, 0.129),
                    bg_chrome: Color::from_rgb(0.125, 0.173, 0.200),
                    bg_popover: Color::from_rgb(0.137, 0.192, 0.220),
                    bg_hover: Color::from_rgb(0.165, 0.224, 0.259),
                    bg_outgoing: Color::from_rgb(0.000, 0.361, 0.294),
                    bg_incoming: Color::from_rgb(0.125, 0.173, 0.200),
                    bg_card_inner: Color::from_rgb(0.082, 0.129, 0.153),
                    bg_quote: Color::from_rgba(0.0, 0.0, 0.0, 0.22),
                    bg_date_pill: Color::from_rgb(0.094, 0.133, 0.161),
                    bg_scrim: Color::from_rgba(0.0, 0.0, 0.0, 0.52),
                    doodle_ink: Color::from_rgba(1.0, 1.0, 1.0, 0.045),
                    border_subtle: Color::from_rgb(0.160, 0.212, 0.243),
                    accent: Color::from_rgb(0.000, 0.659, 0.518),
                    accent_dim: Color::from_rgb(0.039, 0.200, 0.173),
                    on_accent: Color::from_rgb(0.043, 0.078, 0.102),
                    text_primary: Color::from_rgb(0.914, 0.929, 0.937),
                    // #BAC9D2 keeps >= 4.7:1 WCAG AA contrast on #005C4B outgoing bubbles and dark chrome.
                    text_muted: Color::from_rgb(0.729, 0.788, 0.824),
                    tick_read: Color::from_rgb(0.325, 0.741, 0.922),
                    highlight_flash: Color::from_rgba(0.000, 0.659, 0.518, 0.24),
                    danger: Color::from_rgb(0.969, 0.431, 0.490),
                }
            }
            (AppTheme::Light, _) => {
                let bg_app = match wallpaper {
                    WallpaperPreset::Default => Color::from_rgb(0.937, 0.918, 0.886),
                    WallpaperPreset::MidnightSlate => Color::from_rgb(0.898, 0.922, 0.949),
                    WallpaperPreset::ForestCharcoal => Color::from_rgb(0.894, 0.937, 0.914),
                    WallpaperPreset::WarmStone => Color::from_rgb(0.949, 0.933, 0.902),
                };
                // 2025/2026 WhatsApp Web crisp Light refresh (#ffffff surfaces, #f0f2f5 chrome, #1daa61 accent, #e9edef hairlines).
                Self {
                    bg_app,
                    bg_list: Color::from_rgb(1.000, 1.000, 1.000),
                    bg_chrome: Color::from_rgb(0.941, 0.949, 0.961),
                    bg_popover: Color::from_rgb(1.000, 1.000, 1.000),
                    bg_hover: Color::from_rgb(0.941, 0.949, 0.961),
                    bg_outgoing: Color::from_rgb(0.851, 0.992, 0.827),
                    bg_incoming: Color::from_rgb(1.000, 1.000, 1.000),
                    bg_card_inner: Color::from_rgb(0.941, 0.949, 0.961),
                    bg_quote: Color::from_rgba(0.0, 0.0, 0.0, 0.06),
                    bg_date_pill: Color::from_rgb(1.000, 1.000, 1.000),
                    bg_scrim: Color::from_rgba(0.0, 0.0, 0.0, 0.34),
                    doodle_ink: Color::from_rgba(0.28, 0.24, 0.19, 0.075),
                    border_subtle: Color::from_rgb(0.914, 0.929, 0.937),
                    // #0B7A43 keeps >= 4.8:1 WCAG AA contrast on both white and #F0F2F5 chrome, and with white text.
                    accent: Color::from_rgb(0.043, 0.478, 0.263),
                    accent_dim: Color::from_rgb(0.851, 0.969, 0.898),
                    on_accent: Color::from_rgb(1.000, 1.000, 1.000),
                    text_primary: Color::from_rgb(0.067, 0.106, 0.129),
                    text_muted: Color::from_rgb(0.329, 0.396, 0.435),
                    tick_read: Color::from_rgb(0.043, 0.518, 0.953),
                    highlight_flash: Color::from_rgba(0.114, 0.667, 0.380, 0.22),
                    danger: Color::from_rgb(0.745, 0.141, 0.208),
                }
            }
        }
    }

    /// Applies a WhatsApp per-chat shared color theme onto the active dark/light palette.
    pub fn with_chat_theme(mut self, chat_theme: ChatColorTheme, dark: bool) -> Self {
        match (chat_theme, dark) {
            (ChatColorTheme::Default, _) => self,
            (ChatColorTheme::Emerald, true) => {
                self.bg_outgoing = Color::from_rgb(0.055, 0.345, 0.235);
                self.bg_app = Color::from_rgb(0.043, 0.075, 0.063);
                self.accent = Color::from_rgb(0.145, 0.788, 0.451);
                self
            }
            (ChatColorTheme::Emerald, false) => {
                self.bg_outgoing = Color::from_rgb(0.816, 0.969, 0.878);
                self.bg_app = Color::from_rgb(0.922, 0.961, 0.937);
                self
            }
            (ChatColorTheme::OceanBlue, true) => {
                self.bg_outgoing = Color::from_rgb(0.078, 0.243, 0.420);
                self.bg_app = Color::from_rgb(0.047, 0.067, 0.098);
                self.accent = Color::from_rgb(0.278, 0.620, 0.961);
                self
            }
            (ChatColorTheme::OceanBlue, false) => {
                self.bg_outgoing = Color::from_rgb(0.835, 0.918, 0.996);
                self.bg_app = Color::from_rgb(0.922, 0.945, 0.976);
                self
            }
            (ChatColorTheme::RoyalViolet, true) => {
                self.bg_outgoing = Color::from_rgb(0.239, 0.145, 0.431);
                self.bg_app = Color::from_rgb(0.067, 0.055, 0.098);
                self.accent = Color::from_rgb(0.647, 0.478, 0.980);
                self
            }
            (ChatColorTheme::RoyalViolet, false) => {
                self.bg_outgoing = Color::from_rgb(0.914, 0.867, 0.996);
                self.bg_app = Color::from_rgb(0.953, 0.937, 0.980);
                self
            }
            (ChatColorTheme::SunsetCoral, true) => {
                self.bg_outgoing = Color::from_rgb(0.439, 0.165, 0.145);
                self.bg_app = Color::from_rgb(0.094, 0.059, 0.055);
                self.accent = Color::from_rgb(0.969, 0.451, 0.357);
                self
            }
            (ChatColorTheme::SunsetCoral, false) => {
                self.bg_outgoing = Color::from_rgb(0.996, 0.875, 0.847);
                self.bg_app = Color::from_rgb(0.976, 0.941, 0.933);
                self
            }
            (ChatColorTheme::RosePink, true) => {
                self.bg_outgoing = Color::from_rgb(0.420, 0.133, 0.255);
                self.bg_app = Color::from_rgb(0.090, 0.051, 0.071);
                self.accent = Color::from_rgb(0.945, 0.412, 0.620);
                self
            }
            (ChatColorTheme::RosePink, false) => {
                self.bg_outgoing = Color::from_rgb(0.992, 0.859, 0.918);
                self.bg_app = Color::from_rgb(0.976, 0.937, 0.953);
                self
            }
            (ChatColorTheme::AmberGold, true) => {
                self.bg_outgoing = Color::from_rgb(0.388, 0.263, 0.071);
                self.bg_app = Color::from_rgb(0.086, 0.075, 0.051);
                self.accent = Color::from_rgb(0.957, 0.722, 0.220);
                self
            }
            (ChatColorTheme::AmberGold, false) => {
                self.bg_outgoing = Color::from_rgb(0.996, 0.937, 0.784);
                self.bg_app = Color::from_rgb(0.973, 0.957, 0.910);
                self
            }
            (ChatColorTheme::TealBreeze, true) => {
                self.bg_outgoing = Color::from_rgb(0.043, 0.314, 0.322);
                self.bg_app = Color::from_rgb(0.043, 0.075, 0.082);
                self.accent = Color::from_rgb(0.145, 0.776, 0.745);
                self
            }
            (ChatColorTheme::TealBreeze, false) => {
                self.bg_outgoing = Color::from_rgb(0.816, 0.957, 0.949);
                self.bg_app = Color::from_rgb(0.918, 0.961, 0.961);
                self
            }
            (ChatColorTheme::SlateMono, true) => {
                self.bg_outgoing = Color::from_rgb(0.204, 0.227, 0.251);
                self.bg_app = Color::from_rgb(0.063, 0.067, 0.075);
                self.accent = Color::from_rgb(0.659, 0.718, 0.776);
                self
            }
            (ChatColorTheme::SlateMono, false) => {
                self.bg_outgoing = Color::from_rgb(0.882, 0.902, 0.922);
                self.bg_app = Color::from_rgb(0.945, 0.953, 0.961);
                self
            }
            (ChatColorTheme::ForestNight, true) => {
                self.bg_outgoing = Color::from_rgb(0.118, 0.278, 0.165);
                self.bg_app = Color::from_rgb(0.047, 0.071, 0.055);
                self.accent = Color::from_rgb(0.322, 0.769, 0.431);
                self
            }
            (ChatColorTheme::ForestNight, false) => {
                self.bg_outgoing = Color::from_rgb(0.847, 0.949, 0.859);
                self.bg_app = Color::from_rgb(0.929, 0.957, 0.929);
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

pub fn parse_hex_color(raw: &str) -> Option<Color> {
    let s = raw.trim().trim_start_matches('#');
    if s.len() != 6 || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let r = u8::from_str_radix(&s[0..2], 16).ok()?;
    let g = u8::from_str_radix(&s[2..4], 16).ok()?;
    let b = u8::from_str_radix(&s[4..6], 16).ok()?;
    Some(Color::from_rgb8(r, g, b))
}

pub fn label_color(idx: i32) -> Color {
    let palette = [
        Color::from_rgb(0.00, 0.65, 0.96),
        Color::from_rgb(0.98, 0.72, 0.08),
        Color::from_rgb(0.95, 0.38, 0.56),
        Color::from_rgb(0.56, 0.44, 0.96),
        Color::from_rgb(0.15, 0.78, 0.48),
        Color::from_rgb(0.97, 0.48, 0.18),
        Color::from_rgb(0.00, 0.74, 0.68),
        Color::from_rgb(0.88, 0.27, 0.27),
    ];
    palette[(idx.unsigned_abs() as usize) % palette.len()]
}

pub fn file_badge_color(ext: &str) -> Color {
    match ext {
        "PDF" => Color::from_rgb(0.859, 0.267, 0.216),
        "DOC" | "DOCX" => Color::from_rgb(0.169, 0.451, 0.859),
        "XLS" | "XLSX" | "CSV" => Color::from_rgb(0.118, 0.569, 0.349),
        "PPT" | "PPTX" => Color::from_rgb(0.851, 0.388, 0.165),
        "ZIP" | "RAR" | "7Z" => Color::from_rgb(0.753, 0.525, 0.082),
        "MP3" | "WAV" | "OGG" | "M4A" => Color::from_rgb(0.878, 0.427, 0.094),
        "MP4" | "MOV" | "WEBM" | "MKV" => Color::from_rgb(0.467, 0.322, 0.859),
        _ => Color::from_rgb(0.329, 0.439, 0.514),
    }
}

/// Deterministic WhatsApp-style 12-color sender palette for group chat participant names.
pub fn sender_name_color(seed: &str, dark: bool) -> Color {
    let hash: usize = seed
        .bytes()
        .fold(5381usize, |acc, b| acc.wrapping_mul(33).wrapping_add(b as usize));
    let dark_palette = [
        Color::from_rgb(0.329, 0.855, 0.620), // mint emerald
        Color::from_rgb(0.365, 0.761, 0.980), // sky blue
        Color::from_rgb(0.980, 0.635, 0.310), // warm orange
        Color::from_rgb(0.753, 0.569, 0.992), // soft violet
        Color::from_rgb(0.984, 0.471, 0.592), // coral rose
        Color::from_rgb(0.949, 0.808, 0.318), // golden amber
        Color::from_rgb(0.278, 0.831, 0.831), // cyan teal
        Color::from_rgb(0.627, 0.875, 0.365), // fresh lime
        Color::from_rgb(0.980, 0.533, 0.447), // salmon
        Color::from_rgb(0.545, 0.722, 0.992), // periwinkle
        Color::from_rgb(0.914, 0.549, 0.843), // orchid pink
        Color::from_rgb(0.451, 0.871, 0.737), // seafoam
    ];
    let light_palette = [
        Color::from_rgb(0.020, 0.510, 0.357),
        Color::from_rgb(0.055, 0.435, 0.710),
        Color::from_rgb(0.745, 0.365, 0.039),
        Color::from_rgb(0.459, 0.251, 0.725),
        Color::from_rgb(0.761, 0.165, 0.349),
        Color::from_rgb(0.620, 0.467, 0.016),
        Color::from_rgb(0.012, 0.494, 0.514),
        Color::from_rgb(0.286, 0.525, 0.055),
        Color::from_rgb(0.745, 0.255, 0.180),
        Color::from_rgb(0.180, 0.388, 0.749),
        Color::from_rgb(0.631, 0.192, 0.549),
        Color::from_rgb(0.047, 0.518, 0.435),
    ];
    if dark {
        dark_palette[hash % dark_palette.len()]
    } else {
        light_palette[hash % light_palette.len()]
    }
}
