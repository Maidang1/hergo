//! The color logos of the coding agents, and which agent each one belongs to.

use std::sync::OnceLock;

use gpui::{AnyElement, Hsla, IntoElement, Pixels, Styled as _};

use crate::assets::Icon;

macro_rules! brands {
    ($($variant:ident => $file:literal),* $(,)?) => {
        /// A coding agent's color logo, by its file under `assets/agent-logos`.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum Brand {
            $(#[doc = concat!("The `", $file, ".svg` logo.")]
            $variant,)*
        }

        impl Brand {
            /// Every logo, by file name.
            pub const ALL: &'static [Brand] = &[$(Brand::$variant,)*];

            /// The number of logos.
            pub const COUNT: usize = Brand::ALL.len();

            /// The logo's asset path, as [`Assets`](crate::Assets) serves it:
            /// `agent-logos/`, its file name, and `.svg`.
            pub const fn path(self) -> &'static str {
                match self {
                    $(Brand::$variant => concat!("agent-logos/", $file, ".svg"),)*
                }
            }

            /// The asset path of the logo as a dark window draws it.
            const fn dark_path(self) -> &'static str {
                match self {
                    $(Brand::$variant => concat!("agent-logos/", $file, ".dark.svg"),)*
                }
            }

            /// The name of the logo's file, without `.svg`.
            const fn file(self) -> &'static str {
                match self {
                    $(Brand::$variant => $file,)*
                }
            }
        }
    };
}

brands! {
    ClaudeCode => "claude",
    Codex => "codex",
    GeminiCli => "gemini",
    Opencode => "opencode",
    GithubCopilot => "github-copilot",
    Cursor => "cursor",
    Kimi => "kimi",
    Grok => "grok",
    Pi => "pi",
    Devin => "devin",
    Kilo => "kilo-code",
    Qwen => "qwen",
    Antigravity => "antigravity",
    PrimeAgent => "prime-agent",
    Omp => "omp",
    Droid => "droid",
    QoderCli => "qodercli",
    Hermes => "hermes",
    Letta => "letta",
    MastraCode => "mastracode",
    Trae => "trae",
}

/// A logo, as it ships and as a dark window draws it.
struct Logo {
    light: String,
    /// The logo with its pure black ink drawn white; `None` when it has none.
    dark: Option<String>,
}

/// The logos, in the order [`Brand`] declares them.
static LOGOS: [OnceLock<Logo>; Brand::COUNT] = [const { OnceLock::new() }; Brand::COUNT];

impl Brand {
    /// The agent named `name`, by any of the names it goes by. Names pay no
    /// attention to case, path prefixes, leading login-shell dashes, or
    /// Windows executable extensions.
    pub fn of(name: &str) -> Option<Brand> {
        Self::of_normalized(&normalize_process_name(name))
    }

    fn of_normalized(normalized: &str) -> Option<Brand> {
        Some(match normalized {
            "claude" | "claude-code" | "claudecode" => Brand::ClaudeCode,
            "codex" => Brand::Codex,
            "gemini" | "gemini-cli" => Brand::GeminiCli,
            "opencode" => Brand::Opencode,
            "github-copilot" | "copilot" => Brand::GithubCopilot,
            "cursor" | "cursor-agent" | "cursor_agent" => Brand::Cursor,
            "kimi" | "kimi-cli" | "kimi_cli" => Brand::Kimi,
            "grok" => Brand::Grok,
            "pi" => Brand::Pi,
            "devin" => Brand::Devin,
            "kilo" | "kilo-code" | "kilocode" => Brand::Kilo,
            "qwen" => Brand::Qwen,
            "omp" | "oh-my-pi" => Brand::Omp,
            "droid" => Brand::Droid,
            "qodercli" | "qoder" => Brand::QoderCli,
            "hermes" => Brand::Hermes,
            "letta" => Brand::Letta,
            "mastracode" | "mastra-code" | "mastra" => Brand::MastraCode,
            "trae" | "traecli" | "trae-cli" | "trae_cli" | "traex" | "trae-agent"
            | "trae_agent" => Brand::Trae,
            "prime-agent" | "prime_agent" | "prime" => Brand::PrimeAgent,
            "antigravity" | "antigravity-cli" | "antigravity_cli" | "agy" => Brand::Antigravity,
            _ => return None,
        })
    }

