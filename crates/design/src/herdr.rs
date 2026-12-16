//! Herdr's color themes: the palettes upstream Herdr names and the local
//! additions, each resolved for the light and the dark system appearance.
//!
//! Palette data and resolution adapted from herdrdev/herdr; see
//! herdr-ATTRIBUTION.md.

use std::{borrow::Cow, collections::BTreeMap, io, path::Path, sync::LazyLock};

use serde::Deserialize;

use crate::{
    color::Color,
    monokai_pro::{MONOKAI_PRO, MONOKAI_PRO_LIGHT},
    palette::{Palette, colors},
    theme::{Theme, native_theme},
};

/// A Herdr theme keeps the widget theme and all Herdr surface/status tokens
/// together. [`Theme::dark`] describes the resolved background, not the system
/// slot.
#[derive(Debug, Clone, PartialEq)]
pub struct HerdrTheme {
    pub theme: Theme,
    pub colors: Palette,
    /// Optional; upstream Herdr palettes only describe UI colors.
    pub ansi: Option<[Color; 16]>,
}

/// The themes of the two system-appearance slots.
#[derive(Debug, Clone, PartialEq)]
pub struct HerdrThemes {
    pub light: HerdrTheme,
    pub dark: HerdrTheme,
}

/// Why Herdr's themes could not be resolved.
#[derive(Debug, thiserror::Error)]
pub enum HerdrThemeError {
    /// The color scheme names no built-in theme.
    #[error("unknown Herdr theme {name:?}")]
    UnknownTheme { name: String },
    /// Herdr's config.toml could not be read.
    #[error("read Herdr theme: {source}")]
    Read {
        #[source]
        source: io::Error,
    },
    /// Herdr's config.toml could not be parsed.
    #[error("parse Herdr theme: {source}")]
    Parse {
        #[source]
        source: toml::de::Error,
    },
    /// A `[theme.custom]` value is not a color string.
    #[error("Herdr theme custom.{key} must be a color string")]
    NotAColorString { key: String },
    /// A `[theme.custom.light]` or `[theme.custom.dark]` entry is not a table.
    #[error("Herdr theme custom.{mode} must be a table")]
    NotATable { mode: String },
}

/// The upstream and the locally added built-in themes.
const HERDR_THEME_NAMES: [&str; 26] = [
    "catppuccin",
    "catppuccin-latte",
    "terminal",
    "tokyo-night",
    "tokyo-night-day",
    "dracula",
    "nord",
    "gruvbox",
    "gruvbox-light",
    "one-dark",
    "one-light",
    "solarized",
    "solarized-light",
    "kanagawa",
    "kanagawa-lotus",
    "rose-pine",
    "rose-pine-dawn",
    "vesper",
    "monokai-pro",
    "monokai-pro-light",
    "everforest",
    "everforest-light",
    "flexoki",
    "flexoki-light",
    "ayu",
    "ayu-light",
];

/// The built-in themes, upstream and locally added.
pub fn herdr_theme_names() -> &'static [&'static str] {
    &HERDR_THEME_NAMES
}

/// How a palette writes one token: a hex color, the name of an ANSI color, or
/// "reset", which keeps the native value.
type PaletteTokens = BTreeMap<&'static str, Cow<'static, str>>;

/// The `[theme.custom]` values that name a token, by token.
type Overrides = BTreeMap<&'static str, String>;

/// Tokens resolved to colors.
type Tokens = BTreeMap<&'static str, Color>;

/// The locally maintained palettes and their terminal ANSI colors.
static LOCAL_PALETTES: LazyLock<BTreeMap<&'static str, PaletteTokens>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../local_palettes.json"))
        .expect("local_palettes.json is valid")
});

static LOCAL_ANSI: LazyLock<BTreeMap<&'static str, [&'static str; 16]>> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../local_ansi.json")).expect("local_ansi.json is valid")
});

static HERDR_PALETTES: LazyLock<BTreeMap<&'static str, PaletteTokens>> = LazyLock::new(|| {
    let mut palettes: BTreeMap<&'static str, PaletteTokens> =
        serde_json::from_str(include_str!("../herdr_palettes.json"))
            .expect("herdr_palettes.json is valid");
    palettes.extend(
        LOCAL_PALETTES
            .iter()
            .map(|(name, tokens)| (*name, tokens.clone())),
    );
    palettes.insert("monokai-pro", MONOKAI_PRO.tokens());
    palettes.insert("monokai-pro-light", MONOKAI_PRO_LIGHT.tokens());
    palettes
});

