//! The window's embedded assets: the icons of its design and the color logos
//! of the coding agents it shows.

use std::borrow::Cow;

use gpui::{AssetSource, Result, SharedString, Styled as _};

/// The icons the design file uses, embedded from `assets/icons`.
#[derive(rust_embed::Embed)]
#[folder = "../../assets/icons"]
#[include = "*.svg"]
struct Icons;

/// The color logos of the coding agents, embedded from `assets/agent-logos`.
#[derive(rust_embed::Embed)]
#[folder = "../../assets/agent-logos"]
#[include = "*.svg"]
struct AgentLogos;

macro_rules! icons {
    ($($variant:ident => $file:literal),* $(,)?) => {
        /// One of the window's icons, by its file under `assets/icons`.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum Icon {
            $(#[doc = concat!("The `", $file, ".svg` icon.")]
            $variant,)*
        }

        impl Icon {
            /// Every icon, by file name.
            pub const ALL: &'static [Icon] = &[$(Icon::$variant,)*];

            /// The icon's asset path, as [`Assets`] serves it: `icons/`, its
            /// file name, and `.svg`.
            pub const fn path(self) -> &'static str {
                match self {
                    $(Icon::$variant => concat!("icons/", $file, ".svg"),)*
                }
            }

            /// The icon drawn in `tint`, as a monochrome icon: the shapes of
            /// its file in that one color, whatever colors the file has. Give
            /// it a size.
            pub fn svg(self, tint: impl Into<gpui::Hsla>) -> gpui::Svg {
                gpui::svg().path(self.path()).text_color(tint)
            }
        }

        impl gpui_component::IconNamed for Icon {
            fn path(self) -> SharedString {
                self.path().into()
            }
        }
    };
}

icons! {
    Activity => "activity",
    Bell => "bell",
    Bot => "bot",
    Box => "box",
    Calendar => "calendar",
    ChartColumn => "chart-column",
    Check => "check",
    ChevronDown => "chevron-down",
    ChevronLeft => "chevron-left",
    ChevronRight => "chevron-right",
    ChevronUp => "chevron-up",
    Circle => "circle",
    CircleDot => "circle-dot",
    Code => "code",
    Columns2 => "columns-2",
    Copy => "copy",
    Download => "download",
    Ellipsis => "ellipsis",
    ExternalLink => "external-link",
    File => "file",
    Folder => "folder",
    FolderPlus => "folder-plus",
    GitBranch => "git-branch",
    GitFork => "git-fork",
    GitPullRequest => "git-pull-request",
    Github => "github",
    Globe => "globe",
    GripVertical => "grip-vertical",
    Loader => "loader",
    Maximize => "maximize",
    MessageSquare => "message-square",
    Monitor => "monitor",
    Network => "network",
    Orbit => "orbit",
    Palette => "palette",
    PanelBottom => "panel-bottom",
    PanelLeft => "panel-left",
    PanelRight => "panel-right",
    PanelsTopLeft => "panels-top-left",
    Pause => "pause",
    Pencil => "pencil",
    Plug => "plug",
    Plus => "plus",
    Power => "power",
    RefreshCw => "refresh-cw",
    Rocket => "rocket",
    RotateCw => "rotate-cw",
    Search => "search",
    Send => "send",
    Server => "server",
    Settings => "settings",
    Shield => "shield",
    SlidersHorizontal => "sliders-horizontal",
    Sparkles => "sparkles",
    SquareCode => "square-code",
    Sun => "sun",
    Terminal => "terminal",
    Trash2 => "trash-2",
    TriangleAlert => "triangle-alert",
    UserCheck => "user-check",
    X => "x",
}

/// Serves the window's assets to gpui.
///
/// A path is the file's path under the repository's `assets` directory:
/// `icons/bot.svg` for an icon, `agent-logos/claude.svg` for an agent's logo,
/// and `agent-logos/cursor.dark.svg` for the logo a dark window draws, with its
/// pure black ink white ([`Brand::path_for`]).
///
/// Pass it to the application: `.with_assets(herdr_design::Assets)`. The
/// icons share gpui-component's `icons/` naming, so this one source serves
/// the toolkit's icons too where their names meet. Anything it does not have
/// is not served: for the rest, such as the toolkit's own default icons and
/// fonts, put a fallback behind it with [`Assets::with_fallback`].
///
/// ```
/// use gpui::AssetSource;
/// use herdr_design::{Assets, Brand, Icon};
///
/// let assets = Assets;
/// assert!(assets.load(Icon::Bot.path()).unwrap().is_some());
/// assert!(assets.load(Brand::Cursor.path_for(true)).unwrap().is_some());
/// assert_eq!(assets.load("icons/missing.svg").unwrap(), None);
/// assert_eq!(assets.list("agent-logos/").unwrap().len(), 42);
/// ```
#[derive(Debug, Clone, Copy, Default)]
pub struct Assets;