    /// The asset path of the logo in a window of the appearance `dark`.
    ///
    /// In a dark window, pure black ink is drawn white so the mark stays
    /// visible; every other color stays as it is in the logo. A logo with no
    /// black ink has the same path in both.
    pub fn path_for(self, dark: bool) -> &'static str {
        if dark && self.logo().dark.is_some() {
            self.dark_path()
        } else {
            self.path()
        }
    }

    /// The logo's SVG source in a window of the appearance `dark`, which
    /// draws its pure black ink white.
    pub fn svg(self, dark: bool) -> &'static str {
        let logo = self.logo();
        match logo.dark.as_deref().filter(|_| dark) {
            Some(dark) => dark,
            None => &logo.light,
        }
    }

    /// The logo as an image in its own colors, for a window of the appearance
    /// `dark`. Give it a size.
    pub fn image(self, dark: bool) -> gpui::Img {
        gpui::img(self.path_for(dark))
    }

    fn logo(self) -> &'static Logo {
        LOGOS[self as usize].get_or_init(|| {
            let file = self
                .path()
                .strip_prefix("agent-logos/")
                .expect("a logo lives in agent-logos");
            let light = crate::assets::agent_logo(file)
                .unwrap_or_else(|| panic!("the agent logo {} is not embedded", self.path()));
            let light = String::from_utf8(light.into_owned())
                .unwrap_or_else(|_| panic!("the agent logo {} is not UTF-8", self.path()));
            let dark = lift_black_ink(&light);
            Logo { light, dark }
        })
    }
}

/// The logo file `file` as a dark window draws it, if there is such a logo.
pub(crate) fn dark_logo(file: &str) -> Option<&'static str> {
    let brand = Brand::ALL
        .iter()
        .copied()
        .find(|brand| brand.file() == file)?;
    Some(brand.svg(true))
}

/// What to draw for an agent or detected foreground process.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgentMark {
    /// A known agent, by its color logo.
    Brand(Brand),
    /// A monochrome icon for a recognized shell or CLI tool.
    Icon(Icon),
}

fn normalize_process_name(name: &str) -> String {
    let base = name.trim().rsplit(['/', '\\']).next().unwrap_or("");
    let stripped = base.strip_prefix('-').unwrap_or(base).to_lowercase();
    for ext in [".exe", ".cmd", ".bat"] {
        if let Some(stem) = stripped.strip_suffix(ext) {
            return stem.to_owned();
        }
    }
    stripped
}

fn is_versioned(name: &str, prefixes: &[&str]) -> bool {
    prefixes.iter().any(|prefix| {
        if let Some(rest) = name.strip_prefix(prefix) {
            let mut chars = rest.chars();
            chars.next().is_some_and(|c| c.is_ascii_digit())
                && chars.all(|c| c.is_ascii_digit() || c == '.')
        } else {
            false
        }
    })
}