/// Resolves the light and dark system-appearance slots. "herdr" reads
/// config.toml at `path`; missing files use upstream defaults. A built-in name
/// selects that palette for both slots and ignores configuration. "terminal"
/// uses native defaults because there is no host terminal palette to inherit.
pub fn herdr_themes(path: impl AsRef<Path>, name: &str) -> Result<HerdrThemes, HerdrThemeError> {
    if name != "herdr" {
        let canonical =
            canonical_herdr_name(name).ok_or_else(|| HerdrThemeError::UnknownTheme {
                name: name.to_owned(),
            })?;
        let none = Overrides::new();
        return Ok(HerdrThemes {
            light: resolve_herdr(canonical, false, &none, &none, None),
            dark: resolve_herdr(canonical, true, &none, &none, None),
        });
    }
    let config = herdr_config(path.as_ref())?;
    let custom = herdr_overrides(config.theme.custom.as_ref())?;
    // Before palettes had a theme of their own, ui.accent chose the accent.
    let legacy = config
        .ui
        .accent
        .filter(|accent| *accent != "cyan" && !custom.contains_key("accent"));
    let manual = config.theme.name.as_deref().unwrap_or("catppuccin");
    let none = Overrides::new();
    if !config.theme.auto_switch {
        // One palette serves both system slots.
        let base = canonical_herdr_name(manual).unwrap_or("catppuccin");
        return Ok(HerdrThemes {
            light: resolve_herdr(base, false, &custom, &none, legacy.as_deref()),
            dark: resolve_herdr(base, true, &custom, &none, legacy.as_deref()),
        });
    }
    let (default_dark, default_light) =
        sibling_herdr_names(manual).unwrap_or(("catppuccin", "catppuccin-latte"));
    let dark_name = config
        .theme
        .dark_name
        .as_deref()
        .and_then(canonical_herdr_name)
        .unwrap_or(default_dark);
    let light_name = config
        .theme
        .light_name
        .as_deref()
        .and_then(canonical_herdr_name)
        .unwrap_or(default_light);
    let light_custom = herdr_mode_overrides(&config.theme.custom, "light")?;
    let dark_custom = herdr_mode_overrides(&config.theme.custom, "dark")?;
    Ok(HerdrThemes {
        light: resolve_herdr(light_name, false, &custom, &light_custom, legacy.as_deref()),
        dark: resolve_herdr(dark_name, true, &custom, &dark_custom, legacy.as_deref()),
    })
}

#[derive(Deserialize, Default)]
struct HerdrConfig {
    #[serde(default)]
    theme: ThemeSettings,
    #[serde(default)]
    ui: UiSettings,
}

#[derive(Deserialize, Default)]
struct ThemeSettings {
    name: Option<String>,
    #[serde(default)]
    auto_switch: bool,
    dark_name: Option<String>,
    light_name: Option<String>,
    custom: Option<toml::Table>,
}

#[derive(Deserialize, Default)]
struct UiSettings {
    accent: Option<String>,
}

/// Reads Herdr's config.toml. A missing file is the empty configuration.
fn herdr_config(path: &Path) -> Result<HerdrConfig, HerdrThemeError> {
    if path.as_os_str().is_empty() {
        return Ok(HerdrConfig::default());
    }
    let data = match std::fs::read(path) {
        Ok(data) => data,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(HerdrConfig::default()),
        Err(source) => return Err(HerdrThemeError::Read { source }),
    };
    toml::from_slice(&data).map_err(|source| HerdrThemeError::Parse { source })
}

/// The built-in theme a configuration names, whatever spelling it uses.
fn canonical_herdr_name(name: &str) -> Option<&'static str> {
    let name = name.to_lowercase().replace([' ', '_'], "-");
    Some(match name.as_str() {
        "catppuccin" | "catppuccin-mocha" => "catppuccin",
        "catppuccin-latte" | "latte" | "light" => "catppuccin-latte",
        "terminal" => "terminal",
        "tokyo-night" | "tokyonight" => "tokyo-night",
        "tokyo-night-day" | "tokyo-day" | "tokyonight-day" => "tokyo-night-day",
        "dracula" => "dracula",
        "nord" => "nord",
        "gruvbox" | "gruvbox-dark" => "gruvbox",
        "gruvbox-light" => "gruvbox-light",
        "one-dark" | "onedark" => "one-dark",
        "one-light" | "onelight" => "one-light",
        "solarized" | "solarized-dark" => "solarized",
        "solarized-light" => "solarized-light",
        "kanagawa" => "kanagawa",
        "kanagawa-lotus" | "lotus" => "kanagawa-lotus",
        "rose-pine" | "rosepine" => "rose-pine",
        "rose-pine-dawn" | "rosepine-dawn" | "dawn" => "rose-pine-dawn",
        "vesper" => "vesper",
        "monokai-pro" | "monokaipro" => "monokai-pro",
        "monokai-pro-light" | "monokaipro-light" => "monokai-pro-light",
        "everforest" | "everforest-dark" | "everforest-medium" => "everforest",
        "everforest-light" => "everforest-light",
        "flexoki" | "flexoki-dark" => "flexoki",
        "flexoki-light" => "flexoki-light",
        "ayu" | "ayu-dark" => "ayu",
        "ayu-light" => "ayu-light",
        _ => return None,
    })
}

/// The dark and the light theme of the family `name` belongs to; a theme that
/// is neither, and an unknown name, has none.
fn sibling_herdr_names(name: &str) -> Option<(&'static str, &'static str)> {
    Some(match canonical_herdr_name(name)? {
        "catppuccin" | "catppuccin-latte" => ("catppuccin", "catppuccin-latte"),
        "tokyo-night" | "tokyo-night-day" => ("tokyo-night", "tokyo-night-day"),
        "gruvbox" | "gruvbox-light" => ("gruvbox", "gruvbox-light"),
        "one-dark" | "one-light" => ("one-dark", "one-light"),
        "solarized" | "solarized-light" => ("solarized", "solarized-light"),
        "kanagawa" | "kanagawa-lotus" => ("kanagawa", "kanagawa-lotus"),
        "rose-pine" | "rose-pine-dawn" => ("rose-pine", "rose-pine-dawn"),
        "monokai-pro" | "monokai-pro-light" => ("monokai-pro", "monokai-pro-light"),
        "everforest" | "everforest-light" => ("everforest", "everforest-light"),
        "flexoki" | "flexoki-light" => ("flexoki", "flexoki-light"),
        "ayu" | "ayu-light" => ("ayu", "ayu-light"),
        single => (single, single),
    })
}

