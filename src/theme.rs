//! Color palettes. A preset provides every color; `[colors]` in the config overrides single ones.
use eframe::egui::Color32;

#[derive(Clone, Copy)]
pub struct Palette {
    pub base: Color32,
    pub surface0: Color32,
    pub surface1: Color32,
    pub text: Color32,
    pub subtext: Color32,
    pub accent: Color32,
    pub pink: Color32,
    pub red: Color32,
    pub yellow: Color32,
    pub green: Color32,
    pub teal: Color32,
    pub lavender: Color32,
}

const fn c(h: u32) -> Color32 {
    Color32::from_rgb((h >> 16) as u8, (h >> 8) as u8, h as u8)
}

pub const PRESETS: &[&str] = &[
    "catppuccin-mocha",
    "catppuccin-latte",
    "gruvbox",
    "nord",
    "tokyo-night",
];

pub fn preset(name: &str) -> Option<Palette> {
    Some(match name {
        "catppuccin-mocha" => Palette {
            base: c(0x1e1e2e),
            surface0: c(0x313244),
            surface1: c(0x45475a),
            text: c(0xcdd6f4),
            subtext: c(0xa6adc8),
            accent: c(0xcba6f7),
            pink: c(0xf5c2e7),
            red: c(0xf38ba8),
            yellow: c(0xf9e2af),
            green: c(0xa6e3a1),
            teal: c(0x94e2d5),
            lavender: c(0xb4befe),
        },
        "catppuccin-latte" => Palette {
            base: c(0xeff1f5),
            surface0: c(0xccd0da),
            surface1: c(0xbcc0cc),
            text: c(0x4c4f69),
            subtext: c(0x6c6f85),
            accent: c(0x8839ef),
            pink: c(0xea76cb),
            red: c(0xd20f39),
            yellow: c(0xdf8e1d),
            green: c(0x40a02b),
            teal: c(0x179299),
            lavender: c(0x7287fd),
        },
        "gruvbox" => Palette {
            base: c(0x282828),
            surface0: c(0x3c3836),
            surface1: c(0x504945),
            text: c(0xebdbb2),
            subtext: c(0xa89984),
            accent: c(0xd3869b),
            pink: c(0xd3869b),
            red: c(0xfb4934),
            yellow: c(0xfabd2f),
            green: c(0xb8bb26),
            teal: c(0x8ec07c),
            lavender: c(0x83a598),
        },
        "nord" => Palette {
            base: c(0x2e3440),
            surface0: c(0x3b4252),
            surface1: c(0x434c5e),
            text: c(0xeceff4),
            subtext: c(0xd8dee9),
            accent: c(0xb48ead),
            pink: c(0xb48ead),
            red: c(0xbf616a),
            yellow: c(0xebcb8b),
            green: c(0xa3be8c),
            teal: c(0x8fbcbb),
            lavender: c(0x81a1c1),
        },
        "tokyo-night" => Palette {
            base: c(0x1a1b26),
            surface0: c(0x24283b),
            surface1: c(0x414868),
            text: c(0xc0caf5),
            subtext: c(0xa9b1d6),
            accent: c(0x7aa2f7),
            pink: c(0xbb9af7),
            red: c(0xf7768e),
            yellow: c(0xe0af68),
            green: c(0x9ece6a),
            teal: c(0x73daca),
            lavender: c(0x7dcfff),
        },
        _ => return None,
    })
}

/// A palette color name ("green", "accent", ...) or a hex color.
pub fn resolve_color(p: &Palette, s: &str) -> Option<Color32> {
    Some(match s.trim().to_lowercase().as_str() {
        "base" => p.base,
        "surface0" => p.surface0,
        "surface1" => p.surface1,
        "text" => p.text,
        "subtext" => p.subtext,
        "accent" => p.accent,
        "pink" => p.pink,
        "red" => p.red,
        "yellow" => p.yellow,
        "green" => p.green,
        "teal" => p.teal,
        "lavender" => p.lavender,
        other => return parse_hex(other).ok(),
    })
}

/// Accepts "#rrggbb" or "rrggbb".
pub fn parse_hex(s: &str) -> Result<Color32, String> {
    let h = s.trim().trim_start_matches('#');
    if h.len() != 6 {
        return Err(format!("'{s}' is not a color (use #rrggbb)"));
    }
    u32::from_str_radix(h, 16)
        .map(c)
        .map_err(|_| format!("'{s}' is not a color (use #rrggbb)"))
}