fn process_icon(normalized: &str) -> Option<Icon> {
    match normalized {
        "" | "zsh" | "bash" | "sh" | "fish" | "nu" | "nushell" | "dash" | "ash" | "ksh"
        | "mksh" | "tcsh" | "csh" | "elvish" | "xonsh" | "pwsh" | "powershell" | "cmd"
        | "shell" | "terminal" | "login" | "su" | "sudo" | "tmux" | "screen" | "zellij"
        | "herdr" | "hc" => Some(Icon::Terminal),
        "gh" => Some(Icon::Github),
        "git" | "lazygit" | "tig" | "gitui" | "jj" | "hg" | "svn" | "delta" => {
            Some(Icon::GitBranch)
        }
        "ssh" | "mosh" | "scp" | "sftp" | "rsync" | "psql" | "mysql" | "mariadb" | "sqlite3"
        | "redis-cli" | "mongosh" | "clickhouse-client" => Some(Icon::Server),
        "docker" | "podman" | "nerdctl" | "kubectl" | "k9s" | "helm" | "minikube" | "kind"
        | "lima" | "limactl" | "colima" | "orb" | "orbctl" | "vagrant" | "devcontainer"
        | "cage" | "claude-cage" => Some(Icon::Box),
        "vim" | "nvim" | "vi" | "nano" | "emacs" | "hx" | "helix" | "micro" | "kak" | "joe"
        | "pico" => Some(Icon::Pencil),
        "less" | "more" | "man" | "bat" | "cat" | "tail" | "head" | "jq" | "yq" => Some(Icon::File),
        "rg" | "ripgrep" | "grep" | "egrep" | "fgrep" | "ag" | "fd" | "find" | "fzf" => {
            Some(Icon::Search)
        }
        "cargo" | "rustc" | "rustup" | "zig" | "go" | "gofmt" | "node" | "nodejs" | "npm"
        | "npx" | "pnpm" | "yarn" | "bun" | "bunx" | "deno" | "python" | "py" | "uv" | "uvx"
        | "pip" | "poetry" | "pytest" | "mypy" | "ruff" | "ruby" | "bundle" | "rails" | "perl"
        | "php" | "composer" | "java" | "javac" | "mvn" | "gradle" | "gradlew" | "kotlin"
        | "scala" | "sbt" | "dotnet" | "swift" | "clang" | "clang++" | "gcc" | "g++" | "cc"
        | "c++" | "make" | "gmake" | "cmake" | "ninja" | "meson" | "just" | "bazel" | "buck2"
        | "tsc" | "tsx" | "vite" | "vitest" | "jest" | "eslint" | "biome" | "prettier"
        | "webpack" | "esbuild" | "gdb" | "lldb" => Some(Icon::Code),
        "curl" | "wget" | "http" | "https" | "xh" | "ngrok" | "cloudflared" | "caddy" | "nginx"
        | "ping" | "dig" | "nslookup" | "nc" | "netcat" | "socat" | "tcpdump" | "tailscale"
        | "sshuttle" => Some(Icon::Globe),
        "top" | "htop" | "btop" | "atop" | "glances" | "watch" | "vmstat" | "iostat" | "dstat"
        | "sar" => Some(Icon::Activity),
        _ if is_versioned(
            normalized,
            &[
                "python", "pip", "node", "ruby", "php", "perl", "gcc", "clang", "lua",
            ],
        ) =>
        {
            Some(Icon::Code)
        }
        _ => None,
    }
}

/// The mark of the agent or foreground process named `name`, if it is a known
/// brand or a recognized shell / CLI tool. Unrecognized agents and unknown
/// processes return `None` so callers render no icon.
///
/// ```
/// use herdr_design::{AgentMark, Brand, Icon, agent_mark, brand};
///
/// assert_eq!(agent_mark("claude-code"), Some(AgentMark::Brand(Brand::ClaudeCode)));
/// assert_eq!(agent_mark(""), Some(AgentMark::Icon(Icon::Terminal)));
/// assert_eq!(agent_mark("zsh"), Some(AgentMark::Icon(Icon::Terminal)));
/// assert_eq!(agent_mark("aider"), None);
///
/// // A dark window draws a logo's black ink white.
/// assert_ne!(brand("cursor", false), brand("cursor", true));
/// assert_eq!(brand("zsh", true), None);
/// ```
pub fn agent_mark(name: &str) -> Option<AgentMark> {
    let normalized = normalize_process_name(name);
    if let Some(brand) = Brand::of_normalized(&normalized) {
        return Some(AgentMark::Brand(brand));
    }
    process_icon(&normalized).map(AgentMark::Icon)
}

/// The color logo of the agent named `name`, if it is one this app knows. In a
/// dark window, pure black ink is drawn white so the mark stays visible; every
/// other color stays as it is in the logo.
pub fn brand(name: &str, dark: bool) -> Option<&'static str> {
    Brand::of(name).map(|brand| brand.svg(dark))
}

impl AgentMark {
    /// Draws the mark in a square `size` on each side. A known agent's logo
    /// keeps its own colors; anything else is a monochrome icon in `tint`.
    pub fn into_element(self, dark: bool, size: Pixels, tint: impl Into<Hsla>) -> AnyElement {
        match self {
            AgentMark::Brand(brand) => brand
                .image(dark)
                .flex_shrink_0()
                .size(size)
                .into_any_element(),
            AgentMark::Icon(icon) => icon.svg(tint).flex_shrink_0().size(size).into_any_element(),
        }
    }
}