/// The colors a `[theme.custom]` table names; only its tokens count, so every
/// value must be a color string.
fn herdr_overrides(values: Option<&toml::Table>) -> Result<Overrides, HerdrThemeError> {
    let mut overrides = Overrides::new();
    let Some(values) = values else {
        return Ok(overrides);
    };
    for key in HERDR_PALETTES["catppuccin"].keys() {
        let Some(value) = values.get(*key) else {
            continue;
        };
        let toml::Value::String(color) = value else {
            return Err(HerdrThemeError::NotAColorString {
                key: (*key).to_owned(),
            });
        };
        overrides.insert(key, color.clone());
    }
    Ok(overrides)
}

/// The colors the light or the dark system appearance overrides, for a
/// `[theme.custom.light]` or `[theme.custom.dark]` table.
fn herdr_mode_overrides(
    custom: &Option<toml::Table>,
    mode: &str,
) -> Result<Overrides, HerdrThemeError> {
    let Some(value) = custom.as_ref().and_then(|custom| custom.get(mode)) else {
        return Ok(Overrides::new());
    };
    let toml::Value::Table(table) = value else {
        return Err(HerdrThemeError::NotATable {
            mode: mode.to_owned(),
        });
    };
    herdr_overrides(Some(table))
}

/// The tokens of the window's own palette, which a theme's "reset" keeps.
fn native_herdr_tokens(dark: bool) -> Tokens {
    let p = colors(dark);
    Tokens::from([
        ("accent", p.accent),
        ("panel_bg", p.shell),
        ("sidebar_bg", p.sidebar),
        ("active_row_bg", p.row_selected),
        ("selection_bg", p.selected),
        ("surface0", p.elevated),
        ("surface1", p.hover),
        ("surface_dim", p.content),
        ("overlay0", p.tertiary),
        ("overlay1", p.secondary),
        ("text", p.text),
        ("subtext0", p.secondary),
        ("mauve", p.working),
        ("green", p.success),
        ("yellow", p.working),
        ("red", p.danger),
        ("blue", p.accent),
        ("teal", p.success),
        ("peach", p.warning),
    ])
}

/// Resolves the built-in `name` for one system-appearance slot. The slot's
/// darkness, `slot_dark`, picks the native tokens a reset keeps; the theme's
/// own darkness follows the background it resolves. `custom` overrides tokens
/// for both appearances, `mode` for this slot alone, and `legacy` is an accent
/// chosen before themes had their own.
fn resolve_herdr(
    name: &str,
    slot_dark: bool,
    custom: &Overrides,
    mode: &Overrides,
    legacy: Option<&str>,
) -> HerdrTheme {
    if name == "terminal" && custom.is_empty() && mode.is_empty() && legacy.is_none() {
        return HerdrTheme {
            theme: native_theme(slot_dark, false),
            colors: colors(slot_dark),
            ansi: None,
        };
    }
    let native = native_herdr_tokens(slot_dark);
    let mut tokens = native.clone();
    if name != "terminal" {
        let palette = &HERDR_PALETTES[name];
        for (key, value) in palette {
            // Upstream Reset preserves the underlying background.
            let fallback = if *key == "sidebar_bg" {
                tokens["panel_bg"]
            } else {
                native[key]
            };
            tokens.insert(*key, parse_herdr_color(value, fallback));
        }
        // The order of the tokens must not affect the reset sidebar background.
        if palette
            .get("sidebar_bg")
            .is_some_and(|value| value == "reset")
        {
            tokens.insert("sidebar_bg", tokens["panel_bg"]);
        }
    }
    let apply = |tokens: &mut Tokens, key: &'static str, value: &str| {
        tokens.insert(key, parse_herdr_color(value, native[key]));
    };
    for (key, value) in custom {
        apply(&mut tokens, key, value);
    }
    if let Some(accent) = legacy {
        apply(&mut tokens, "accent", accent);
    }
    for (key, value) in mode {
        apply(&mut tokens, key, value);
    }
    if name != "terminal" {
        // A reset sidebar follows a custom panel background too.
        let mut sidebar = HERDR_PALETTES[name]
            .get("sidebar_bg")
            .map(|value| value.as_ref())
            .unwrap_or_default();
        if let Some(value) = custom.get("sidebar_bg") {
            sidebar = value;
        }
        if let Some(value) = mode.get("sidebar_bg") {
            sidebar = value;
        }
        if is_herdr_reset(sidebar) {
            tokens.insert("sidebar_bg", tokens["panel_bg"]);
        }
    }
    let dark = tokens["panel_bg"].luminance() < 0.5;
    let mut theme = native_theme(dark, false);
    let mut p: Palette = colors(dark);
    let panel = tokens["panel_bg"];
    p.shell = panel;
    p.top = panel;
    p.middle = panel;
    p.bottom = panel;
    p.sidebar = tokens["sidebar_bg"];
    p.sidebar_tint = tokens["sidebar_bg"];
    p.content = tokens["surface_dim"];
    p.grouped = tokens["surface_dim"];
    p.inset = tokens["surface0"];
    p.elevated = tokens["surface0"];
    p.hover = tokens["surface1"];
    p.pressed = tokens["surface0"];
    p.text = tokens["text"];
    p.secondary = tokens["subtext0"];
    p.tertiary = tokens["overlay0"];
    p.border = tokens["surface1"];
    p.control_border = tokens["overlay0"];
    p.disabled = tokens["overlay0"];
    p.selected = tokens["selection_bg"];
    p.row_selected = tokens["active_row_bg"];
    p.inactive_selected = tokens["active_row_bg"];
    p.accent = tokens["accent"];
    p.focus = tokens["accent"];
    p.working = tokens["yellow"];
    p.idle = tokens["green"];
    p.warning = tokens["peach"];
    p.danger = tokens["red"];
    p.success = tokens["green"];
    theme.background = p.shell;
    theme.surface = p.elevated;
    theme.surface_hover = p.hover;
    theme.surface_pressed = p.pressed;
    theme.border = p.control_border;
    theme.text = p.text;
    theme.text_muted = p.secondary;
    theme.accent = p.accent;
    theme.focus = p.focus;
    theme.accent_text = theme.accent.ink();
    theme.accent_hover = theme.accent.mix(theme.accent_text, 0.1);
    theme.accent_pressed = theme.accent.mix(theme.accent_text, 0.2);
    theme.selection = p.selected;
    theme.danger = p.danger;
    theme.warning = tokens["yellow"];
    theme.success = p.success;
    // Toasts and tooltips turn the theme over.
    theme.inverse = p.text;
    theme.inverse_text = p.shell;
    theme.scrollbar = tokens["overlay1"];
    let ansi = match name {
        "monokai-pro" => Some(MONOKAI_PRO.ansi()),
        "monokai-pro-light" => Some(MONOKAI_PRO_LIGHT.ansi()),
        _ => LOCAL_ANSI.get(name).map(|hexes| (*hexes).map(Color::hex)),
    };
    HerdrTheme {
        theme,
        colors: p,
        ansi,
    }
}

