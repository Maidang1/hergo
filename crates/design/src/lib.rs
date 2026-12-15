//! Semantic design tokens, palettes, and embedded icon assets for Hergo /
//! herdr-ui.
//!
//! The design has three layers, each built from the one before it:
//!
//! * [`Palette`] — the window's semantic tokens, as [`colors`] writes them for
//!   an appearance and [`window_colors`] adjusts for the state the window is
//!   in. The window's own drawing reads them.
//! * [`Theme`] — the colors and metrics its controls take from the palette,
//!   as [`native_theme`] builds it.
//! * [`HerdrThemes`] — Herdr's color themes, which replace the palette of the
//!   widget theme for each system appearance; [`HerdrThemes::sync_to`] brings
//!   them to gpui-component's widgets.
//!
//! [`Shape`] is the window's corner system, [`Assets`] serves the window's
//! icons and the coding agents' logos to gpui, and [`agent_mark`] tells which
//! of them to draw for an agent.
//!
//! ```
//! use herdr_design::{Color, herdr_themes, over};
//!
//! // An explicit palette resolves identically in both light and dark slots.
//! let themes = herdr_themes("", "tokyo-night")?;
//! assert!(themes.light.theme.dark && themes.dark.theme.dark);
//! assert_eq!(themes.dark.theme.background, Color::hex("#1a1b26"));
//!
//! // A translucent label shows as a solid color on an opaque surface.
//! assert_eq!(over(Color::hex("#FFFFFF80"), Color::hex("#000000")).a, 255);
//! # Ok::<(), herdr_design::HerdrThemeError>(())
//! ```

mod agent;
mod assets;
mod color;
mod herdr;
mod monokai_pro;
mod palette;
mod shape;
mod sync;
mod theme;

pub use agent::{AgentMark, Brand, agent_mark, brand};
pub use assets::{Assets, Icon};
pub use color::{Color, ParseColorError, over};
pub use herdr::{HerdrTheme, HerdrThemeError, HerdrThemes, herdr_theme_names, herdr_themes};
pub use palette::{Palette, colors, window_colors};
pub use shape::{MENU_PADDING, Shape, shapes, system_shapes, window_corner_radius};
pub use theme::{Theme, native_theme};
