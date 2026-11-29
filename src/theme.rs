//! Color palettes.
use eframe::egui::Color32;

#[derive(Clone, Copy)]
pub struct Palette {
    /// Shape and motion: the theme's `[style]` section.
    pub style: Style,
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
    /// Programs that want attention (a new message, ...). Themes without it use their yellow.
    pub attention: Color32,
    /// Program icons when "theme the icons" is on. Themes without it use their text color.
    pub icons: Color32,
}

/// The non-color part of a theme.
#[derive(Clone, Copy, PartialEq, Debug, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Style {
    /// Corner radius of popups, in points.
    pub radius: f32,
    /// Border width of popups (0 = none).
    pub border: f32,
    /// How long animations take, in milliseconds (0 = no animation).
    pub anim_ms: f32,
    /// Background opacity of popups, 0.5-1.
    pub opacity: f32,
    /// Soft shadow under pop-ups.
    pub shadow: bool,
}

impl Style {
    pub const DEFAULT: Style = Style {
        radius: 8.0,
        border: 1.0,
        anim_ms: 220.0,
        opacity: 0.97,
        shadow: true,
    };

    /// Keep values sane whatever a theme file says.
    pub fn clamped(mut self) -> Style {
        self.radius = self.radius.clamp(0.0, 24.0);
        self.border = self.border.clamp(0.0, 4.0);
        self.anim_ms = self.anim_ms.clamp(0.0, 1500.0);
        self.opacity = self.opacity.clamp(0.5, 1.0);
        self
    }

    /// Animation length in seconds, for egui's animate_* helpers.
    pub fn anim(&self) -> f32 {
        self.anim_ms / 1000.0
    }
}

impl Default for Style {
    fn default() -> Self {
        Style::DEFAULT
    }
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
    preset_colors(name).map(|mut p| {
        p.attention = attention_from(&p);
        p.icons = icons_from(&p);
        p
    })
}