/// The ink a dark window draws white, as `fill` writes it.
const WHITE_INK: &str = "fill=\"#FFFFFF\"";

/// `svg` with its pure black ink drawn white, or `None` when it has none.
///
/// Black ink is `fill="#000000"`, `fill="#000"` or `fill="black"`, in double or
/// single quotes and in any letter case.
fn lift_black_ink(svg: &str) -> Option<String> {
    let (mut lifted, mut copied, mut search) = (String::with_capacity(svg.len() + 16), 0, 0);
    while let Some(ink) = next_ink(svg, search) {
        lifted.push_str(&svg[copied..ink.start]);
        lifted.push_str(WHITE_INK);
        copied = ink.end;
        search = ink.end;
    }
    (copied != 0).then(|| {
        lifted.push_str(&svg[copied..]);
        lifted
    })
}

/// The bytes of the next black `fill` attribute in `svg` at or after `from`.
fn next_ink(svg: &str, from: usize) -> Option<std::ops::Range<usize>> {
    const FILL: &str = "fill=";
    let bytes = svg.as_bytes();
    let mut search = from;
    while let Some(offset) = bytes[search..]
        .windows(FILL.len())
        .position(|window| window.eq_ignore_ascii_case(FILL.as_bytes()))
    {
        let start = search + offset;
        search = start + 1;
        // `fill` is a word of its own: `myfill=` is no fill attribute.
        if let Some(&before) = start.checked_sub(1).map(|index| &bytes[index])
            && (before.is_ascii_alphanumeric() || before == b'_')
        {
            continue;
        }
        if let Some(length) = black_ink_end(&bytes[start + FILL.len()..]) {
            return Some(start..start + FILL.len() + length);
        }
    }
    None
}

/// The length of a quoted `#000000`, `#000` or `black` at the start of
/// `bytes`, which follow a `fill=`.
fn black_ink_end(bytes: &[u8]) -> Option<usize> {
    let (&quote, color) = bytes.split_first()?;
    if quote != b'"' && quote != b'\'' {
        return None;
    }
    // The color ends at the same quote it began with.
    let close = color.iter().position(|byte| *byte == quote)?;
    let black = color[..close].eq_ignore_ascii_case(b"#000000")
        || color[..close].eq_ignore_ascii_case(b"#000")
        || color[..close].eq_ignore_ascii_case(b"black");
    black.then_some(2 + close)
}

#[cfg(test)]
mod tests {
    use gpui::AssetSource as _;

    use super::*;
    use crate::Assets;

    #[test]
    fn brand_uses_the_color_marks() {
        for name in [
            "claude",
            "claude-code",
            "claudecode",
            "codex",
            "gemini",
            "gemini-cli",
            "opencode",
            "github-copilot",
            "copilot",
            "cursor",
            "cursor-agent",
            "kimi",
            "kimi-cli",
            "grok",
            "pi",
            "devin",
            "kilo",
            "kilo-code",
            "qwen",
            "antigravity",
            "antigravity_cli",
            "agy",
            "oh-my-pi",
            "mastra",
            "trae",
            "traecli",
            "trae-cli",
            "traex",
            "prime",
        ] {
            assert!(brand(name, false).is_some(), "{name} has no color mark");
            // Names pay no attention to case.
            assert!(brand(&name.to_uppercase(), false).is_some(), "{name}");
        }
        for name in [
            "",
            "shell",
            "terminal",
            "zsh",
            "claude-",
            "kimi-code",
            "codex-cli",
        ] {
            assert_eq!(
                brand(name, false),
                None,
                "an unknown agent got a brand mark: {name}"
            );
        }
        assert_eq!(agent_mark(""), Some(AgentMark::Icon(Icon::Terminal)));
        assert_eq!(agent_mark("shell"), Some(AgentMark::Icon(Icon::Terminal)));
        assert_eq!(agent_mark("Codex"), Some(AgentMark::Brand(Brand::Codex)));
        assert_eq!(
            agent_mark("codex.exe"),
            Some(AgentMark::Brand(Brand::Codex))
        );
        assert_eq!(
            agent_mark("agy"),
            Some(AgentMark::Brand(Brand::Antigravity))
        );
        assert_eq!(
            brand("claude", false),
            Some(Brand::ClaudeCode.svg(false)),
            "claude light mark is not the color logo"
        );
    }

