use alacritty_terminal::{
    term::color::Colors,
    vte::ansi::{Color as AnsiColor, NamedColor},
};
use herdr_design::{Color, HerdrTheme, Theme};

const DARK_ANSI_HEX: [u32; 16] = [
    0x1f2229, 0xf07178, 0x9ece6a, 0xe0af68, 0x7aa2f7, 0xbb9af7, 0x7dcfff, 0xc0caf5, 0x565f89,
    0xf7768e, 0xb9f27c, 0xff9e64, 0x7da6ff, 0xd0a9f5, 0x89ddff, 0xe6edf3,
];

const LIGHT_ANSI_HEX: [u32; 16] = [
    0x1d1f23, 0xc53030, 0x267347, 0xa16207, 0x1d5fa7, 0x7c3aed, 0x0f766e, 0x4b5563, 0x525866,
    0xdc2626, 0x15803d, 0xb45309, 0x2563eb, 0x9333ea, 0x0d9488, 0x111827,
];

#[derive(Clone)]
pub struct TerminalColors {
    pub theme: Theme,
    pub ansi: [Color; 16],
}
impl TerminalColors {
    pub fn new(theme: Theme) -> Self {
        let palette = if theme.dark {
            DARK_ANSI_HEX
        } else {
            LIGHT_ANSI_HEX
        };
        let ansi = palette.map(|c| Color::rgb((c >> 16) as u8, (c >> 8) as u8, c as u8));
        Self { theme, ansi }
    }
    pub fn from_herdr(theme: &HerdrTheme) -> Self {
        let mut inner = theme.theme.clone();
        inner.background = theme.colors.content;
        let mut colors = Self::new(inner);
        if let Some(ansi) = theme.ansi {
            colors.ansi = ansi;
        }
        colors
    }
    pub fn resolve(&self, color: AnsiColor, dynamic: &Colors) -> Color {
        let index = match color {
            AnsiColor::Spec(rgb) => return Color::rgb(rgb.r, rgb.g, rgb.b),
            AnsiColor::Indexed(i) => i as usize,
            AnsiColor::Named(n) => n as usize,
        };
        if let Some(rgb) = dynamic[index] {
            return Color::rgb(rgb.r, rgb.g, rgb.b);
        }
        match index {
            0..=15 => self.ansi[index],
            16..=231 => {
                let n = index - 16;
                let v = |v: usize| if v == 0 { 0 } else { (55 + 40 * v) as u8 };
                Color::rgb(v(n / 36), v(n / 6 % 6), v(n % 6))
            }
            232..=255 => {
                let v = (8 + (index - 232) * 10) as u8;
                Color::rgb(v, v, v)
            }
            257 => self.theme.background,
            258 => self.theme.text,
            259..=266 => self.ansi[index - 259].mix(self.theme.background, 0.5),
            268 => self.theme.text.mix(self.theme.background, 0.5),
            _ => self.theme.text,
        }
    }
    pub fn default_color(&self, color: NamedColor, dynamic: &Colors) -> Color {
        self.resolve(AnsiColor::Named(color), dynamic)
    }
}

pub fn contrast(a: Color, b: Color) -> f64 {
    let (a, b) = (a.luminance(), b.luminance());
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// Finds the smallest sRGB adjustment that meets the requested ratio. If the
/// requested contrast is impossible, use whichever endpoint is most legible.
pub fn ensure_contrast(fg: Color, bg: Color, minimum: f32) -> Color {
    let minimum = if minimum.is_finite() {
        minimum.clamp(1.0, 21.0) as f64
    } else {
        1.0
    };
    if contrast(fg, bg) >= minimum {
        return fg;
    }
    let black = Color::rgb(0, 0, 0);
    let white = Color::rgb(255, 255, 255);
    let target = if contrast(black, bg) > contrast(white, bg) {
        black
    } else {
        white
    };
    if contrast(target, bg) < minimum {
        return target;
    }
    let (mut lo, mut hi) = (0.0, 1.0);
    for _ in 0..16 {
        let mid = (lo + hi) / 2.0;
        if contrast(fg.mix(target, mid), bg) >= minimum {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    fg.mix(target, hi)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn contrast_works_on_light_dark_and_impossible_backgrounds() {
        for bg in [
            Color::hex("#101010"),
            Color::hex("#eeeeee"),
            Color::hex("#808080"),
        ] {
            assert!(contrast(ensure_contrast(bg, bg, 4.5), bg) >= 4.5);
        }
        assert_eq!(contrast(Color::hex("#fff"), Color::hex("#000")), 21.0);
        let fg = Color::hex("#aaa");
        let bg = Color::hex("#000");
        assert_eq!(ensure_contrast(fg, bg, 1.0), fg);
        assert_eq!(ensure_contrast(fg, bg, 4.5), fg);
        assert_eq!(ensure_contrast(bg, Color::hex("#888"), 21.0), bg);
    }

    #[test]
    fn light_and_dark_ansi_palettes_and_from_herdr_background() {
        let light = HerdrTheme {
            theme: herdr_design::native_theme(false, false),
            colors: herdr_design::colors(false),
            ansi: None,
        };
        let dark = HerdrTheme {
            theme: herdr_design::native_theme(true, false),
            colors: herdr_design::colors(true),
            ansi: None,
        };
        let tc_light = TerminalColors::from_herdr(&light);
        let tc_dark = TerminalColors::from_herdr(&dark);
        assert_eq!(tc_light.theme.background, light.colors.content);
        assert_eq!(tc_dark.theme.background, dark.colors.content);
        assert_ne!(tc_light.ansi[2], tc_dark.ansi[2]);
    }
}