fn preset_colors(name: &str) -> Option<Palette> {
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
            attention: c(0x000000),
            icons: c(0x000000),
            style: Style::DEFAULT,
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
            attention: c(0x000000),
            icons: c(0x000000),
            style: Style::DEFAULT,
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
            attention: c(0x000000),
            icons: c(0x000000),
            style: Style::DEFAULT,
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
            attention: c(0x000000),
            icons: c(0x000000),
            style: Style::DEFAULT,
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
            attention: c(0x000000),
            icons: c(0x000000),
            style: Style::DEFAULT,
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
        "attention" => p.attention,
        "icons" => p.icons,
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

/// Relative luminance (WCAG), 0 = black, 1 = white.
fn luminance(c: Color32) -> f32 {
    let ch = |v: u8| {
        let s = v as f32 / 255.0;
        if s <= 0.039_28 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * ch(c.r()) + 0.7152 * ch(c.g()) + 0.0722 * ch(c.b())
}

/// WCAG contrast ratio between two colors, 1 to 21.
pub fn contrast(a: Color32, b: Color32) -> f32 {
    let (x, y) = (luminance(a), luminance(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

/// The candidate that reads best on `bg`.
pub fn contrasting(bg: Color32, candidates: &[Color32]) -> Color32 {
    candidates
        .iter()
        .copied()
        .max_by(|a, b| contrast(*a, bg).total_cmp(&contrast(*b, bg)))
        .unwrap_or(Color32::WHITE)
}

/// The icons color a theme gets when it doesn't set one: its text color with a third of its
/// accent mixed in, so themed icons pick up the theme's character but stay apart from the app in
/// front (drawn in the full accent).
/// The attention color a theme gets when it doesn't set one: its yellow, or its red when the
/// yellow is the accent (the app in front would look the same).
pub fn attention_from(p: &Palette) -> Color32 {
    if p.yellow == p.accent { p.red } else { p.yellow }
}

pub fn icons_from(p: &Palette) -> Color32 {
    let m = |a: u8, b: u8| (a as f32 * 0.7 + b as f32 * 0.3).round() as u8;
    Color32::from_rgb(m(p.text.r(), p.accent.r()), m(p.text.g(), p.accent.g()), m(p.text.b(), p.accent.b()))
}

pub fn hex(col: Color32) -> String {
    format!("#{:02x}{:02x}{:02x}", col.r(), col.g(), col.b())
}

/// Every palette slot, in the order the editor and theme files list them, with what it colors.
pub const FIELDS: [(&str, &str); 14] = [
    ("base", "bar background"),
    ("surface0", "pill background"),
    ("surface1", "borders"),
    ("text", "text"),
    ("subtext", "dim text"),
    ("accent", "launcher, selection"),
    ("pink", "clock"),
    ("red", "errors, close"),
    ("yellow", "RAM"),
    ("green", "CPU"),
    ("teal", "volume"),
    ("lavender", "extra"),
    ("attention", "apps wanting attention"),
    ("icons", "app icons (themed icons)"),
];

impl Palette {
    pub fn slot_mut(&mut self, field: &str) -> Option<&mut Color32> {
        Some(match field {
            "base" => &mut self.base,
            "surface0" => &mut self.surface0,
            "surface1" => &mut self.surface1,
            "text" => &mut self.text,
            "subtext" => &mut self.subtext,
            "accent" => &mut self.accent,
            "pink" => &mut self.pink,
            "red" => &mut self.red,
            "yellow" => &mut self.yellow,
            "green" => &mut self.green,
            "teal" => &mut self.teal,
            "lavender" => &mut self.lavender,
            "attention" => &mut self.attention,
            "icons" => &mut self.icons,
            _ => return None,
        })
    }

    pub fn slot(&self, field: &str) -> Option<Color32> {
        let mut p = *self;
        p.slot_mut(field).map(|c| *c)
    }
}

// ---------------------------------------------------------------------------------------------
// User themes: `.cowtheme` files (TOML) in %APPDATA%\cowbar\themes.

pub const EXT: &str = "cowtheme";
/// Theme files are a few hundred bytes; anything far bigger is not a theme.
const MAX_FILE: u64 = 64 * 1024;

#[derive(Clone)]
pub struct UserTheme {
    pub id: String,
    pub name: String,
    pub author: String,
    pub pal: Palette,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ThemeFile {
    name: String,
    #[serde(default)]
    author: String,
    /// Stock theme that fills in any color the file leaves out.
    #[serde(default)]
    based_on: Option<String>,
    #[serde(default)]
    colors: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    style: Style,
}

pub fn themes_dir() -> std::path::PathBuf {
    crate::config::path()
        .parent()
        .map(|p| p.join("themes"))
        .unwrap_or_else(|| std::path::PathBuf::from("themes"))
}

/// Parse the text of a theme file into (name, author, palette).
pub fn parse_theme(text: &str) -> Result<(String, String, Palette), String> {
    let f: ThemeFile = toml::from_str(text).map_err(|e| {
        let s = e.to_string();
        s.lines()
            .rfind(|l| !l.trim().is_empty())
            .unwrap_or("not a theme file")
            .trim()
            .to_string()
    })?;
    let name = f.name.trim().to_string();
    if name.is_empty() {
        return Err("the theme has no name".into());
    }
    if name.chars().count() > 40 {
        return Err("the theme name is longer than 40 characters".into());
    }
    if name.chars().any(char::is_control) {
        return Err("the theme name has control characters in it".into());
    }
    let base_name = f.based_on.as_deref().unwrap_or("catppuccin-mocha");
    let mut pal = preset(base_name).ok_or_else(|| {
        format!(
            "based_on: unknown stock theme '{base_name}' (try: {})",
            PRESETS.join(", ")
        )
    })?;
    for (k, v) in &f.colors {
        let slot = pal
            .slot_mut(k)
            .ok_or_else(|| format!("colors.{k}: not a color slot"))?;
        *slot = parse_hex(v).map_err(|e| format!("colors.{k}: {e}"))?;
    }
    if !f.colors.contains_key("icons") {
        pal.icons = icons_from(&pal);
    }
    if !f.colors.contains_key("attention") {
        pal.attention = attention_from(&pal);
    }
    pal.style = f.style.clamped();
    let author: String = f
        .author
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(40)
        .collect();
    Ok((name, author, pal))
}

/// The text of a theme file.
pub fn theme_text(name: &str, author: &str, pal: &Palette) -> String {
    let q = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
    let mut s = String::from(
        "# cowbar theme. Double-click this file to install it, or drop it on the bar.\n",
    );
    s.push_str(&format!("name = \"{}\"\n", q(name)));
    if !author.is_empty() {
        s.push_str(&format!("author = \"{}\"\n", q(author)));
    }
    s.push_str("\n[colors]\n");
    for (field, what) in FIELDS {
        let col = pal.slot(field).unwrap_or(Color32::BLACK);
        s.push_str(&format!("{field:<9}= \"{}\"   # {what}\n", hex(col)));
    }
    let st = &pal.style;
    s.push_str(&format!(
        "\n[style]\nradius        = {}      # corners of popups\nborder        = {}      # border width, 0 = none\nanim_ms       = {}    # animation length, 0 = off\nopacity       = {}   # background opacity, 0.5-1\nshadow        = {}\n",
        st.radius, st.border, st.anim_ms, st.opacity, st.shadow
    ));
    s
}

/// A file-name-safe id from a theme name: "My Cool Theme!" -> "my-cool-theme".
pub fn slug(name: &str) -> String {
    let mut out = String::new();
    for ch in name.trim().to_lowercase().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    let out: String = out.chars().take(40).collect();
    let out = out.trim_end_matches('-');
    if out.is_empty() {
        "theme".into()
    } else {
        out.to_string()
    }
}

/// Every readable theme in the themes folder, sorted by name.
pub fn user_themes() -> Vec<UserTheme> {
    let Ok(rd) = std::fs::read_dir(themes_dir()) else {
        return Vec::new();
    };
    let mut v: Vec<UserTheme> = rd
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            if p.extension().and_then(|x| x.to_str()) != Some(EXT) {
                return None;
            }
            if e.metadata().ok()?.len() > MAX_FILE {
                return None;
            }
            let id = p.file_stem()?.to_str()?.to_string();
            let (name, author, pal) = parse_theme(&std::fs::read_to_string(&p).ok()?).ok()?;
            Some(UserTheme {
                id,
                name,
                author,
                pal,
            })
        })
        .collect();
    v.sort_by_key(|t| t.name.to_lowercase());
    v
}

mod bundled {
    include!(concat!(env!("OUT_DIR"), "/gallery.rs"));
}

/// The gallery as the website has it now (fetched at startup, cached for offline starts), so a
/// theme edited on the site changes in everyone's cowbar without a new release.
static LIVE: std::sync::RwLock<Option<&'static [UserTheme]>> = std::sync::RwLock::new(None);
static LIVE_GEN: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// Bumped each time a newer gallery arrives (the bar re-reads its theme then).
pub fn gallery_generation() -> u32 {
    LIVE_GEN.load(std::sync::atomic::Ordering::Relaxed)
}

fn gallery_cache() -> std::path::PathBuf {
    crate::config::path().with_file_name("gallery.json")
}

/// The site's themes.json as gallery themes (None if it isn't one).
fn parse_gallery_json(json: &str) -> Option<Vec<UserTheme>> {
    #[derive(serde::Deserialize)]
    struct Entry {
        id: String,
        name: String,
        author: String,
        colors: std::collections::BTreeMap<String, String>,
        /// When the theme was last changed (Unix time).
        #[serde(default)]
        updated: i64,
    }
    let mut entries: Vec<Entry> = serde_json::from_str(json).ok()?;
    // Newest (most recently added or edited) first, like the site.
    entries.sort_by(|a, b| b.updated.cmp(&a.updated).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    let v: Vec<UserTheme> = entries
        .into_iter()
        .filter(|e| !PRESETS.contains(&e.id.as_str()))
        .filter_map(|e| {
            let mut pal = preset("catppuccin-mocha")?;
            for (k, hex) in &e.colors {
                *pal.slot_mut(k)? = parse_hex(hex).ok()?;
            }
            // Colors a theme leaves out are worked out the usual way.
            if !e.colors.contains_key("attention") {
                pal.attention = attention_from(&pal);
            }
            if !e.colors.contains_key("icons") {
                pal.icons = icons_from(&pal);
            }
            Some(UserTheme { id: e.id, name: e.name, author: e.author, pal })
        })
        .collect();
    if v.is_empty() {
        return None;
    }
    Some(v)
}

fn set_live(v: Vec<UserTheme>) {
    // Leaked once per update (a few KB, a handful of times per run at most).
    *LIVE.write().unwrap_or_else(|e| e.into_inner()) = Some(Box::leak(v.into_boxed_slice()));
    LIVE_GEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

/// Load the cached gallery now, then fetch the site's in the background.
pub fn refresh_gallery() {
    if let Ok(text) = std::fs::read_to_string(gallery_cache())
        && let Some(v) = parse_gallery_json(&text)
    {
        set_live(v);
    }
    std::thread::spawn(|| {
        use std::os::windows::process::CommandExt;
        let out = std::process::Command::new("curl.exe")
            .args(["-sfL", "--max-time", "15", &format!("{}themes.json", crate::themes::GALLERY_URL)])
            .creation_flags(0x0800_0000)
            .output();
        let Ok(out) = out else { return };
        let Ok(text) = String::from_utf8(out.stdout) else { return };
        let Some(v) = parse_gallery_json(&text) else { return };
        let _ = std::fs::write(gallery_cache(), &text);
        set_live(v);
    });
}


/// The theme gallery: the website's, else the one built into cowbar. Read-only like the stock
/// themes.
pub fn gallery() -> &'static [UserTheme] {
    if let Some(v) = *LIVE.read().unwrap_or_else(|e| e.into_inner()) {
        return v;
    }
    static G: std::sync::OnceLock<Vec<UserTheme>> = std::sync::OnceLock::new();
    G.get_or_init(|| {
        let mut v: Vec<UserTheme> = bundled::GALLERY
            .iter()
            .filter(|(id, _)| !PRESETS.contains(id))
            .filter_map(|(id, text)| {
                let (name, author, pal) = parse_theme(text).ok()?;
                Some(UserTheme {
                    id: id.to_string(),
                    name,
                    author,
                    pal,
                })
            })
            .collect();
        v.sort_by_key(|t| t.name.to_lowercase());
        v
    })
}

fn gallery_theme(id: &str) -> Option<&'static UserTheme> {
    gallery().iter().find(|t| t.id == id)
}

pub fn is_stock(id: &str) -> bool {
    PRESETS.contains(&id) || gallery_theme(id).is_some()
}

/// A stock theme, or a user theme by id.
pub fn lookup(id: &str) -> Result<Palette, String> {
    if let Some(p) = preset(id) {
        return Ok(p);
    }
    if let Some(t) = gallery_theme(id) {
        return Ok(t.pal);
    }
    let path = themes_dir().join(format!("{id}.{EXT}"));
    if !path.exists() {
        return Err(format!(
            "unknown theme '{id}' (stock: {}; or a file in {})",
            PRESETS.join(", "),
            themes_dir().display()
        ));
    }
    let text = std::fs::read_to_string(&path).map_err(|e| format!("theme '{id}': {e}"))?;
    parse_theme(&text)
        .map(|(_, _, p)| p)
        .map_err(|e| format!("theme file {id}.{EXT}: {e}"))
}

fn free_id(base: &str) -> String {
    let dir = themes_dir();
    let taken = |id: &str| is_stock(id) || dir.join(format!("{id}.{EXT}")).exists();
    if !taken(base) {
        return base.to_string();
    }
    (2..)
        .map(|n| format!("{base}-{n}"))
        .find(|id| !taken(id))
        .unwrap()
}

/// Write a theme.
pub fn save_user(id: Option<&str>, name: &str, author: &str, pal: &Palette) -> Result<String, String> {
    let dir = themes_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("can't create {}: {e}", dir.display()))?;
    let id = match id {
        Some(id) if !is_stock(id) => id.to_string(),
        _ => free_id(&slug(name)),
    };
    let path = dir.join(format!("{id}.{EXT}"));
    std::fs::write(&path, theme_text(name, author, pal))
        .map_err(|e| format!("can't write {}: {e}", path.display()))?;
    Ok(id)
}

pub fn delete_user(id: &str) -> Result<(), String> {
    if is_stock(id) {
        return Err("stock themes can't be deleted".into());
    }
    std::fs::remove_file(themes_dir().join(format!("{id}.{EXT}")))
        .map_err(|e| format!("can't delete theme: {e}"))
}

/// Install theme text (from a file or a paste).
pub fn install_text(text: &str) -> Result<(String, String), String> {
    let (name, author, pal) = parse_theme(text)?;
    let clean = theme_text(&name, &author, &pal);
    let base = slug(&name);
    if let Ok(existing) = std::fs::read_to_string(themes_dir().join(format!("{base}.{EXT}")))
        && existing == clean
    {
        return Ok((base, name));
    }
    let id = save_user(None, &name, &author, &pal)?;
    Ok((id, name))
}

pub fn install_file(path: &std::path::Path) -> Result<(String, String), String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    if meta.len() > MAX_FILE {
        return Err(format!("{} is too big to be a theme", path.display()));
    }
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    install_text(&text).map_err(|e| {
        let file = path.file_name().map(|f| f.to_string_lossy()).unwrap_or_default();
        format!("{file}: {e}")
    })
}

/// (name, author, palette) for a stock or user theme id.
pub fn describe(id: &str) -> Option<(String, String, Palette)> {
    if let Some(p) = preset(id) {
        return Some((id.to_string(), String::new(), p));
    }
    if let Some(t) = gallery_theme(id) {
        return Some((t.name.clone(), t.author.clone(), t.pal));
    }
    let text = std::fs::read_to_string(themes_dir().join(format!("{id}.{EXT}"))).ok()?;
    parse_theme(&text).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picker_state_round_trips_every_theme_color_exactly() {
        let mut pals: Vec<Palette> = PRESETS.iter().filter_map(|p| preset(p)).collect();
        pals.extend(gallery().iter().map(|t| t.pal));
        for p in pals {
            for (f, _) in FIELDS {
                let c = p.slot(f).unwrap();
                let back = Color32::from(eframe::egui::ecolor::Hsva::from(c));
                assert_eq!(hex(back), hex(c), "{f}");
            }
        }
    }

    #[test]
    fn picker_gamma_path_keeps_colors() {
        use eframe::egui::ecolor::{Hsva, HsvaGamma};
        for c in [c(0xc4b550), c(0xb8a84a), c(0x3e4637), c(0xdfe5d3), c(0x8fb04a)] {
            let g = HsvaGamma::from(Hsva::from(c));
            let back = Color32::from(Hsva::from(g));
            assert_eq!(hex(back), hex(c));
            // Nudging saturation down a little ("less yellow") must not crush brightness.
            let mut less = g;
            less.s *= 0.8;
            let out = Color32::from(Hsva::from(less));
            let lum = |x: Color32| x.r() as u32 + x.g() as u32 + x.b() as u32;
            assert!(lum(out) + 40 >= lum(c), "{} -> {}", hex(c), hex(out));
        }
    }

    #[test]
    fn every_bundled_gallery_theme_loads() {
        for (id, text) in bundled::GALLERY {
            assert!(parse_theme(text).is_ok(), "themes/{id}.cowtheme: {:?}", parse_theme(text).err());
        }
        assert_eq!(
            gallery().len(),
            bundled::GALLERY.iter().filter(|(id, _)| !PRESETS.contains(id)).count()
        );
    }

    #[test]
    fn theme_text_round_trips() {
        let p = preset("nord").unwrap();
        let text = theme_text("My \"Nord\"", "me", &p);
        let (name, author, back) = parse_theme(&text).unwrap();
        assert_eq!(name, "My \"Nord\"");
        assert_eq!(author, "me");
        for (f, _) in FIELDS {
            assert_eq!(p.slot(f), back.slot(f), "{f}");
        }
    }

    #[test]
    fn missing_colors_come_from_based_on() {
        let (_, _, p) =
            parse_theme("name = \"x\"\nbased_on = \"gruvbox\"\n[colors]\nbase = \"#000000\"\n")
                .unwrap();
        assert_eq!(p.base, c(0x000000));
        assert_eq!(p.text, preset("gruvbox").unwrap().text);
    }

    #[test]
    fn bad_files_are_rejected() {
        assert!(parse_theme("name = \"\"").is_err());
        assert!(parse_theme("name = \"x\"\n[colors]\nbase = \"red\"").is_err());
        assert!(parse_theme("name = \"x\"\n[colors]\nnope = \"#000000\"").is_err());
        assert!(parse_theme("name = \"x\"\nevil = 1").is_err());
    }

    #[test]
    fn slugs_are_file_safe() {
        assert_eq!(slug("My Cool Theme!"), "my-cool-theme");
        assert_eq!(slug("../../etc"), "etc");
        assert_eq!(slug("???"), "theme");
        assert_eq!(slug("  ÃœnÃ¯code  dusk "), "n-code-dusk");
    }
}

#[cfg(test)]
mod attention_tests {
    use super::*;

    #[test]
    fn themes_without_an_attention_color_use_their_yellow() {
        let (_, _, p) = parse_theme("name = \"t\"\n[colors]\nyellow = \"#123456\"\n").unwrap();
        assert_eq!(hex(p.attention), "#123456");
        let (_, _, p) = parse_theme("name = \"t\"\n[colors]\nattention = \"#ff8800\"\n").unwrap();
        assert_eq!(hex(p.attention), "#ff8800");
        assert_eq!(preset("nord").unwrap().attention, preset("nord").unwrap().yellow);
        let (_, _, p) = parse_theme("name = \"t\"\n[colors]\ntext = \"#abcdef\"\n").unwrap();
        assert_eq!(p.icons, icons_from(&p));
        let (_, _, p) = parse_theme("name = \"t\"\n[colors]\nicons = \"#010203\"\n").unwrap();
        assert_eq!(hex(p.icons), "#010203");
    }
}
