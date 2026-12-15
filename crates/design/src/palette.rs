//! The window's semantic tokens.

use crate::color::Color;

/// The window's palette. Surfaces are neutral, as Apple's, so the behind-window
/// material carries the wallpaper's tint rather than fighting it. Semantic
/// accents use a muted Morandi palette, with darker light-mode foregrounds so
/// small status labels remain readable. Labels are white or black at an
/// opacity, as AppKit's label colors, so whatever they sit on reads through
/// them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    pub shell: Color,
    pub top: Color,
    pub middle: Color,
    pub bottom: Color,
    pub sidebar: Color,
    pub content: Color,
    pub inset: Color,
    pub text: Color,
    pub secondary: Color,
    pub tertiary: Color,
    pub border: Color,
    pub selected: Color,
    pub hover: Color,
    pub accent: Color,
    pub working: Color,
    pub idle: Color,
    pub warning: Color,
    pub danger: Color,
    pub success: Color,
    pub elevated: Color,
    pub control_border: Color,
    pub focus: Color,
    pub inactive_selected: Color,
    pub sidebar_tint: Color,
    pub content_shadow: Color,
    pub disabled: Color,
    pub pressed: Color,
    /// The selected sidebar row's wash: a neutral fill, as a Mac sidebar's,
    /// that the material under it tints.
    pub row_selected: Color,
    /// The hairline of light along a raised surface's top edge in dark mode,
    /// where a shadow alone does not lift it; light mode leaves it clear.
    pub highlight: Color,
    /// The opaque page a settings window's grouped cards sit on.
    pub grouped: Color,
}

/// The window's palette in an appearance.
pub fn colors(dark: bool) -> Palette {
    if dark {
        Palette {
            shell: Color::hex("#19191C"),
            top: Color::hex("#19191C"),
            middle: Color::hex("#19191C"),
            bottom: Color::hex("#161619"),
            sidebar: Color::hex("#19191C"),
            content: Color::hex("#121215"),
            inset: Color::hex("#FFFFFF0F"),
            text: Color::hex("#FFFFFFE0"),
            secondary: Color::hex("#FFFFFFA6"),
            tertiary: Color::hex("#FFFFFF85"),
            border: Color::hex("#FFFFFF14"),
            selected: Color::hex("#FFFFFF18"),
            hover: Color::hex("#FFFFFF0B"),
            accent: Color::hex("#A6BAC8"),
            working: Color::hex("#B8ACC6"),
            idle: Color::hex("#B0B1AB"),
            warning: Color::hex("#CEB58B"),
            danger: Color::hex("#D1A399"),
            success: Color::hex("#A8BCA5"),
            elevated: Color::hex("#222227"),
            control_border: Color::hex("#8E8E95"),
            focus: Color::hex("#A6BAC8"),
            inactive_selected: Color::hex("#FFFFFF12"),
            sidebar_tint: Color::hex("#12121526"),
            content_shadow: Color::hex("#00000066"),
            disabled: Color::hex("#6E6E75"),
            pressed: Color::hex("#FFFFFF1F"),
            row_selected: Color::hex("#FFFFFF14"),
            highlight: Color::hex("#FFFFFF12"),
            grouped: Color::hex("#161619"),
        }
    } else {
        Palette {
            shell: Color::hex("#F3F3F6"),
            top: Color::hex("#F3F3F6"),
            middle: Color::hex("#F3F3F6"),
            bottom: Color::hex("#EFEFF3"),
            sidebar: Color::hex("#F3F3F6"),
            content: Color::hex("#FAFAFC"),
            inset: Color::hex("#0000000A"),
            text: Color::hex("#000000DE"),
            secondary: Color::hex("#000000A8"),
            tertiary: Color::hex("#0000008F"),
            border: Color::hex("#00000014"),
            selected: Color::hex("#0000000F"),
            hover: Color::hex("#00000008"),
            accent: Color::hex("#476276"),
            working: Color::hex("#655570"),
            idle: Color::hex("#5D5E5A"),
            warning: Color::hex("#684F2F"),
            danger: Color::hex("#825048"),
            success: Color::hex("#486354"),
            elevated: Color::hex("#FFFFFF"),
            control_border: Color::hex("#76767D"),
            focus: Color::hex("#476276"),
            inactive_selected: Color::hex("#0000000D"),
            sidebar_tint: Color::hex("#F3F3F640"),
            content_shadow: Color::hex("#00000014"),
            disabled: Color::hex("#8E8E94"),
            pressed: Color::hex("#00000015"),
            row_selected: Color::hex("#00000011"),
            highlight: Color::hex("#FFFFFF00"),
            grouped: Color::hex("#F3F3F6"),
        }
    }
}