    #[test]
    fn process_marks_distinguish_shells_tools_and_omit_unknown_agents() {
        assert_eq!(agent_mark("zsh"), Some(AgentMark::Icon(Icon::Terminal)));
        assert_eq!(agent_mark("-zsh"), Some(AgentMark::Icon(Icon::Terminal)));
        assert_eq!(
            agent_mark("/bin/bash"),
            Some(AgentMark::Icon(Icon::Terminal))
        );
        assert_eq!(agent_mark("shell"), Some(AgentMark::Icon(Icon::Terminal)));
        assert_eq!(
            agent_mark("codex.exe"),
            Some(AgentMark::Brand(Brand::Codex))
        );
        assert_eq!(
            agent_mark("agy"),
            Some(AgentMark::Brand(Brand::Antigravity))
        );
        assert_eq!(agent_mark("git"), Some(AgentMark::Icon(Icon::GitBranch)));
        assert_eq!(agent_mark("gh"), Some(AgentMark::Icon(Icon::Github)));
        assert_eq!(agent_mark("ssh"), Some(AgentMark::Icon(Icon::Server)));
        assert_eq!(agent_mark("docker"), Some(AgentMark::Icon(Icon::Box)));
        assert_eq!(agent_mark("nvim"), Some(AgentMark::Icon(Icon::Pencil)));
        assert_eq!(agent_mark("less"), Some(AgentMark::Icon(Icon::File)));
        assert_eq!(agent_mark("rg"), Some(AgentMark::Icon(Icon::Search)));
        assert_eq!(agent_mark("cargo"), Some(AgentMark::Icon(Icon::Code)));
        assert_eq!(agent_mark("python3.12"), Some(AgentMark::Icon(Icon::Code)));
        assert_eq!(agent_mark("curl"), Some(AgentMark::Icon(Icon::Globe)));
        assert_eq!(agent_mark("htop"), Some(AgentMark::Icon(Icon::Activity)));
        assert_eq!(agent_mark("aider"), None);
        assert_eq!(agent_mark("swe-agent"), None);
        assert_eq!(agent_mark("unknown-agent"), None);
        assert_eq!(agent_mark("brew"), None);
    }

    #[test]
    fn a_dark_window_lifts_black_ink() {
        // Logos without pure black ink are the same in both windows.
        for name in [
            "claude",
            "gemini",
            "gemini-cli",
            "opencode",
            "codex",
            "copilot",
            "github-copilot",
            "devin",
            "qwen",
            "antigravity",
            "omp",
            "trae",
            "traecli",
        ] {
            assert_eq!(
                brand(name, false),
                brand(name, true),
                "{name} changed in a dark window, but its logo has no black ink"
            );
        }
        for name in [
            "cursor",
            "cursor-agent",
            "kimi",
            "kimi-cli",
            "grok",
            "pi",
            "kilo",
            "droid",
            "hermes",
            "letta",
            "mastracode",
        ] {
            assert_ne!(
                brand(name, false),
                brand(name, true),
                "{name} kept black ink in a dark window"
            );
        }
    }

    #[test]
    fn lifting_ink_touches_black_fills_alone() {
        for logo in Brand::ALL {
            let light = logo.svg(false);
            let dark = logo.svg(true);
            assert!(light.contains("<svg"), "{} is not an SVG", logo.path());
            assert_eq!(strip_fills(dark), strip_fills(light), "{}", logo.path());
            let lifted: Vec<&str> = fills(light)
                .into_iter()
                .map(|fill| if is_black(fill) { WHITE_INK } else { fill })
                .collect();
            assert_eq!(fills(dark), lifted, "{}", logo.path());
        }
    }