impl Assets {
    /// A source that serves the window's assets and asks `fallback` for every
    /// other path, as the toolkit's own default icons.
    pub fn with_fallback<Fallback: AssetSource>(
        self,
        fallback: Fallback,
    ) -> WithFallback<Fallback> {
        WithFallback { fallback }
    }
}

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        Ok(window_asset(path))
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut paths: Vec<SharedString> = window_asset_paths()
            .into_iter()
            .filter(|asset| asset.starts_with(path))
            .collect();
        paths.sort_unstable();
        Ok(paths)
    }
}

/// What [`Assets::with_fallback`] makes: the window's assets, with a source
/// asked for every path they do not have.
#[derive(Debug, Clone, Copy)]
pub struct WithFallback<Fallback> {
    fallback: Fallback,
}

impl<Fallback: AssetSource> AssetSource for WithFallback<Fallback> {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        Ok(match window_asset(path) {
            Some(data) => Some(data),
            None => self.fallback.load(path)?,
        })
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut paths = Assets.list(path)?;
        paths.extend(self.fallback.list(path)?);
        // Each path once, whichever source names it.
        paths.sort_unstable();
        paths.dedup();
        Ok(paths)
    }
}

/// Every path the window's assets serve.
fn window_asset_paths() -> Vec<SharedString> {
    let logos = AgentLogos::iter().map(|name| {
        let name = name.strip_suffix(".svg").unwrap_or(&name);
        [
            format!("agent-logos/{name}.svg"),
            format!("agent-logos/{name}.dark.svg"),
        ]
    });
    Icons::iter()
        .map(|name| format!("icons/{name}"))
        .chain(logos.flatten())
        .map(SharedString::from)
        .collect()
}

/// The bytes of the agent logo `name.svg` under `assets/agent-logos`.
pub(crate) fn agent_logo(name: &str) -> Option<Cow<'static, [u8]>> {
    AgentLogos::get(name).map(|file| file.data)
}