/// Whether a palette value asks to keep the native color it stands for.
fn is_herdr_reset(value: &str) -> bool {
    matches!(
        value.trim().to_lowercase().as_str(),
        "reset" | "default" | "none" | "transparent"
    )
}

/// Parses a color as upstream Herdr's configuration syntax writes it, falling
/// back to cyan for invalid input. Reset resolves against `fallback`, the
/// corresponding native token.
fn parse_herdr_color(value: &str, fallback: Color) -> Color {
    let value = value.trim().to_lowercase();
    if is_herdr_reset(&value) {
        return fallback;
    }
    if matches!(value.len(), 4 | 7)
        && let Ok(color) = Color::parse_hex(&value)
    {
        return color;
    }
    if let Some(channels) = value
        .strip_prefix("rgb(")
        .and_then(|value| value.strip_suffix(')'))
    {
        let mut channels = channels.split(',');
        let parsed = (
            channels.next().and_then(parse_channel),
            channels.next().and_then(parse_channel),
            channels.next().and_then(parse_channel),
        );
        if let (Some(r), Some(g), Some(b)) = parsed
            && channels.next().is_none()
        {
            return Color::rgb(r, g, b);
        }
    }
    herdr_ansi(&value).unwrap_or(CYAN)
}

/// What an invalid color resolves to.
const CYAN: Color = Color::hex("#008080");

/// One channel of an `rgb(r, g, b)` color: a decimal number from 0 to 255.
fn parse_channel(part: &str) -> Option<u8> {
    part.trim().parse().ok()
}