    #[test]
    fn a_logo_without_black_ink_keeps_its_path() {
        assert_eq!(Brand::ClaudeCode.path_for(true), "agent-logos/claude.svg");
        assert_eq!(Brand::Cursor.path_for(false), "agent-logos/cursor.svg");
        assert_eq!(Brand::Cursor.path_for(true), "agent-logos/cursor.dark.svg");
        assert_eq!(Brand::Kilo.path(), "agent-logos/kilo-code.svg");
        // A dark path serves what `svg` says, through the asset source.
        for logo in Brand::ALL {
            let assets = Assets;
            let served = assets.load(logo.path_for(true)).unwrap().unwrap();
            assert_eq!(
                served.as_ref(),
                logo.svg(true).as_bytes(),
                "{}",
                logo.path_for(true)
            );
            let served = assets.load(logo.path()).unwrap().unwrap();
            assert_eq!(
                served.as_ref(),
                logo.svg(false).as_bytes(),
                "{}",
                logo.path()
            );
        }
        assert_eq!(Brand::ALL.len(), 21);
    }

    #[test]
    fn lifting_ink_matches_the_go_pattern() {
        let white = r##"<path fill="#FFFFFF"/>"##;
        for (svg, want) in [
            (r##"<path fill="#000000"/>"##, Some(white)),
            (r##"<path fill="#000"/>"##, Some(white)),
            (r##"<path fill="black"/>"##, Some(white)),
            (r##"<path fill='black'/>"##, Some(white)),
            (r##"<path FILL="Black"/>"##, Some(white)),
            (
                r##"<path fill="#000000" stroke="#000"/>"##,
                // Ink is a fill: a black stroke stays as it is.
                Some(r##"<path fill="#FFFFFF" stroke="#000"/>"##),
            ),
            (
                r##"<path fill="#ff0000" fill='#000000' fill="none"/>"##,
                Some(r##"<path fill="#ff0000" fill="#FFFFFF" fill="none"/>"##),
            ),
            (
                r##"<path data-fill="#000000"/>"##,
                Some(r##"<path data-fill="#FFFFFF"/>"##),
            ),
            (r##"fill="#000000""##, Some(r##"fill="#FFFFFF""##)),
            // Near blacks, other colors, unquoted values and mismatched
            // quotes stay.
            (r##"<path fill="#00000"/>"##, None),
            (r##"<path fill="#0000000"/>"##, None),
            (r##"<path fill="#1a1a1a"/>"##, None),
            (r##"<path fill="white"/>"##, None),
            (r##"<path fill="currentColor"/>"##, None),
            (r##"<path fill=black/>"##, None),
            (r##"<path fill="#000'/>"##, None),
            (r##"<myfill="#000000"/>"##, None),
            ("", None),
        ] {
            assert_eq!(lift_black_ink(svg).as_deref(), want, "{svg:?}");
        }
    }

    /// The `fill="…"` attributes of `svg`, in order.
    fn fills(svg: &str) -> Vec<&str> {
        let (mut found, mut search) = (Vec::new(), 0);
        while let Some(offset) = svg[search..].find("fill=") {
            let start = search + offset;
            let attribute = match svg[start + 5..].chars().next() {
                Some(quote @ ('"' | '\'')) => svg[start + 6..]
                    .find(quote)
                    .map(|close| &svg[start..start + 6 + close + 1]),
                _ => None,
            };
            search = match attribute {
                Some(attribute) => start + attribute.len(),
                None => start + 5,
            };
            found.extend(attribute);
        }
        found
    }

    /// `svg` with every `fill="…"` attribute removed, leaving everything else.
    fn strip_fills(svg: &str) -> String {
        let (mut stripped, mut search) = (String::new(), 0);
        for fill in fills(svg) {
            let start = svg[search..].find(fill).expect("a fill of this svg") + search;
            stripped.push_str(&svg[search..start]);
            search = start + fill.len();
        }
        stripped.push_str(&svg[search..]);
        stripped
    }

    /// Whether the `fill="…"` attribute `fill` is pure black ink.
    fn is_black(fill: &str) -> bool {
        let value = fill[6..fill.len() - 1].to_ascii_lowercase();
        matches!(value.as_str(), "#000000" | "#000" | "black")
    }
}