/// The file a path under `assets` names.
fn window_asset(path: &str) -> Option<Cow<'static, [u8]>> {
    if let Some(name) = path.strip_prefix("icons/") {
        return Icons::get(name).map(|file| file.data);
    }
    let name = path.strip_prefix("agent-logos/")?;
    if let Some(logo) = name.strip_suffix(".dark.svg") {
        // A logo without black ink is the same in a dark window.
        return Some(Cow::Borrowed(crate::agent::dark_logo(logo)?.as_bytes()));
    }
    AgentLogos::get(name).map(|file| file.data)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_is_embedded_and_every_embedded_icon_is_named() {
        let files: Vec<Cow<'static, str>> = Icons::iter().collect();
        assert_eq!(Icon::ALL.len(), 61);
        assert_eq!(Icon::ALL.len(), files.len(), "an icon file has no Icon");
        for icon in Icon::ALL {
            let path = icon.path();
            let data = Assets.load(path).unwrap().expect(path);
            assert!(
                data.starts_with(b"<!--") || data.starts_with(b"<svg"),
                "{path}"
            );
            assert!(
                std::str::from_utf8(&data).unwrap().contains("<svg"),
                "{path}"
            );
            let name = path.strip_prefix("icons/").unwrap();
            assert!(files.iter().any(|file| file == name), "{path}");
        }
        assert_eq!(Icon::Bot.path(), "icons/bot.svg");
        assert_eq!(Icon::Terminal.path(), "icons/terminal.svg");
        assert_eq!(Icon::Columns2.path(), "icons/columns-2.svg");
        assert_eq!(Icon::Trash2.path(), "icons/trash-2.svg");
        // The window's icons are monochrome, drawn in the color they are given.
        assert!(
            std::str::from_utf8(&Assets.load(Icon::Bot.path()).unwrap().unwrap())
                .unwrap()
                .contains("currentColor")
        );
    }

    #[test]
    fn paths_find_icons_and_logos() {
        let assets = Assets;
        assert_eq!(
            assets.load("icons/no-such-icon.svg").unwrap(),
            None,
            "an unknown icon has no data"
        );
        assert_eq!(assets.load("icons/NOTICE.md").unwrap(), None);
        assert!(assets.load("agent-logos/claude.svg").unwrap().is_some());
        assert_eq!(assets.load("icons/../Cargo.toml").unwrap(), None);
        assert_eq!(assets.load("").unwrap(), None);
        assert_eq!(assets.load("assets/icons/bot.svg").unwrap(), None);

        // A dark window draws a logo with black ink white.
        let light = assets.load("agent-logos/cursor.svg").unwrap().unwrap();
        let dark = assets.load("agent-logos/cursor.dark.svg").unwrap().unwrap();
        assert_ne!(light, dark);
        assert!(
            std::str::from_utf8(&dark)
                .unwrap()
                .contains("fill=\"#FFFFFF\"")
        );
        // One without black ink is served for the dark path as it is.
        assert_eq!(
            assets.load("agent-logos/claude.dark.svg").unwrap().unwrap(),
            assets.load("agent-logos/claude.svg").unwrap().unwrap()
        );
    }

    #[test]
    fn lists_what_it_serves_sorted_and_unique() {
        let assets = Assets;
        let all = assets.list("").unwrap();
        let mut sorted = all.clone();
        sorted.sort_unstable();
        assert_eq!(all, sorted);
        assert_eq!(all.iter().filter(|p| *p == "icons/bot.svg").count(), 1);
        assert_eq!(all.iter().filter(|p| p.starts_with("icons/")).count(), 61);
        assert_eq!(
            all.iter()
                .filter(|p| p.starts_with("agent-logos/") && !p.ends_with(".dark.svg"))
                .count(),
            21
        );
        assert_eq!(all.iter().filter(|p| p.ends_with(".dark.svg")).count(), 21);
        assert!(all.iter().all(|path| assets.load(path).unwrap().is_some()));
        let claude_codex_cursor = [
            "agent-logos/claude.dark.svg",
            "agent-logos/claude.svg",
            "agent-logos/codex.dark.svg",
            "agent-logos/codex.svg",
            "agent-logos/cursor.dark.svg",
            "agent-logos/cursor.svg",
        ];
        assert_eq!(
            assets.list("agent-logos/c").unwrap(),
            claude_codex_cursor.map(SharedString::from)
        );
        assert!(assets.list("fonts/").unwrap().is_empty());
    }

    /// A source standing in for a toolkit's own assets.
    struct Toolkit;

    impl AssetSource for Toolkit {
        fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
            Ok((path == "icons/check.svg" || path == "fonts/kit.ttf")
                .then(|| Cow::Borrowed(&b"toolkit"[..])))
        }

        fn list(&self, path: &str) -> Result<Vec<SharedString>> {
            Ok(["icons/check.svg", "fonts/kit.ttf", "icons/bot.svg"]
                .iter()
                .filter(|asset| asset.starts_with(path))
                .map(|asset| (*asset).into())
                .collect())
        }
    }

    #[test]
    fn the_window_s_assets_come_first_and_the_fallback_serves_the_rest() {
        let assets = Assets.with_fallback(Toolkit);
        assert_eq!(
            assets.load("fonts/kit.ttf").unwrap().unwrap(),
            &b"toolkit"[..],
            "what the window does not have is the fallback's"
        );
        let ours = Assets.load("icons/check.svg").unwrap().unwrap();
        assert_eq!(assets.load("icons/check.svg").unwrap().unwrap(), ours);
        assert_eq!(assets.load("icons/nothing.svg").unwrap(), None);

        let listed = assets.list("").unwrap();
        assert_eq!(listed.iter().filter(|p| *p == "icons/bot.svg").count(), 1);
        assert!(listed.contains(&"fonts/kit.ttf".into()));
        assert_eq!(
            assets.list("fonts/").unwrap(),
            vec![SharedString::from("fonts/kit.ttf")]
        );
        let mut sorted = listed.clone();
        sorted.sort_unstable();
        assert_eq!(listed, sorted);
    }
}
