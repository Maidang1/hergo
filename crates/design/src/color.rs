//! The colors design tokens are written in.

use std::fmt;

use gpui::{Hsla, Rgba};

/// A color with straight (not premultiplied) alpha. R, G, B and A are its sRGB
/// value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

/// [`Color::parse_hex`] found something other than a hex color.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParseColorError;

impl fmt::Display for ParseColorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("invalid color: expected #rgb, #rgba, #rrggbb or #rrggbbaa")
    }
}

impl std::error::Error for ParseColorError {}

fn alpha_byte(alpha: f32) -> u8 {
    if alpha <= 0.0 {
        0
    } else if alpha >= 1.0 {
        255
    } else {
        (alpha * 255.0 + 0.5) as u8
    }
}

impl Color {
    /// The color of nothing.
    pub const TRANSPARENT: Color = Color {
        r: 0,
        g: 0,
        b: 0,
        a: 0,
    };

    /// An opaque color.
    pub const fn rgb(r: u8, g: u8, b: u8) -> Color {
        Color { r, g, b, a: 255 }
    }

    /// Parses "#rgb", "#rgba", "#rrggbb" or "#rrggbbaa". It panics on other
    /// input, which is a mistake in the program; a color it builds in a
    /// constant is therefore checked at compile time.
    pub const fn hex(text: &str) -> Color {
        match Color::parse_hex(text) {
            Ok(color) => color,
            // A constant function cannot format its panic message; the
            // error points at the literal.
            Err(_) => panic!("invalid color: expected #rgb, #rgba, #rrggbb or #rrggbbaa"),
        }
    }

    /// Parses "#rgb", "#rgba", "#rrggbb" or "#rrggbbaa".
    pub const fn parse_hex(text: &str) -> Result<Color, ParseColorError> {
        let digits = text.as_bytes();
        if digits.is_empty() || digits[0] != b'#' {
            return Err(ParseColorError);
        }
        // One to eight digits follow the `#`.
        if digits.len() < 2 || digits.len() > 9 {
            return Err(ParseColorError);
        }
        let mut values = [0u8; 8];
        let mut index = 1;
        while index < digits.len() {
            values[index - 1] = match digits[index] {
                byte @ b'0'..=b'9' => byte - b'0',
                byte @ b'a'..=b'f' => byte - b'a' + 10,
                byte @ b'A'..=b'F' => byte - b'A' + 10,
                _ => return Err(ParseColorError),
            };
            index += 1;
        }
        // #rgb and #rgba double each digit.
        let (r, g, b, a) = match digits.len() {
            4 => (values[0] * 17, values[1] * 17, values[2] * 17, 255),
            5 => (
                values[0] * 17,
                values[1] * 17,
                values[2] * 17,
                values[3] * 17,
            ),
            7 => (
                values[0] << 4 | values[1],
                values[2] << 4 | values[3],
                values[4] << 4 | values[5],
                255,
            ),
            9 => (
                values[0] << 4 | values[1],
                values[2] << 4 | values[3],
                values[4] << 4 | values[5],
                values[6] << 4 | values[7],
            ),
            _ => return Err(ParseColorError),
        };
        Ok(Color { r, g, b, a })
    }

    /// The color with its alpha multiplied by `alpha`.
    pub fn alpha(self, alpha: f32) -> Color {
        Color {
            a: alpha_byte(self.a as f32 / 255.0 * alpha),
            ..self
        }
    }

    /// The color `t` of the way from this one to `other`.
    pub fn mix(self, other: Color, t: f32) -> Color {
        let t = t.clamp(0.0, 1.0);
        let mix = |from: u8, to: u8| (from as f32 * (1.0 - t) + to as f32 * t + 0.5) as u8;
        Color {
            r: mix(self.r, other.r),
            g: mix(self.g, other.g),
            b: mix(self.b, other.b),
            a: mix(self.a, other.a),
        }
    }

