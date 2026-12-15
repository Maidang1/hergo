//! Keeping gpui-component's widgets on the design's colors.

use std::rc::Rc;

use gpui::{App, SharedString};
use gpui_component::{ThemeConfig, ThemeMode};

use crate::{Color, HerdrTheme, HerdrThemes, native_theme, over, palette::window_colors};

/// What a resolved theme is called in gpui-component, in each appearance.
const LIGHT_NAME: &str = "Hergo Light";
const DARK_NAME: &str = "Hergo Dark";

impl HerdrTheme {
    /// The window's own palette in an appearance, as the "terminal" theme
    /// keeps it when nothing overrides it.
    pub fn native(dark: bool, high_contrast: bool) -> Self {
        HerdrTheme {
            theme: native_theme(dark, high_contrast),
            colors: window_colors(dark, high_contrast, false),
            ansi: None,
        }
    }

    /// This appearance as a theme file for gpui-component's widgets, which
    /// gives every one of its colors a name.
    ///
    /// The design names the colors that matter to the window; the toolkit
    /// derives the rest of its own from them, as a hover of a danger button
    /// from the danger color.
    pub fn theme_config(&self) -> ThemeConfig {
        let p = &self.colors;
        let t = &self.theme;
        // The palette's fills are translucent, over whatever they sit on.
        // The toolkit mixes its own fills, so it takes them as the solid
        // colors they show as over the shell.
        let inset = over(p.inset, p.shell);
        let css = |color: Color| SharedString::from(color.to_css());
        let mut config = ThemeConfig::default();
        config.name = if t.dark { DARK_NAME } else { LIGHT_NAME }.into();
        config.mode = if t.dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        };
        config.font_size = Some(t.font_size);
        config.font_family = (!t.font_family.is_empty()).then(|| t.font_family.clone().into());
        config.radius = Some(t.radius.max(0.0) as usize);
        let colors = &mut config.colors;
        // Surfaces, and the text on them.
        colors.background = Some(css(p.shell));
        colors.foreground = Some(css(t.text));
        colors.popover = Some(css(t.surface));
        colors.popover_foreground = Some(css(t.text));
        colors.muted = Some(css(inset));
        colors.muted_foreground = Some(css(t.text_muted));
        colors.secondary = Some(css(inset));
        colors.secondary_foreground = Some(css(t.text));
        colors.secondary_hover = Some(css(over(p.hover, inset)));
        colors.secondary_active = Some(css(over(p.pressed, inset)));
        colors.accent = Some(css(p.hover));
        colors.accent_foreground = Some(css(t.text));
        // Outlines follow the widget theme: a control's own, and the
        // decorative hairlines between panels.
        colors.border = Some(css(t.border));
        colors.input = Some(css(t.border));
        colors.list = Some(css(p.shell));
        colors.list_active = Some(css(p.row_selected));
        colors.list_hover = Some(css(p.hover));
        colors.sidebar = Some(css(p.sidebar));
        colors.sidebar_foreground = Some(css(t.text));
        colors.sidebar_border = Some(css(p.border));
        colors.sidebar_accent = Some(css(p.row_selected));
        colors.sidebar_accent_foreground = Some(css(t.text));
        colors.title_bar = Some(css(p.top));
        colors.title_bar_border = Some(css(p.border));
        colors.status_bar = Some(css(p.bottom));
        // The action accent.
        colors.primary = Some(css(t.accent));
        colors.primary_foreground = Some(css(t.accent_text));
        colors.primary_hover = Some(css(t.accent_hover));
        colors.primary_active = Some(css(t.accent_pressed));
        colors.ring = Some(css(t.focus));
        colors.caret = Some(css(t.text));
        colors.link = Some(css(t.accent));
        colors.link_hover = Some(css(t.accent_hover));
        colors.link_active = Some(css(t.accent_pressed));
        colors.selection = Some(css(t.selection));
        colors.list_highlight_foreground = Some(css(t.accent));
        colors.scrollbar_thumb = Some(css(t.scrollbar));
        // The palette's danger, warning and success colors read as text, so
        // the toolkit draws a button of each as their tint with their color
        // for text, and needs the ink that reads on them for where it fills
        // with them.
        colors.danger = Some(css(t.danger));
        colors.danger_foreground = Some(css(t.danger.ink()));
        colors.warning = Some(css(t.warning));
        colors.warning_foreground = Some(css(t.warning.ink()));
        colors.success = Some(css(t.success));
        colors.success_foreground = Some(css(t.success.ink()));
        colors.info = Some(css(p.accent));
        colors.info_foreground = Some(css(t.accent_text));
        config
    }
}