/// A named ANSI color, by the names Herdr's configuration accepts.
fn herdr_ansi(name: &str) -> Option<Color> {
    Some(match name {
        "black" => Color::hex("#000000"),
        "red" => Color::hex("#800000"),
        "green" => Color::hex("#008000"),
        "yellow" => Color::hex("#808000"),
        "blue" => Color::hex("#000080"),
        "magenta" | "purple" => Color::hex("#800080"),
        "cyan" => Color::hex("#008080"),
        "white" => Color::hex("#ffffff"),
        "gray" | "grey" => Color::hex("#c0c0c0"),
        "darkgray" | "darkgrey" => Color::hex("#808080"),
        "lightred" => Color::hex("#ff0000"),
        "lightgreen" => Color::hex("#00ff00"),
        "lightyellow" => Color::hex("#ffff00"),
        "lightblue" => Color::hex("#0000ff"),
        "lightmagenta" => Color::hex("#ff00ff"),
        "lightcyan" => Color::hex("#00ffff"),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use std::{
        fs,
        path::PathBuf,
        sync::atomic::{AtomicU64, Ordering},
        time::{SystemTime, UNIX_EPOCH},
    };

    use super::*;

    /// A private directory under the system's temp directory, removed when dropped.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "herdr-design-{}-{nanos}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        /// Writes Herdr's config.toml and returns the path of a temporary
        /// directory holding it.
        fn config(&self, content: &str) -> PathBuf {
            let path = self.0.join("config.toml");
            fs::write(&path, content).unwrap();
            path
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn sorted<'a>(names: impl IntoIterator<Item = &'a str>) -> Vec<&'a str> {
        let mut names: Vec<&str> = names.into_iter().collect();
        names.sort_unstable();
        names
    }

    #[test]
    fn herdr_auto_switch_and_override_precedence() {
        let dir = TempDir::new();
        let path = dir.config(
            r##"
[theme]
name = "tokyo-night"
auto_switch = true
[ui]
accent = "#123456"
[theme.custom]
text = "#778899"
[theme.custom.light]
accent = "#abcdef"
yellow = "#112233"
[theme.custom.dark]
sidebar_bg = "#456789"
"##,
        );
        let themes = herdr_themes(&path, "herdr").unwrap();
        assert!(
            !themes.light.theme.dark && themes.dark.theme.dark,
            "expected Tokyo Night light/dark siblings"
        );
        assert_eq!(
            (themes.light.theme.background, themes.dark.theme.background),
            (Color::hex("#e1e2e7"), Color::hex("#1a1b26")),
            "wrong sibling backgrounds"
        );
        assert_eq!(
            (themes.light.theme.accent, themes.dark.theme.accent),
            (Color::hex("#abcdef"), Color::hex("#123456")),
            "mode accent should override legacy ui.accent"
        );
        assert_eq!(
            (themes.light.theme.text, themes.dark.theme.text),
            (Color::hex("#778899"), Color::hex("#778899")),
            "global custom text must apply to both modes"
        );
        assert_eq!(
            (themes.light.colors.working, themes.dark.colors.sidebar),
            (Color::hex("#112233"), Color::hex("#456789")),
            "status and sidebar tokens were lost"
        );

        let path = dir.config(
            r##"
[theme]
auto_switch = true
[ui]
accent = "#123456"
[theme.custom]
accent = "#aabbcc"
[theme.custom.light]
accent = "#fedcba"
"##,
        );
        let themes = herdr_themes(&path, "herdr").unwrap();
        assert_eq!(
            (themes.light.theme.accent, themes.dark.theme.accent),
            (Color::hex("#fedcba"), Color::hex("#aabbcc")),
            "global custom accent must disable legacy ui.accent"
        );
    }

    #[test]
    fn herdr_fixed_palette_tracks_actual_appearance() {
        let dir = TempDir::new();
        let path = dir.config(
            r##"
[theme]
name = "nord"
[theme.custom]
accent = "#123456"
[theme.custom.light]
accent = "#abcdef"
"##,
        );
        let themes = herdr_themes(&path, "herdr").unwrap();
        assert!(
            themes.light.theme.dark && themes.dark.theme.dark,
            "fixed dark palette must stay dark in both system slots"
        );
        assert_eq!(
            themes.light, themes.dark,
            "manual theme should resolve identically in both slots"
        );
        assert_eq!(
            themes.light.theme.accent,
            Color::hex("#123456"),
            "mode overrides must not apply when auto_switch is off"
        );

        let themes = herdr_themes(&path, "catppuccin-latte").unwrap();
        assert!(
            !themes.light.theme.dark && !themes.dark.theme.dark,
            "explicit light palette must stay light in both system slots"
        );
        assert_eq!(
            themes.light.theme.accent,
            Color::hex("#1e66f5"),
            "explicit built-in must ignore config"
        );
    }

    #[test]
    fn herdr_monokai_auto_switch() {
        let dir = TempDir::new();
        for name in ["monokai-pro", "monokai-pro-light"] {
            let path = dir.config(&format!("[theme]\nname = \"{name}\"\nauto_switch = true\n"));
            let themes = herdr_themes(&path, "herdr").unwrap();
            assert!(
                !themes.light.theme.dark
                    && themes.dark.theme.dark
                    && themes.light.colors.content == Color::hex("#faf4f2")
                    && themes.dark.colors.content == Color::hex("#2d2a2e"),
                "Monokai Pro did not resolve its light/dark siblings"
            );
            assert!(
                themes.light.ansi.unwrap()[1] == Color::hex("#e14775")
                    && themes.dark.ansi.unwrap()[1] == Color::hex("#ff6188"),
                "Monokai Pro ANSI colors did not follow the system slot"
            );
        }
    }

    #[test]
    fn local_restrained_themes_follow_both_slots() {
        let dir = TempDir::new();
        for (name, light_bg, dark_bg, light_red, dark_red) in [
            ("everforest", "#fdf6e3", "#2d353b", "#f85552", "#e67e80"),
            ("flexoki", "#fffcf0", "#100f0f", "#d14d41", "#af3029"),
            ("ayu", "#f8f9fa", "#0d1017", "#f07171", "#e6495a"),
        ] {
            let path = dir.config(&format!("[theme]\nname = \"{name}\"\nauto_switch = true\n"));
            let themes = herdr_themes(&path, "herdr").unwrap();
            assert_eq!(
                (themes.light.theme.background, themes.dark.theme.background),
                (Color::hex(light_bg), Color::hex(dark_bg)),
                "{name}: wrong sibling backgrounds"
            );
            assert_eq!(
                (themes.light.ansi.unwrap()[1], themes.dark.ansi.unwrap()[1]),
                (Color::hex(light_red), Color::hex(dark_red)),
                "{name}: ANSI colors did not follow the system slot"
            );
        }
    }

    #[test]
    fn herdr_fallbacks_and_terminal_defaults() {
        let dir = TempDir::new();
        let path = dir.config(
            r##"
[theme]
auto_switch = true
dark_name = "invalid"
light_name = "invalid"
"##,
        );
        let themes = herdr_themes(&path, "herdr").unwrap();
        assert_eq!(
            (themes.light.theme.background, themes.dark.theme.background),
            (Color::hex("#eff1f5"), Color::hex("#181825")),
            "unknown config themes should use upstream appearance fallbacks"
        );

        // With no configuration at all, auto_switch is off and one palette serves both slots.
        let themes = herdr_themes(dir.0.join("missing.toml"), "herdr").unwrap();
        assert_eq!(
            (themes.light.theme.background, themes.dark.theme.background),
            (Color::hex("#181825"), Color::hex("#181825"))
        );
        let themes = herdr_themes("", "herdr").unwrap();
        assert_eq!(themes.light.theme.background, Color::hex("#181825"));

        let themes = herdr_themes(&path, "terminal").unwrap();
        assert!(
            themes.light.theme == native_theme(false, false)
                && themes.dark.theme == native_theme(true, false),
            "terminal should inherit native defaults"
        );
        assert!(
            themes.light.colors == colors(false) && themes.dark.colors == colors(true),
            "terminal design colors should use native defaults"
        );

        // A custom panel background becomes the shell.
        let themes = herdr_themes(
            dir.config("[theme.custom]\npanel_bg = \"#101010\"\n"),
            "herdr",
        )
        .unwrap();
        assert_eq!(themes.dark.theme.background, Color::hex("#101010"));
        // Overrides give even the terminal theme colors of its own.
        let themes = herdr_themes(
            dir.config("[theme]\nname = \"terminal\"\n[theme.custom]\naccent = \"#abcdef\"\n[ui]\naccent = \"#654321\"\n"),
            "herdr",
        )
        .unwrap();
        assert_eq!(
            (themes.light.theme.accent, themes.dark.theme.accent),
            (Color::hex("#abcdef"), Color::hex("#abcdef"))
        );
    }

    #[test]
    fn herdr_color_parsing() {
        let fallback = Color::hex("#123456");
        for value in ["reset", "default", "none", "transparent", " RESET ", "None"] {
            assert_eq!(parse_herdr_color(value, fallback), fallback, "{value}");
        }
        for (value, want) in [
            ("#aBc", Color::hex("#aabbcc")),
            ("#AABBCC", Color::hex("#aabbcc")),
            ("rgb(1, 2, 3)", Color::rgb(1, 2, 3)),
            ("RGB (255,0,128)", Color::hex("#008080")),
            ("purple", Color::hex("#800080")),
            ("not-a-color", Color::hex("#008080")),
            ("#12345678", Color::hex("#008080")),
            ("#1234567", Color::hex("#008080")),
            ("#ggg", Color::hex("#008080")),
            ("#abcd", Color::hex("#008080")),
            ("lightgray", Color::hex("#008080")),
            ("grey", Color::hex("#c0c0c0")),
            (" DARKGREY ", Color::hex("#808080")),
            ("cyan", Color::hex("#008080")),
            ("rgb(255, 255, 255)", Color::rgb(255, 255, 255)),
            ("rgb(256, 0, 0)", Color::hex("#008080")),
            ("rgb(-1, 0, 0)", Color::hex("#008080")),
            ("rgb(1, 2, 3, 4)", Color::hex("#008080")),
            ("rgb(1.0, 2, 3)", Color::hex("#008080")),
            ("rgb(1, 2)", Color::hex("#008080")),
            ("rgb()", Color::hex("#008080")),
        ] {
            assert_eq!(parse_herdr_color(value, fallback), want, "{value}");
        }
    }

    #[test]
    fn herdr_mode_slots_remain_independent_of_palette_darkness() {
        let dir = TempDir::new();
        let path = dir.config(
            r##"
[theme]
auto_switch = true
light_name = "catppuccin"
dark_name = "catppuccin-latte"
[theme.custom.light]
accent = "#123456"
[theme.custom.dark]
accent = "#abcdef"
"##,
        );
        let themes = herdr_themes(&path, "herdr").unwrap();
        assert!(
            themes.light.theme.dark && !themes.dark.theme.dark,
            "Dark must describe the palette background"
        );
        assert_eq!(
            (themes.light.theme.accent, themes.dark.theme.accent),
            (Color::hex("#123456"), Color::hex("#abcdef")),
            "mode custom must follow system slot rather than palette darkness"
        );
    }

    #[test]
    fn every_palette_writes_every_token() {
        let tokens: Vec<&str> = native_herdr_tokens(true).keys().copied().collect();
        for (name, palette) in HERDR_PALETTES.iter() {
            let keys: Vec<&str> = palette.keys().copied().collect();
            assert_eq!(keys, tokens, "{name}");
            for (key, value) in palette {
                assert!(
                    Color::parse_hex(value).is_ok()
                        || herdr_ansi(value).is_some()
                        || is_herdr_reset(value),
                    "{name}.{key} = {value}"
                );
            }
        }
        assert_eq!(
            sorted(HERDR_THEME_NAMES),
            sorted(HERDR_PALETTES.keys().copied())
        );
        assert_eq!(HERDR_PALETTES.len(), 26);
        for name in LOCAL_PALETTES.keys() {
            let ansi = LOCAL_ANSI.get(name);
            assert!(
                ansi.is_some_and(|hexes| hexes.iter().all(|hex| Color::parse_hex(hex).is_ok())),
                "{name}: missing or invalid ANSI palette"
            );
        }
    }

    #[test]
    fn every_built_in_theme_resolves_in_both_slots() {
        for name in herdr_theme_names() {
            let themes = herdr_themes("", name).unwrap();
            for (slot, resolved) in [("light", &themes.light), ("dark", &themes.dark)] {
                assert_eq!(
                    resolved.colors.shell, resolved.theme.background,
                    "{name} in the {slot} slot: the shell and the window background differ"
                );
                assert!(
                    resolved.theme.dark == (resolved.colors.shell.luminance() < 0.5),
                    "{name} in the {slot} slot: darkness does not follow the background"
                );
                // The palette's tokens reach the surface colors they stand for.
                assert_eq!(resolved.colors.accent, resolved.theme.accent, "{name}");
                assert_eq!(resolved.colors.focus, resolved.theme.focus, "{name}");
                assert_eq!(resolved.colors.elevated, resolved.theme.surface, "{name}");
                assert_eq!(resolved.colors.success, resolved.theme.success, "{name}");
                assert_eq!(resolved.colors.danger, resolved.theme.danger, "{name}");
                assert_eq!(
                    resolved.theme.border, resolved.colors.control_border,
                    "{name}"
                );
                // A text color reads on its accent.
                let contrast = |a: Color, b: Color| {
                    let (a, b) = (a.luminance(), b.luminance());
                    (a.max(b) + 0.05) / (a.min(b) + 0.05)
                };
                assert!(
                    contrast(resolved.theme.accent_text, resolved.theme.accent) >= 4.5,
                    "{name}"
                );
            }
        }
    }

    #[test]
    fn a_reset_sidebar_follows_the_panel() {
        let dir = TempDir::new();
        // Every upstream palette resets its sidebar to the panel's background.
        let themes = herdr_themes("", "catppuccin").unwrap();
        assert_eq!(themes.dark.colors.sidebar, themes.dark.colors.shell);
        assert_eq!(themes.dark.colors.sidebar_tint, themes.dark.colors.shell);

        let themes = herdr_themes(
            dir.config("[theme]\nname = \"catppuccin\"\n[theme.custom]\npanel_bg = \"#101010\"\n"),
            "herdr",
        )
        .unwrap();
        assert_eq!(themes.dark.colors.sidebar, Color::hex("#101010"));

        // Until a color of its own replaces it.
        let themes = herdr_themes(
            dir.config("[theme]\nname = \"catppuccin\"\n[theme.custom]\npanel_bg = \"#101010\"\nsidebar_bg = \"#202020\"\n"),
            "herdr",
        )
        .unwrap();
        assert_eq!(themes.dark.colors.sidebar, Color::hex("#202020"));
        assert_eq!(themes.dark.colors.shell, Color::hex("#101010"));
    }

    #[test]
    fn the_legacy_accent_yields_to_a_theme() {
        let dir = TempDir::new();
        let themes = herdr_themes(
            dir.config("[theme]\nname = \"nord\"\n[ui]\naccent = \"#123456\"\n"),
            "herdr",
        )
        .unwrap();
        assert_eq!(themes.dark.theme.accent, Color::hex("#123456"));
        // "cyan" was the default before palettes had their own accent.
        let themes = herdr_themes(
            dir.config("[theme]\nname = \"nord\"\n[ui]\naccent = \"cyan\"\n"),
            "herdr",
        )
        .unwrap();
        assert_eq!(themes.dark.theme.accent, Color::hex("#88c0d0"));
        // An explicit built-in ignores the configuration, the legacy accent included.
        let themes = herdr_themes(dir.config("[ui]\naccent = \"#123456\"\n"), "nord").unwrap();
        assert_eq!(themes.dark.theme.accent, Color::hex("#88c0d0"));
        // Herdr's own color names work there too.
        let themes = herdr_themes(dir.config("[ui]\naccent = \"purple\"\n"), "herdr").unwrap();
        assert_eq!(themes.dark.theme.accent, Color::hex("#800080"));
        assert_eq!(themes.dark.theme.accent_text, Color::hex("#ffffff"));
    }

    #[test]
    fn monokai_pro_terminal_colors() {
        let dark_ansi: [Color; 16] = [
            "#221f22", "#ff6188", "#a9dc76", "#ffd866", "#fc9867", "#ab9df2", "#78dce8", "#fcfcfa",
            "#727072", "#ff6188", "#a9dc76", "#ffd866", "#fc9867", "#ab9df2", "#78dce8", "#fcfcfa",
        ]
        .map(Color::hex);
        let light_ansi: [Color; 16] = [
            "#ede7e5", "#e14775", "#269d69", "#cc7a0a", "#e16032", "#7058be", "#1c8ca8", "#29242a",
            "#a59fa0", "#e14775", "#269d69", "#cc7a0a", "#e16032", "#7058be", "#1c8ca8", "#29242a",
        ]
        .map(Color::hex);
        for (name, background, foreground, sidebar, row, selection, dark, ansi) in [
            (
                "monokai-pro",
                "#2d2a2e",
                "#fcfcfa",
                "#221f22",
                "#3a373a",
                "#434144",
                true,
                dark_ansi,
            ),
            (
                "monokai-pro-light",
                "#faf4f2",
                "#29242a",
                "#ede7e5",
                "#d7d2d0",
                "#e5dfde",
                false,
                light_ansi,
            ),
        ] {
            let themes = herdr_themes("", name).unwrap();
            for resolved in [&themes.light, &themes.dark] {
                assert_eq!(resolved.theme.dark, dark, "{name}");
                assert_eq!(
                    resolved.colors.shell,
                    Color::hex(background),
                    "{name}: incorrect Monokai Pro surfaces"
                );
                assert_eq!(resolved.colors.sidebar, Color::hex(sidebar), "{name}");
                assert_eq!(resolved.colors.row_selected, Color::hex(row), "{name}");
                // The terminal takes the resolved canvas, text and selection.
                assert_eq!(
                    resolved.colors.content,
                    Color::hex(background),
                    "{name}: incorrect Monokai Pro terminal canvas"
                );
                assert_eq!(resolved.theme.text, Color::hex(foreground), "{name}");
                assert_eq!(resolved.theme.selection, Color::hex(selection), "{name}");
                assert_eq!(resolved.ansi, Some(ansi), "{name}");
            }
        }
        // Switching away from Monokai Pro leaves the terminal its own ANSI palette.
        let other = herdr_themes("", "gruvbox").unwrap();
        assert!(other.light.ansi.is_none() && other.dark.ansi.is_none());
        let themes = herdr_themes("", "gruvbox").unwrap();
        assert_eq!(themes.dark.theme.warning, Color::hex("#fabd2f"));
        assert_eq!(themes.dark.colors.warning, Color::hex("#fe8019"));
    }

    #[test]
    fn configurations_that_cannot_be_read_report_why() {
        let dir = TempDir::new();
        let error = herdr_themes("", "tokyonight-day ").unwrap_err().to_string();
        assert_eq!(error, "unknown Herdr theme \"tokyonight-day \"");

        // A directory stands where the file should be.
        let blocked = dir.0.join("blocked.toml");
        fs::create_dir(&blocked).unwrap();
        let error = herdr_themes(&blocked, "herdr").unwrap_err();
        assert!(matches!(error, HerdrThemeError::Read { .. }), "{error:?}");

        assert!(
            herdr_themes(dir.config("not toml ["), "herdr")
                .unwrap_err()
                .to_string()
                .starts_with("parse Herdr theme:"),
        );
        assert!(
            herdr_themes(dir.config("[theme]\nname = 1\n"), "herdr")
                .unwrap_err()
                .to_string()
                .starts_with("parse Herdr theme:"),
        );

        let error = herdr_themes(
            dir.config("[theme]\nauto_switch = true\n[theme.custom]\nlight = \"#abcdef\"\n"),
            "herdr",
        )
        .unwrap_err()
        .to_string();
        assert_eq!(error, "Herdr theme custom.light must be a table");

        let error = herdr_themes(dir.config("[theme.custom]\ntext = 1\n"), "herdr")
            .unwrap_err()
            .to_string();
        assert_eq!(error, "Herdr theme custom.text must be a color string");

        let error = herdr_themes(
            dir.config("[theme]\nauto_switch = true\n[theme.custom.dark]\nsidebar_bg = false\n"),
            "herdr",
        )
        .unwrap_err()
        .to_string();
        assert_eq!(
            error,
            "Herdr theme custom.sidebar_bg must be a color string"
        );

        // A token this version does not know is left alone, whatever its value.
        let themes = herdr_themes(
            dir.config("[theme.custom]\nfuture_token = 1\nunknown = { a = 2 }\n"),
            "herdr",
        )
        .unwrap();
        assert_eq!(themes.dark.theme.background, Color::hex("#181825"));
    }

    #[test]
    fn spellings_of_built_in_names() {
        for (name, canonical) in [
            ("Catppuccin", "catppuccin"),
            ("catppuccin mocha", "catppuccin"),
            ("Latte", "catppuccin-latte"),
            ("LIGHT", "catppuccin-latte"),
            ("tokyonight", "tokyo-night"),
            ("tokyo_day", "tokyo-night-day"),
            ("tokyonight-day", "tokyo-night-day"),
            ("Gruvbox Dark", "gruvbox"),
            ("onedark", "one-dark"),
            ("One_Light", "one-light"),
            ("solarized-dark", "solarized"),
            ("Lotus", "kanagawa-lotus"),
            ("rosepine", "rose-pine"),
            ("Rosepine-Dawn", "rose-pine-dawn"),
            ("dawn", "rose-pine-dawn"),
            ("monokaipro", "monokai-pro"),
            ("MonokaiPro-Light", "monokai-pro-light"),
            ("Everforest Dark", "everforest"),
            ("everforest_medium", "everforest"),
            ("Flexoki Light", "flexoki-light"),
            ("flexoki-dark", "flexoki"),
            ("Ayu Dark", "ayu"),
            ("ayu_light", "ayu-light"),
        ] {
            assert_eq!(canonical_herdr_name(name), Some(canonical), "{name}");
            let themes = herdr_themes("", name).unwrap();
            assert_eq!(
                themes.dark.theme.background,
                herdr_themes("", canonical).unwrap().dark.theme.background
            );
        }
        for name in [
            "",
            "catppuccino",
            "terminal-light",
            "dracula-light",
            "vesper-light",
            "nordic",
            "ayu-mirage",
            "everforest-hard",
        ] {
            assert_eq!(canonical_herdr_name(name), None, "{name}");
        }
        assert_eq!(sibling_herdr_names("vesper"), Some(("vesper", "vesper")));
        assert_eq!(sibling_herdr_names("unknown"), None);
    }

    #[test]
    fn upstream_palettes_keep_their_extracted_values() {
        // A sample of what herdr_palettes.json extracted from upstream Herdr.
        let catppuccin = &HERDR_PALETTES["catppuccin"];
        assert_eq!(catppuccin["accent"], "#89b4fa");
        assert_eq!(catppuccin["panel_bg"], "#181825");
        assert_eq!(catppuccin["sidebar_bg"], "reset");
        assert_eq!(catppuccin["text"], "#cdd6f4");
        assert_eq!(catppuccin["peach"], "#fab387");
        let terminal = &HERDR_PALETTES["terminal"];
        assert_eq!(terminal["accent"], "blue");
        assert_eq!(terminal["panel_bg"], "reset");
        assert_eq!(terminal["text"], "reset");
        assert_eq!(terminal["surface_dim"], "darkgray");
        assert_eq!(HERDR_PALETTES["vesper"]["panel_bg"], "#1a1a1a");
        assert_eq!(HERDR_PALETTES["rose-pine-dawn"]["surface1"], "#fffaf3");
        // The upstream palette names, in upstream's order, come before the local additions.
        assert_eq!(
            &herdr_theme_names()[18..],
            &[
                "monokai-pro",
                "monokai-pro-light",
                "everforest",
                "everforest-light",
                "flexoki",
                "flexoki-light",
                "ayu",
                "ayu-light",
            ]
        );
        assert_eq!(HERDR_PALETTES["monokai-pro"]["selection_bg"], "#434144");
        assert_eq!(HERDR_PALETTES["monokai-pro"]["active_row_bg"], "#3a373a");
        assert_eq!(
            HERDR_PALETTES["monokai-pro-light"]["selection_bg"],
            "#e5dfde"
        );
        assert_eq!(
            HERDR_PALETTES["monokai-pro-light"]["active_row_bg"],
            "#d7d2d0"
        );
        assert_eq!(HERDR_PALETTES["monokai-pro-light"]["sidebar_bg"], "#ede7e5");
    }
}