/// The window's palette while it is shown: an inactive window draws its
/// selection fainter, and one with increased contrast outlines controls with
/// the control border instead of the decorative one.
pub fn window_colors(dark: bool, high_contrast: bool, inactive: bool) -> Palette {
    let mut palette = colors(dark);
    if inactive {
        palette.selected = palette.inactive_selected;
    }
    if high_contrast {
        palette.border = palette.control_border;
    }
    palette
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{color::over, theme::native_theme};

    /// The WCAG contrast ratio of two colors.
    fn contrast(a: Color, b: Color) -> f64 {
        let (a, b) = (a.luminance(), b.luminance());
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn window_palette_inactive_and_contrast() {
        for dark in [false, true] {
            let normal = window_colors(dark, false, false);
            let inactive = window_colors(dark, false, true);
            assert_ne!(
                inactive.selected, normal.selected,
                "inactive selection has no distinct surface"
            );
            assert_eq!(
                (inactive.text, inactive.secondary),
                (normal.text, normal.secondary),
                "inactive window dims text"
            );
            let high = window_colors(dark, true, false);
            assert!(
                high.border == high.control_border && high.border != normal.border,
                "increased contrast retains decorative border"
            );
            assert_eq!(high.focus.a, 255, "focus ring must be opaque");

            let theme = native_theme(dark, true);
            assert!(
                theme.focus == high.focus
                    && theme.border == high.control_border
                    && theme.font_family.is_empty()
                    && theme.font_size == 13.0,
                "native controls ignore design/system font"
            );
            assert_eq!(theme.dark, dark);
        }
    }

    #[test]
    fn shell_tint_does_not_fade_content_tokens() {
        for dark in [false, true] {
            let p = colors(dark);
            assert!(
                p.content.a == 255 && p.elevated.a == 255 && p.grouped.a == 255,
                "content surfaces lost opacity"
            );
            assert!(
                p.sidebar_tint.a != 255 && p.sidebar.a == 255,
                "sidebar tint/fallback not distinguished"
            );
            assert_eq!(p.focus, p.accent, "focus must use action accent");
        }
    }

    #[test]
    fn native_theme_takes_its_colors_from_the_palette() {
        for dark in [false, true] {
            let p = colors(dark);
            let theme = native_theme(dark, false);
            assert_eq!(theme.background, p.shell);
            assert_eq!(theme.surface, p.elevated);
            assert_eq!(theme.surface_hover, p.hover);
            assert_eq!(theme.surface_pressed, p.pressed);
            assert_eq!(theme.border, p.control_border);
            assert_eq!(theme.text, p.text);
            assert_eq!(theme.text_muted, p.secondary);
            assert_eq!(theme.accent, p.accent);
            assert_eq!(theme.focus, p.focus);
            assert_eq!(
                (theme.danger, theme.warning, theme.success),
                (p.danger, p.warning, p.success)
            );
            assert_eq!(theme.radius, 6.0);
            assert_eq!(theme.spacing, 4.0);
            // An unset inverse leaves tooltips and toasts the theme turned over.
            assert_eq!(theme.inverse(), (p.text, p.shell));
            assert_eq!(theme.space(2.0), 8.0);
            assert_eq!(theme.rem(1.5), 19.5);
        }
        // Primary actions stay one family on each side of the appearance.
        assert_eq!(
            native_theme(false, false).accent_text,
            Color::hex("#FFFFFF")
        );
        assert_eq!(native_theme(true, false).accent_text, Color::hex("#24323C"));
        assert_eq!(native_theme(false, false).selection, Color::hex("#E2E9ED"));
        assert_eq!(native_theme(true, false).selection, Color::hex("#3B4A54"));
    }

    // Labels are translucent, as AppKit's: on every opaque surface they still
    // read at WCAG AA, and each level steps back from the one before.
    #[test]
    fn labels_read_on_every_surface() {
        for dark in [false, true] {
            let p = colors(dark);
            for bg in [p.content, p.elevated, p.grouped, p.shell] {
                let mut previous = 22.0;
                for label in [p.text, p.secondary, p.tertiary] {
                    let ratio = contrast(over(label, bg), bg);
                    assert!(
                        (4.5..previous).contains(&ratio),
                        "dark={dark} label {label:?} on {bg:?}: contrast {ratio:.2}"
                    );
                    previous = ratio;
                }
            }
        }
    }

    #[test]
    fn over_composites_opaque() {
        let got = over(Color::hex("#FFFFFF80"), Color::hex("#000000"));
        assert_eq!(got.a, 255);
        assert!((127..=129).contains(&got.r), "over = {got:?}");
        assert_eq!(
            got,
            Color {
                r: got.r,
                g: got.r,
                b: got.r,
                a: 255
            }
        );
        let solid = Color::hex("#123456");
        assert_eq!(
            over(solid, Color::hex("#FFFFFF")),
            solid,
            "an opaque label changed over its background"
        );
    }

    // Muted hues still need readable small text, including on selected rows
    // and tinted attention chips rather than only on a white/black canvas.
    #[test]
    fn semantic_colors_remain_readable() {
        for dark in [false, true] {
            let p = colors(dark);
            let semantics = [
                ("accent", p.accent),
                ("working", p.working),
                ("idle", p.idle),
                ("warning", p.warning),
                ("danger", p.danger),
                ("success", p.success),
            ];
            let surfaces = [
                p.content,
                p.elevated,
                p.grouped,
                p.shell,
                over(p.row_selected, p.sidebar),
                over(p.selected, p.shell),
                over(p.hover, p.sidebar),
            ];
            for (name, color) in semantics {
                for bg in surfaces {
                    let ratio = contrast(color, bg);
                    assert!(
                        ratio >= 4.5,
                        "dark={dark} {name} on {bg:?}: contrast {ratio:.2} < 4.5"
                    );
                }
            }
            for alpha in [0.14, 0.18, 0.22] {
                let bg = over(p.warning.alpha(alpha), p.sidebar);
                let ratio = contrast(p.warning, bg);
                assert!(
                    ratio >= 4.5,
                    "dark={dark} warning chip alpha={alpha:.2}: contrast {ratio:.2} < 4.5"
                );
            }
            let theme = native_theme(dark, false);
            for bg in [theme.accent, theme.accent_hover, theme.accent_pressed] {
                let ratio = contrast(theme.accent_text, bg);
                assert!(
                    ratio >= 4.5,
                    "dark={dark} primary action: contrast {ratio:.2} < 4.5"
                );
            }
        }
    }
}
