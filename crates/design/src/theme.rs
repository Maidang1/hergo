//! The widget theme: the colors and metrics the window's controls take.

use crate::{
    color::Color,
    palette::{Palette, window_colors},
};

/// The colors and metrics widgets use.
#[derive(Debug, Clone, PartialEq)]
pub struct Theme {
    /// Whether the theme is dark. A Herdr theme's is the darkness of the
    /// background it resolved, which may differ from the system appearance.
    pub dark: bool,
    /// Fills the window.
    pub background: Color,
    /// The face of buttons, inputs and other controls; `surface_hover` and
    /// `surface_pressed` while hovered or pressed.
    pub surface: Color,
    pub surface_hover: Color,
    pub surface_pressed: Color,
    /// Outlines controls.
    pub border: Color,
    /// `text` and `text_muted` color text; `text_muted` is for secondary text
    /// and placeholders.
    pub text: Color,
    pub text_muted: Color,
    /// `accent` colors primary buttons, checked controls and focus rings;
    /// `accent_text` is text on it.
    pub accent: Color,
    pub accent_hover: Color,
    pub accent_pressed: Color,
    pub accent_text: Color,
    pub danger: Color,
    /// `warning` and `success` color what calls for attention and what went
    /// well.
    pub warning: Color,
    pub success: Color,
    /// Highlights selected text.
    pub selection: Color,
    /// The ring around the control with the keyboard focus.
    pub focus: Color,
    /// Fills tooltips and toasts, the theme turned over so that they stand out
    /// from what they are over: dark in a light theme, light in a dark one.
    /// `inverse_text` is text on it.
    pub inverse: Color,
    pub inverse_text: Color,
    /// Colors scroll bar thumbs.
    pub scrollbar: Color,
    /// The width of scroll bar thumbs, in DIPs.
    pub scrollbar_width: f32,
    /// Rounds the corners of controls, in DIPs.
    pub radius: f32,
    /// The unit of the room widgets leave inside and between their parts.
    /// Their paddings and gaps are multiples of it: 4 by default, 3 makes
    /// widgets compact and 5 roomy; 0 is 4.
    pub spacing: f32,
    /// The size of text, in DIPs.
    pub font_size: f32,
    /// The text's font family; "" is the system's.
    pub font_family: String,
}

/// Black at 32% alpha: the scroll bar thumb of a light theme.
const LIGHT_SCROLLBAR: Color = Color {
    r: 0,
    g: 0,
    b: 0,
    a: 82,
};

/// White at 35% alpha: the scroll bar thumb of a dark theme.
const DARK_SCROLLBAR: Color = Color {
    r: 255,
    g: 255,
    b: 255,
    a: 89,
};

/// The theme the window's controls take from the design tokens when no Herdr
/// palette replaces them. An empty font family selects the platform system UI
/// font.
pub fn native_theme(dark: bool, high_contrast: bool) -> Theme {
    let p: Palette = window_colors(dark, high_contrast, false);
    let (accent_text, accent_hover, accent_pressed, selection) = if dark {
        (
            Color::hex("#24323C"),
            Color::hex("#B7C8D2"),
            Color::hex("#94ACBC"),
            Color::hex("#3B4A54"),
        )
    } else {
        (
            Color::hex("#FFFFFF"),
            Color::hex("#3E576A"),
            Color::hex("#344B5C"),
            Color::hex("#E2E9ED"),
        )
    };
    Theme {
        dark,
        background: p.shell,
        surface: p.elevated,
        surface_hover: p.hover,
        surface_pressed: p.pressed,
        border: p.control_border,
        text: p.text,
        text_muted: p.secondary,
        accent: p.accent,
        accent_hover,
        accent_pressed,
        accent_text,
        danger: p.danger,
        warning: p.warning,
        success: p.success,
        selection,
        focus: p.focus,
        inverse: Color::TRANSPARENT,
        inverse_text: Color::TRANSPARENT,
        scrollbar: if dark {
            DARK_SCROLLBAR
        } else {
            LIGHT_SCROLLBAR
        },
        scrollbar_width: 6.0,
        radius: 6.0,
        spacing: 4.0,
        font_size: 13.0,
        font_family: String::new(),
    }
}

impl Theme {
    /// `units` of the theme's spacing, to size elements of your own in step
    /// with the widgets.
    pub fn space(&self, units: f32) -> f32 {
        units * self.unit()
    }

    /// `units` times the theme's font size, as CSS's rem, to size elements
    /// with the text.
    pub fn rem(&self, units: f32) -> f32 {
        units * self.text_size()
    }

    /// The fill of tooltips and toasts, and the color of text on it.
    pub fn inverse(&self) -> (Color, Color) {
        let fill = match self.inverse {
            Color::TRANSPARENT => self.text,
            fill => fill,
        };
        let text = match self.inverse_text {
            Color::TRANSPARENT => self.background,
            text => text,
        };
        (fill, text)
    }

    fn unit(&self) -> f32 {
        match self.spacing {
            spacing if spacing > 0.0 => spacing,
            _ => 4.0,
        }
    }

    /// The theme's font size, or the platform's default text size while the
    /// theme's is unset.
    fn text_size(&self) -> f32 {
        match self.font_size {
            size if size > 0.0 => size,
            _ if cfg!(target_os = "macos") => 13.0,
            _ => 14.0,
        }
    }
}
