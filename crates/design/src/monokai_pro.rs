// Palette and selection formulas adapted from loctvl842/monokai-pro.nvim.
// Copyright (c) 2023 Loc. SPDX-License-Identifier: MIT
// See monokai-pro-LICENSE and herdr-ATTRIBUTION.md.

use std::{borrow::Cow, collections::BTreeMap};

use crate::color::Color;

/// The palette of one Monokai Pro flavor, by the names its Lua palette uses.
#[derive(Debug, Clone, Copy)]
pub(crate) struct MonokaiPalette {
    /// Kept for the palette's completeness: no token draws on it.
    #[expect(dead_code)]
    pub(crate) dark2: &'static str,
    pub(crate) dark1: &'static str,
    pub(crate) background: &'static str,
    pub(crate) text: &'static str,
    pub(crate) accent1: &'static str,
    pub(crate) accent2: &'static str,
    pub(crate) accent3: &'static str,
    pub(crate) accent4: &'static str,
    pub(crate) accent5: &'static str,
    pub(crate) accent6: &'static str,
    pub(crate) dimmed1: &'static str,
    pub(crate) dimmed2: &'static str,
    pub(crate) dimmed3: &'static str,
    pub(crate) dimmed4: &'static str,
    pub(crate) dimmed5: &'static str,
}

/// The names and values from lua/monokai-pro/palette/pro.lua, kept together.
pub(crate) const MONOKAI_PRO: MonokaiPalette = MonokaiPalette {
    dark2: "#19181a",
    dark1: "#221f22",
    background: "#2d2a2e",
    text: "#fcfcfa",
    accent1: "#ff6188",
    accent2: "#fc9867",
    accent3: "#ffd866",
    accent4: "#a9dc76",
    accent5: "#78dce8",
    accent6: "#ab9df2",
    dimmed1: "#c1c0c0",
    dimmed2: "#939293",
    dimmed3: "#727072",
    dimmed4: "#5b595c",
    dimmed5: "#403e41",
};

/// The names and values from lua/monokai-pro/palette/light.lua, kept together.
pub(crate) const MONOKAI_PRO_LIGHT: MonokaiPalette = MonokaiPalette {
    dark2: "#d3cdcc",
    dark1: "#ede7e5",
    background: "#faf4f2",
    text: "#29242a",
    accent1: "#e14775",
    accent2: "#e16032",
    accent3: "#cc7a0a",
    accent4: "#269d69",
    accent5: "#1c8ca8",
    accent6: "#7058be",
    dimmed1: "#706b6e",
    dimmed2: "#918c8e",
    dimmed3: "#a59fa0",
    dimmed4: "#bfb9ba",
    dimmed5: "#d3cdcc",
};

impl MonokaiPalette {
    /// The Herdr tokens, matching theme/scheme.lua and colors/convert.lua,
    /// including RGB rounding.
    pub(crate) fn tokens(self) -> BTreeMap<&'static str, Cow<'static, str>> {
        let blend = |foreground: Color, alpha: f64, background: Color| {
            let mix = |foreground: u8, background: u8| {
                ((1.0 - alpha) * f64::from(background) + alpha * f64::from(foreground) + 0.5)
                    .floor() as u8
            };
            format!(
                "#{:02x}{:02x}{:02x}",
                mix(foreground.r, background.r),
                mix(foreground.g, background.g),
                mix(foreground.b, background.b)
            )
        };
        // The selected sidebar row blends text at 11% over dark1; the editor
        // selection blends dimmed1 at 15% over background.
        let (text, dark1) = (Color::hex(self.text), Color::hex(self.dark1));
        let (dimmed1, background) = (Color::hex(self.dimmed1), Color::hex(self.background));
        BTreeMap::from([
            ("accent", Cow::Borrowed(self.accent3)),
            ("panel_bg", Cow::Borrowed(self.background)),
            ("sidebar_bg", Cow::Borrowed(self.dark1)),
            ("active_row_bg", Cow::Owned(blend(text, 0.11, dark1))),
            ("selection_bg", Cow::Owned(blend(dimmed1, 0.15, background))),
            ("surface0", Cow::Borrowed(self.dimmed5)),
            ("surface1", Cow::Borrowed(self.dimmed4)),
            ("surface_dim", Cow::Borrowed(self.background)),
            ("overlay0", Cow::Borrowed(self.dimmed2)),
            ("overlay1", Cow::Borrowed(self.dimmed3)),
            ("text", Cow::Borrowed(self.text)),
            ("subtext0", Cow::Borrowed(self.dimmed1)),
            ("mauve", Cow::Borrowed(self.accent6)),
            ("green", Cow::Borrowed(self.accent4)),
            ("yellow", Cow::Borrowed(self.accent3)),
            ("red", Cow::Borrowed(self.accent1)),
            ("blue", Cow::Borrowed(self.accent2)),
            ("teal", Cow::Borrowed(self.accent5)),
            ("peach", Cow::Borrowed(self.accent2)),
        ])
    }

    /// The terminal's 16 ANSI colors, matching set_terminal_colors in
    /// lua/monokai-pro/theme/init.lua: orange `accent2` is ANSI blue and
    /// `dimmed3` the bright black.
    pub(crate) fn ansi(self) -> [Color; 16] {
        [
            self.dark1,
            self.accent1,
            self.accent4,
            self.accent3,
            self.accent2,
            self.accent6,
            self.accent5,
            self.text,
            self.dimmed3,
            self.accent1,
            self.accent4,
            self.accent3,
            self.accent2,
            self.accent6,
            self.accent5,
            self.text,
        ]
        .map(Color::hex)
    }
}