impl HerdrThemes {
    /// Both appearances of the window's own palette.
    pub fn native(high_contrast: bool) -> Self {
        HerdrThemes {
            light: HerdrTheme::native(false, high_contrast),
            dark: HerdrTheme::native(true, high_contrast),
        }
    }

    /// Makes gpui-component's widgets take both appearances' colors, each in
    /// its own mode, while the window keeps the appearance it shows. A later
    /// appearance change through `Theme::change` or
    /// `Theme::sync_system_appearance` then shows the other unchanged.
    ///
    /// Call it after `gpui_component::init`.
    pub fn sync_to(&self, cx: &mut App) {
        let light = Rc::new(self.light.theme_config());
        let dark = Rc::new(self.dark.theme_config());
        gpui_component::Theme::update(cx, |theme| {
            // Loading the appearance the window shows now; the other waits
            // for the window to change to it.
            theme.apply_config(if theme.is_dark() { &dark } else { &light });
            theme.light_theme = light;
            theme.dark_theme = dark;
        });
    }
}

#[cfg(test)]
mod tests {
    use gpui::Hsla;
    use gpui_component::{Theme, ThemeMode};

    use super::*;
    use crate::{Color, herdr_themes};

    fn shown(color: Color) -> Hsla {
        color.to_hsla()
    }

    /// The theme as gpui-component resolves it, without a window: the same
    /// resolution `sync_to` reaches through `Theme::update`.
    fn resolved(themes: &HerdrThemes) -> (Theme, Theme) {
        let light = themes.light.theme_config();
        let dark = themes.dark.theme_config();
        let mut light_theme = Theme::default();
        light_theme.apply_config(&Rc::new(light));
        let mut dark_theme = Theme::default();
        dark_theme.apply_config(&Rc::new(dark));
        (light_theme, dark_theme)
    }

    #[test]
    fn the_native_palette_reaches_the_widgets() {
        let (light, dark) = resolved(&HerdrThemes::native(false));
        let p = window_colors(false, false, false);
        let t = native_theme(false, false);
        assert_eq!(light.mode, ThemeMode::Light);
        assert_eq!(light.background, shown(p.shell));
        assert_eq!(light.foreground, shown(t.text));
        assert_eq!(light.muted_foreground, shown(t.text_muted));
        assert_eq!(light.border, shown(t.border));
        assert_eq!(light.input, shown(t.border));
        assert_eq!(light.primary, shown(t.accent));
        assert_eq!(light.primary_foreground, shown(t.accent_text));
        assert_eq!(light.primary_hover, shown(t.accent_hover));
        assert_eq!(light.primary_active, shown(t.accent_pressed));
        assert_eq!(light.ring, shown(t.focus));
        assert_eq!(light.selection, shown(t.selection));
        assert_eq!(light.sidebar, shown(p.sidebar));
        assert_eq!(light.sidebar_accent, shown(p.row_selected));
        assert_eq!(light.list_active, shown(p.row_selected));
        assert_eq!(light.list_hover, shown(p.hover));
        assert_eq!(light.title_bar, shown(p.top));
        assert_eq!(light.status_bar, shown(p.bottom));
        assert_eq!(light.popover, shown(t.surface));
        assert_eq!(light.scrollbar_thumb, shown(t.scrollbar));
        assert_eq!(light.danger, shown(t.danger));
        assert_eq!(light.danger_foreground, Color::hex("#ffffff").to_hsla());
        // The toolkit's own colors follow from these.
        assert_eq!(light.button_primary, light.primary);
        assert_eq!(light.button_primary_foreground, light.primary_foreground);
        assert_eq!(light.button_danger_foreground, light.danger);
        assert_eq!(light.link, light.primary);
        assert_eq!(light.slider_thumb, light.primary_foreground);

        assert_eq!(dark.mode, ThemeMode::Dark);
        assert_eq!(
            dark.background,
            shown(window_colors(true, false, false).shell)
        );
        assert_eq!(dark.primary, shown(native_theme(true, false).accent));
        assert_eq!(dark.primary_foreground, shown(Color::hex("#24323c")));
        assert_eq!(dark.danger_foreground, Color::hex("#000000").to_hsla());
    }