    /// The color's relative luminance, as WCAG defines it.
    pub fn luminance(self) -> f64 {
        fn linear(value: u8) -> f64 {
            let x = f64::from(value) / 255.0;
            if x <= 0.04045 {
                x / 12.92
            } else {
                ((x + 0.055) / 1.055).powf(2.4)
            }
        }
        0.2126 * linear(self.r) + 0.7152 * linear(self.g) + 0.0722 * linear(self.b)
    }

    /// The ink that reads on this color: black on a light one, white on a
    /// dark one. It is what text on an accent, a warning or a success takes.
    pub fn ink(self) -> Color {
        if self.luminance() > 0.179 {
            Color::hex("#000000")
        } else {
            Color::hex("#ffffff")
        }
    }

    /// The color as gpui's straight-alpha RGBA value.
    pub const fn to_rgba(self) -> Rgba {
        Rgba {
            r: self.r as f32 / 255.0,
            g: self.g as f32 / 255.0,
            b: self.b as f32 / 255.0,
            a: self.a as f32 / 255.0,
        }
    }

    /// The color in the form gpui's styles take.
    pub fn to_hsla(self) -> Hsla {
        self.to_rgba().into()
    }

    /// The color as CSS writes it: `#rrggbb`, or `#rrggbbaa` when it is not
    /// opaque. Every channel keeps its exact value, which a detour through
    /// [`Color::to_hsla`] does not promise.
    pub fn to_css(self) -> String {
        if self.a == 255 {
            format!("#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
        } else {
            format!("#{:02x}{:02x}{:02x}{:02x}", self.r, self.g, self.b, self.a)
        }
    }
}

impl From<Color> for Rgba {
    fn from(color: Color) -> Rgba {
        color.to_rgba()
    }
}

impl From<Color> for Hsla {
    fn from(color: Color) -> Hsla {
        color.to_hsla()
    }
}

/// `fg` composited over the opaque `bg`: the solid color a translucent label
/// shows on it, for consumers that take no alpha, as a terminal's foreground.
pub fn over(fg: Color, bg: Color) -> Color {
    let alpha = fg.a as f32 / 255.0;
    let mix = |fg: u8, bg: u8| (fg as f32 * alpha + bg as f32 * (1.0 - alpha) + 0.5) as u8;
    Color {
        r: mix(fg.r, bg.r),
        g: mix(fg.g, bg.g),
        b: mix(fg.b, bg.b),
        a: 255,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_parses_every_form() {
        assert_eq!(Color::hex("#abc"), Color::rgb(0xaa, 0xbb, 0xcc));
        assert_eq!(Color::hex("#aBc"), Color::rgb(0xaa, 0xbb, 0xcc));
        assert_eq!(
            Color::hex("#abcd"),
            Color {
                r: 0xaa,
                g: 0xbb,
                b: 0xcc,
                a: 0xdd
            }
        );
        assert_eq!(Color::hex("#aabbcc"), Color::rgb(0xaa, 0xbb, 0xcc));
        assert_eq!(Color::hex("#2A2A2D"), Color::rgb(42, 42, 45));
        // Eight digits end in the alpha, as the translucent tokens are written.
        assert_eq!(
            Color::hex("#FFFFFFE0"),
            Color {
                r: 255,
                g: 255,
                b: 255,
                a: 224
            }
        );
        assert_eq!(
            Color::hex("#00000014"),
            Color {
                r: 0,
                g: 0,
                b: 0,
                a: 20
            }
        );
        assert_eq!(
            Color::hex("#FFFFFF00"),
            Color {
                r: 255,
                g: 255,
                b: 255,
                a: 0
            }
        );
    }

    #[test]
    fn hex_rejects_what_is_not_a_color() {
        for text in [
            "",
            "#123456789",
            "2A2A2D",
            "#",
            "#ff",
            "#12345",
            "#1234567",
            "#123456789",
            "#zzzzzz",
            "#12 456",
            " #fff",
        ] {
            assert_eq!(Color::parse_hex(text), Err(ParseColorError), "{text:?}");
        }
        assert_eq!(
            ParseColorError.to_string(),
            "invalid color: expected #rgb, #rgba, #rrggbb or #rrggbbaa"
        );
    }

    #[test]
    fn transparent_is_clear_and_black() {
        assert_eq!(Color::TRANSPARENT, Color::default());
        assert_eq!(
            Color::TRANSPARENT,
            Color {
                r: 0,
                g: 0,
                b: 0,
                a: 0
            }
        );
        assert_eq!(Color::rgb(1, 2, 3).a, 255);
    }

    #[test]
    fn alpha_multiplies_and_mixes_towards() {
        let white = Color::rgb(255, 255, 255);
        assert_eq!(white.alpha(0.32).a, 82);
        assert_eq!(white.alpha(0.35).a, 89);
        assert_eq!(white.alpha(0.0).a, 0);
        assert_eq!(white.alpha(1.0).a, 255);
        assert_eq!(white.alpha(2.0).a, 255);
        // Alpha compounds on the color's own.
        assert_eq!(white.alpha(0.5).alpha(0.5).a, 64);
        assert_eq!(Color::TRANSPARENT.alpha(1.0), Color::TRANSPARENT);

        let black = Color::rgb(0, 0, 0);
        assert_eq!(white.mix(black, 0.0), white);
        assert_eq!(white.mix(black, 1.0), black);
        assert_eq!(white.mix(black, 0.5), Color::rgb(128, 128, 128));
        assert_eq!(white.mix(black, 0.1), Color::rgb(230, 230, 230));
        assert_eq!(white.mix(black, 0.2), Color::rgb(204, 204, 204));
        assert_eq!(white.mix(black, 9.0), black);
        assert_eq!(white.mix(black, -1.0), white);
        // The alpha channel mixes like the others.
        assert_eq!(white.mix(Color::TRANSPARENT, 0.5).a, 128);
    }

    #[test]
    fn luminance_follows_wcag() {
        assert_eq!(Color::rgb(0, 0, 0).luminance(), 0.0);
        assert_eq!(Color::rgb(255, 255, 255).luminance(), 1.0);
        assert!((Color::rgb(255, 0, 0).luminance() - 0.2126).abs() < 1e-4);
        assert!((Color::rgb(0, 255, 0).luminance() - 0.7152).abs() < 1e-4);
        assert!((Color::rgb(0, 0, 255).luminance() - 0.0722).abs() < 1e-4);
    }

    #[test]
    fn converts_to_gpui_without_losing_a_channel() {
        let color = Color::hex("#2A2A2DE0");
        assert_eq!(color.to_rgba(), gpui::rgba(0x2a2a2de0));
        assert_eq!(color.to_rgba().r, 42.0 / 255.0);
        assert_eq!(Color::TRANSPARENT.to_rgba(), gpui::rgba(0x00000000));
        assert_eq!(color.to_hsla(), color.to_rgba().into());
        assert_eq!(Rgba::from(color), color.to_rgba());
        assert_eq!(Hsla::from(color), color.to_hsla());
        // An opaque color comes back from gpui's representation as it went in.
        let restored = Rgba::from(color.to_hsla());
        for (channel, want) in [
            (restored.r, color.r),
            (restored.g, color.g),
            (restored.b, color.b),
        ] {
            assert!((channel * 255.0 - f32::from(want)).abs() < 0.01);
        }
        assert_eq!((restored.a * 255.0).round() as u8, color.a);
    }

    #[test]
    fn css_keeps_every_channel() {
        assert_eq!(Color::hex("#2A2A2D").to_css(), "#2a2a2d");
        assert_eq!(Color::hex("#FFFFFF0F").to_css(), "#ffffff0f");
        assert_eq!(Color::TRANSPARENT.to_css(), "#00000000");
        assert_eq!(Color::rgb(255, 255, 255).to_css(), "#ffffff");
        assert_eq!(
            gpui::Rgba::try_from(Color::hex("#FFFFFFE0").to_css().as_str()).unwrap(),
            Color::hex("#FFFFFFE0").to_rgba()
        );
        assert_eq!(
            gpui::Rgba::try_from(Color::hex("#123456").to_css().as_str()).unwrap(),
            Color::hex("#123456").to_rgba()
        );
    }
}