    /// Writes Herdr's config.toml for one test and returns its path.
    fn config(text: &str) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!(
            "herdr-design-sync-{}-{}.toml",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::write(&path, text).unwrap();
        path
    }

    #[test]
    fn a_herdr_palette_replaces_the_native_colors() {
        // An explicit palette fills both system slots with itself.
        let themes = herdr_themes("", "tokyo-night").unwrap();
        let (light, dark) = resolved(&themes);
        assert_eq!(light.background, dark.background);
        assert_eq!(dark.background, shown(Color::hex("#1a1b26")));
        assert_eq!(dark.primary, shown(Color::hex("#7aa2f7")));
        assert_eq!(dark.sidebar, shown(Color::hex("#1a1b26")));
        assert_eq!(dark.sidebar_accent, shown(Color::hex("#232636")));
        assert_eq!(
            dark.list_active.alpha(1.0),
            shown(Color::hex("#232636")).alpha(1.0)
        );

        // Following Herdr's configuration gives each slot its sibling.
        let path = config("[theme]\nname = \"tokyo-night\"\nauto_switch = true\n");
        let themes = herdr_themes(&path, "herdr").unwrap();
        std::fs::remove_file(&path).unwrap();
        let (light, dark) = resolved(&themes);
        assert_eq!(
            light.background,
            shown(Color::hex("#e1e2e7")),
            "the light slot follows the palette's light sibling"
        );
        assert_eq!(dark.background, shown(Color::hex("#1a1b26")));
        // A config knows its mode and the metrics of the design.
        assert_eq!(themes.dark.theme_config().mode, ThemeMode::Dark);
        assert_eq!(themes.dark.theme_config().name, "Hergo Dark");
        assert_eq!(themes.light.theme_config().name, "Hergo Light");
        let config = themes.light.theme_config();
        assert_eq!(config.radius, Some(6));
        assert_eq!(config.font_size, Some(13.0));
        assert_eq!(config.font_family, None);

        // A theme naming its own font passes it on.
        let mut themed = HerdrTheme::native(false, false);
        themed.theme.font_family = "Inter".into();
        assert_eq!(themed.theme_config().font_family.as_deref(), Some("Inter"));
    }

    #[test]
    fn the_widget_colors_read_on_what_they_fill() {
        // The accent's text on the accent, the ink on each semantic color and
        // text on the background, for the native palette and Herdr's.
        let native = HerdrThemes::native(false);
        let catppuccin = herdr_themes("", "catppuccin").unwrap();
        let gruvbox_light = herdr_themes("", "gruvbox-light").unwrap();
        for themes in [&native, &catppuccin, &gruvbox_light] {
            let (light, dark) = resolved(themes);
            for theme in [&light, &dark] {
                let name = theme.theme_name();
                let ink = color(theme.primary_foreground);
                assert!(contrast(ink, color(theme.primary)) >= 4.5, "{name}");
                for (fill, on) in [
                    (theme.danger, theme.danger_foreground),
                    (theme.warning, theme.warning_foreground),
                    (theme.success, theme.success_foreground),
                ] {
                    assert!(contrast(color(on), color(fill)) >= 4.5, "{name}");
                }
                assert!(
                    contrast(color(theme.foreground), color(theme.background)) >= 4.5,
                    "{name}"
                );
            }
        }
        // Hovering and pressing the native accent keeps its text readable.
        let (light, dark) = resolved(&native);
        for theme in [&light, &dark] {
            let ink = color(theme.primary_foreground);
            assert!(contrast(ink, color(theme.primary_hover)) >= 4.5);
            assert!(contrast(ink, color(theme.primary_active)) >= 4.5);
        }
    }

    /// A theme color, back in the design's byte form.
    fn color(hsla: Hsla) -> Color {
        let rgba = gpui::Rgba::from(hsla);
        let byte = |channel: f32| (channel * 255.0).round() as u8;
        Color {
            r: byte(rgba.r),
            g: byte(rgba.g),
            b: byte(rgba.b),
            a: byte(rgba.a),
        }
    }

    /// The WCAG contrast ratio of two colors.
    fn contrast(a: Color, b: Color) -> f64 {
        let (a, b) = (a.luminance(), b.luminance());
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }
}
