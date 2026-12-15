//! Persistent window, terminal, notification, and keybinding preferences.
//!
//! This crate persists hergo's own window settings — the appearance choice and
//! the terminal's font, cursor and keyboard — apart from Herdr's keybinding
//! config, which stays in Herdr's own file.

use std::{
    collections::BTreeMap,
    fmt,
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard, PoisonError},
};

use serde::Deserialize;
use serde_json::{Map, Value};

mod herdr;
pub use herdr::herdr_toast;

#[cfg(test)]
mod tests;

/// The directory of the settings file, inside the system's configuration directory.
const CURRENT_DIR: &str = "hergo";
/// Where releases before the rename kept the settings, read when [`CURRENT_DIR`] has none.
const LEGACY_DIR: &str = "herdr-ui";
const PREFS_FILE: &str = "prefs.json";

/// The greatest number of seconds a toast can be held back.
const MAX_TOAST_DELAY: i64 = 3600;

/// Everything the app remembers between launches. Unknown fields in a newer
/// file are kept on load so a downgrade does not erase them.
#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    /// The app appearance: "system", "light" or "dark".
    pub window_theme: String,
    /// "native", "herdr", or a built-in theme name.
    pub color_scheme: String,
    /// The terminal font family; "" is the system's monospaced font.
    pub font_family: String,
    /// The terminal font size in DIPs.
    pub font_size: f32,
    /// The terminal text weight, 100–900; 400 is regular.
    pub font_weight: i32,
    /// The terminal row height as a multiple of the font's own, 1–2.
    pub line_height: f32,
    /// Copies a pointer selection to the clipboard as it ends.
    pub copy_on_select: bool,
    /// The least text contrast a terminal keeps, 1–21; 1 leaves colors as they
    /// come.
    pub minimum_contrast: f32,
    /// Makes Option the Meta (Alt) key of programs instead of the key that
    /// types accented letters and symbols.
    pub option_as_alt: bool,
    /// The terminal cursor's shape, "block", "bar" or "underline", until a
    /// program asks for another.
    pub cursor: String,
    /// Whether the terminal cursor blinks.
    pub cursor_blink: bool,
    /// How agent notifications reach the user.
    pub toast: Toast,
    /// How the app opens: "auto" and "herdr" open Herdr's window, offering to
    /// install Herdr when it is missing, and "plain" always opens the plain
    /// terminal.
    pub startup_mode: String,
    /// The sidebar's agent filter preset, shared with Herdr.
    pub agent_view: String,
    /// Also shows Hergo's own reminders (output and agent state) in Herdr's
    /// terminal clients through notification.show.
    pub share_reminders: bool,
    /// Automatically checks GitHub Releases for app updates after launch and once a day.
    pub auto_check_updates: bool,
}

impl Default for Settings {
    /// The settings a fresh installation starts with.
    fn default() -> Self {
        Self {
            window_theme: "system".into(),
            color_scheme: "herdr".into(),
            font_family: String::new(),
            font_size: 13.0,
            font_weight: 400,
            line_height: 1.0,
            copy_on_select: false,
            minimum_contrast: 4.5,
            option_as_alt: false,
            cursor: "block".into(),
            cursor_blink: true,
            toast: Toast {
                delivery: "herdr".into(),
                position: "bottom-right".into(),
                delay_seconds: 1,
            },
            startup_mode: "auto".into(),
            agent_view: "all".into(),
            share_reminders: false,
            auto_check_updates: true,
        }
    }
}

/// A saved split tree in Herdr's LayoutNode form.
#[derive(Debug, Clone, PartialEq)]
pub struct LayoutTemplate {
    pub name: String,
    pub root: Value,
}

/// Mirrors Herdr's `[ui.toast]` settings. Until the user picks a value here,
/// it follows Herdr's own configuration (see [`Store::inherit_toast`]).
#[derive(Debug, Clone, PartialEq)]
pub struct Toast {
    /// "off", "herdr" (an in-app card) or "system" (the Notification Center),
    /// as Herdr names them.
    pub delivery: String,
    /// The in-app card's corner: "top-left", "top-right", "bottom-left" or
    /// "bottom-right".
    pub position: String,
    /// Holds agent notifications back, 0–3600, and drops those whose agent moved
    /// on meanwhile. [`herdr_toast`] leaves it below zero for a configuration
    /// that says nothing.
    pub delay_seconds: i32,
}

/// Reports whether `v` names a [`Settings::startup_mode`].
pub fn valid_startup_mode(v: &str) -> bool {
    matches!(v, "auto" | "herdr" | "plain")
}

/// Reports whether `v` names a cursor shape [`Settings::cursor`] takes.
pub fn valid_cursor(v: &str) -> bool {
    matches!(v, "block" | "bar" | "underline")
}

fn valid_delivery(v: &str) -> bool {
    matches!(v, "off" | "herdr" | "system")
}

fn valid_position(v: &str) -> bool {
    matches!(v, "top-left" | "top-right" | "bottom-left" | "bottom-right")
}

/// Why the settings file could not be read or written.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The system has no configuration directory for the current user.
    #[error("prefs: the current user has no configuration directory")]
    NoConfigDir,
    /// The settings file could not be read.
    #[error("prefs {path}: {source}")]
    Read {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    /// The settings file could not be written.
    #[error("prefs {path}: {source}")]
    Write {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
}

/// Loads and saves the settings file. Loading applies defaults for missing or
/// invalid values rather than failing the launch.
///
/// A `Store` is shared between threads behind an [`Arc`](std::sync::Arc); every
/// call sees the values of the calls before it.
pub struct Store {
    /// Where updates are written; `None` keeps this launch's values in memory.
    path: Option<PathBuf>,
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    values: Settings,
    /// The saved tab layouts, for layout.apply. `None` until any is loaded or
    /// edited, which leaves the file's own entry as it is.
    layouts: Option<Vec<LayoutTemplate>>,
    /// The file's fields this version does not read, written back unchanged.
    extra: Map<String, Value>,
    /// The toast values chosen here, which Herdr's configuration no longer
    /// overrides.
    toast_set: ToastKeys,
}

#[derive(Debug, Clone, Copy, Default)]
struct ToastKeys {
    delivery: bool,
    position: bool,
    delay: bool,
}

/// The names the toast takes in the file.
const DELIVERY_KEY: &str = "toast_delivery";
const POSITION_KEY: &str = "toast_position";
const DELAY_KEY: &str = "toast_delay_seconds";

impl Store {
    /// Loads the settings at `path`. A missing file returns the defaults, ready
    /// to save.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, Error> {
        Self::load(Some(path.as_ref().to_path_buf()), None)
    }

    /// Loads the settings at their default location, `hergo/prefs.json` in the
    /// system's configuration directory. When that file is missing, the legacy
    /// settings at `herdr-ui/prefs.json` are read, but subsequent updates go to
    /// the new location.
    pub fn open_default() -> Result<Self, Error> {
        let config_dir = dirs::config_dir().ok_or(Error::NoConfigDir)?;
        Self::open_in(config_dir)
    }

    /// Loads the settings as [`Store::open_default`] does, with `config_dir` in
    /// place of the system's configuration directory.
    pub fn open_in(config_dir: impl AsRef<Path>) -> Result<Self, Error> {
        let config_dir = config_dir.as_ref();
        Self::load(
            Some(config_dir.join(CURRENT_DIR).join(PREFS_FILE)),
            Some(config_dir.join(LEGACY_DIR).join(PREFS_FILE)),
        )
    }

    /// A store that keeps the defaults for this launch only, for when the
    /// settings file cannot be read.
    pub fn memory() -> Self {
        Self {
            path: None,
            state: Mutex::new(State::default()),
        }
    }

    fn load(path: Option<PathBuf>, legacy: Option<PathBuf>) -> Result<Self, Error> {
        let mut state = State::default();
        if let Some(current) = &path {
            let data = match fs::read(current) {
                Ok(data) => Some(data),
                Err(error) if is_missing(&error) => match legacy {
                    Some(legacy) => read_or_none(&legacy)?,
                    None => None,
                },
                Err(error) => {
                    return Err(Error::Read {
                        path: current.clone(),
                        source: error,
                    });
                }
            };
            if let Some(data) = data {
                state.absorb(&data);
            }
        }
        Ok(Self {
            path,
            state: Mutex::new(state),
        })
    }

    /// The loaded values.
    pub fn settings(&self) -> Settings {
        self.lock().values.clone()
    }

    /// Applies `edit` to the settings and persists the result, returning the
    /// persisted values. A failed save is reported but leaves the in-memory
    /// values applied, so the session keeps the user's choice.
    pub fn update(&self, edit: impl FnOnce(&mut Settings)) -> Result<Settings, Error> {
        let mut state = self.lock();
        let before = state.values.toast.clone();
        edit(&mut state.values);
        // A toast value changed here is this window's own from now on.
        let ToastKeys {
            delivery,
            position,
            delay,
        } = state.toast_set;
        let after = &state.values.toast;
        state.toast_set = ToastKeys {
            delivery: delivery || after.delivery != before.delivery,
            position: position || after.position != before.position,
            delay: delay || after.delay_seconds != before.delay_seconds,
        };
        persist(&mut state, self.path.as_deref())
    }

    /// The saved tab layouts, in the order saved.
    pub fn layout_templates(&self) -> Vec<LayoutTemplate> {
        self.lock().layouts.clone().unwrap_or_default()
    }

    /// Stores `template`, replacing a layout of the same name.
    pub fn save_layout_template(&self, template: LayoutTemplate) -> Result<(), Error> {
        let name = template.name.clone();
        self.edit_layouts(move |layouts| {
            let mut layouts = without_layout(layouts, &name);
            layouts.push(template);
            layouts
        })
    }

    /// Removes the layout named `name`.
    pub fn delete_layout_template(&self, name: &str) -> Result<(), Error> {
        let name = name.to_owned();
        self.edit_layouts(move |layouts| without_layout(layouts, &name))
    }

    fn edit_layouts(
        &self,
        edit: impl FnOnce(Vec<LayoutTemplate>) -> Vec<LayoutTemplate>,
    ) -> Result<(), Error> {
        let mut state = self.lock();
        let layouts = state.layouts.take().unwrap_or_default();
        state.layouts = Some(edit(layouts));
        persist(&mut state, self.path.as_deref()).map(|_| ())
    }

    /// Adopts Herdr's own `[ui.toast]` settings for every toast value not
    /// chosen here, so both clients agree until the user tells them apart.
    /// Fields of `herdr` left empty (`delay_seconds` below zero) keep the
    /// defaults. Nothing is written to the settings file.
    pub fn inherit_toast(&self, herdr: Toast) {
        let mut state = self.lock();
        let ToastKeys {
            delivery,
            position,
            delay,
        } = state.toast_set;
        let toast = &mut state.values.toast;
        if !delivery && !herdr.delivery.is_empty() {
            toast.delivery = herdr.delivery;
        }
        if !position && !herdr.position.is_empty() {
            toast.position = herdr.position;
        }
        if !delay && herdr.delay_seconds >= 0 {
            toast.delay_seconds = herdr.delay_seconds;
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        // A panic inside an edit leaves the values it made; later calls keep them.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl fmt::Debug for Store {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // The values sit behind the lock, which a caller may already hold.
        f.debug_struct("Store")
            .field("path", &self.path)
            .finish_non_exhaustive()
    }
}

/// The file at `path`, or `None` when it does not exist.
fn read_or_none(path: &Path) -> Result<Option<Vec<u8>>, Error> {
    match fs::read(path) {
        Ok(data) => Ok(Some(data)),
        Err(error) if is_missing(&error) => Ok(None),
        Err(error) => Err(Error::Read {
            path: path.to_owned(),
            source: error,
        }),
    }
}

fn is_missing(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::NotFound
}

fn without_layout(layouts: Vec<LayoutTemplate>, name: &str) -> Vec<LayoutTemplate> {
    layouts.into_iter().filter(|t| t.name != name).collect()
}

impl State {
    /// Takes the values a JSON settings document names, keeping the defaults
    /// for every other field.
    fn absorb(&mut self, data: &[u8]) {
        // A file that is not a JSON object keeps every default.
        let Ok(Value::Object(raw)) = serde_json::from_slice::<Value>(data) else {
            return;
        };
        let fields = Fields(&raw);
        let toast = &mut self.values.toast;
        if let Some(theme) = fields.text("window_theme")
            && matches!(theme, "system" | "light" | "dark")
        {
            self.values.window_theme = theme.to_owned();
        }
        if let Some(scheme) = fields.text("color_scheme")
            && !scheme.is_empty()
        {
            self.values.color_scheme = scheme.to_owned();
        }
        if let Some(family) = fields.text("font_family") {
            self.values.font_family = family.to_owned();
        }
        if let Some(size) = fields.float("font_size")
            && (8.0..=48.0).contains(&size)
        {
            self.values.font_size = size as f32;
        }
        if let Some(weight) = fields.integer("font_weight")
            && (100..=900).contains(&weight)
        {
            self.values.font_weight = weight as i32;
        }
        if let Some(height) = fields.float("line_height")
            && (1.0..=2.0).contains(&height)
        {
            self.values.line_height = height as f32;
        }
        if let Some(copy) = fields.flag("copy_on_select") {
            self.values.copy_on_select = copy;
        }
        if let Some(contrast) = fields.float("minimum_contrast")
            && (1.0..=21.0).contains(&contrast)
        {
            self.values.minimum_contrast = contrast as f32;
        }
        if let Some(on) = fields.flag("option_as_alt") {
            self.values.option_as_alt = on;
        }
        if let Some(style) = fields.text("cursor_style")
            && valid_cursor(style)
        {
            self.values.cursor = style.to_owned();
        }
        if let Some(blink) = fields.flag("cursor_blink") {
            self.values.cursor_blink = blink;
        }
        if raw.contains_key(DELIVERY_KEY) {
            if let Some(delivery) = fields.text(DELIVERY_KEY)
                && valid_delivery(delivery)
            {
                toast.delivery = delivery.to_owned();
                self.toast_set.delivery = true;
            }
        } else if fields.flag("notifications") == Some(false) {
            // The earlier on/off switch: off still means off.
            toast.delivery = "off".into();
            self.toast_set.delivery = true;
        }
        if let Some(position) = fields.text(POSITION_KEY)
            && valid_position(position)
        {
            toast.position = position.to_owned();
            self.toast_set.position = true;
        }
        if let Some(delay) = fields.integer(DELAY_KEY)
            && (0..=MAX_TOAST_DELAY).contains(&delay)
        {
            toast.delay_seconds = delay as i32;
            self.toast_set.delay = true;
        }
        if let Some(value) = raw.get("layout_templates")
            && let Ok(templates) = serde_json::from_value::<Vec<FileTemplate>>(value.clone())
        {
            let layouts: Vec<LayoutTemplate> = templates
                .into_iter()
                .filter_map(FileTemplate::into_template)
                .collect();
            if !layouts.is_empty() {
                self.layouts = Some(layouts);
            }
        }
        if let Some(mode) = fields.text("startup_mode")
            && valid_startup_mode(mode)
        {
            self.values.startup_mode = mode.to_owned();
        }
        if let Some(view) = fields.text("agent_view")
            && !view.is_empty()
        {
            self.values.agent_view = view.to_owned();
        }
        if let Some(on) = fields.flag("share_reminders") {
            self.values.share_reminders = on;
        }
        if let Some(on) = fields.flag("auto_check_updates") {
            self.values.auto_check_updates = on;
        }
        self.extra = raw;
    }
}

/// Reads the fields of a settings document as the types the settings take. A
/// missing field, `null` or a value of another type reads as `None`.
struct Fields<'a>(&'a Map<String, Value>);

impl<'a> Fields<'a> {
    fn text(&self, key: &str) -> Option<&'a str> {
        self.0.get(key).and_then(Value::as_str)
    }

    fn flag(&self, key: &str) -> Option<bool> {
        self.0.get(key).and_then(Value::as_bool)
    }

    fn float(&self, key: &str) -> Option<f64> {
        self.0.get(key).and_then(Value::as_f64)
    }

    fn integer(&self, key: &str) -> Option<i64> {
        self.0.get(key).and_then(Value::as_i64)
    }
}

/// A layout template as the file writes it. A template without a `root` is
/// not one; one whose `root` is `null` is, and keeps it.
#[derive(Deserialize)]
struct FileTemplate {
    name: String,
    #[serde(default, deserialize_with = "present")]
    root: Option<Value>,
}

/// The field's value, `null` included: only a missing field reads as `None`.
fn present<'de, D>(deserializer: D) -> Result<Option<Value>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Value::deserialize(deserializer).map(Some)
}

impl FileTemplate {
    fn into_template(self) -> Option<LayoutTemplate> {
        let root = self.root?;
        (!self.name.is_empty()).then_some(LayoutTemplate {
            name: self.name,
            root,
        })
    }
}

/// Writes the settings into the file's document and saves it to `path`, unless
/// the store keeps its values in memory, returning the values written.
fn persist(state: &mut State, path: Option<&Path>) -> Result<Settings, Error> {
    let document = document(state);
    // Sorted keys, as every writer of this file has used.
    let sorted: BTreeMap<&str, &Value> = document.iter().map(|(k, v)| (k.as_str(), v)).collect();
    let mut data = serde_json::to_string_pretty(&sorted).expect("JSON values always serialize");
    data.push('\n');
    let Some(path) = path else {
        return Ok(state.values.clone());
    };
    if let Some(dir) = path.parent().filter(|dir| !dir.as_os_str().is_empty()) {
        create_dir_all(dir).map_err(|source| Error::Write {
            path: dir.to_path_buf(),
            source,
        })?;
    }
    // The temp file's name is the settings file's own with a suffix, so it keeps
    // every extension, as `prefs.json.tmp`.
    let mut temp = path.as_os_str().to_owned();
    temp.push(".tmp");
    let temp = PathBuf::from(temp);
    if let Err(source) = write_file(&temp, data.as_bytes()) {
        return Err(Error::Write { path: temp, source });
    }
    match fs::rename(&temp, path) {
        Ok(()) => Ok(state.values.clone()),
        // A replaced file can refuse a rename, in exotic setups; write it directly.
        Err(_) => write_file(path, data.as_bytes())
            .map_err(|source| Error::Write {
                path: path.to_path_buf(),
                source,
            })
            .map(|()| state.values.clone()),
    }
}

/// The file's document with this version's values written into it. The
/// document is the kept unknown fields themselves, which thereby hold every
/// field, as later saves only add to them.
fn document(state: &mut State) -> &Map<String, Value> {
    let State {
        values,
        layouts,
        extra,
        toast_set,
    } = state;
    let text = |text: &str| Value::String(text.to_owned());
    let mut put = |key: &str, value: Value| {
        extra.insert(key.to_owned(), value);
    };
    put("window_theme", text(&values.window_theme));
    put("color_scheme", text(&values.color_scheme));
    put("font_family", text(&values.font_family));
    put("font_size", number(values.font_size));
    put("font_weight", Value::from(values.font_weight));
    put("line_height", number(values.line_height));
    put("copy_on_select", Value::from(values.copy_on_select));
    put("minimum_contrast", number(values.minimum_contrast));
    put("option_as_alt", Value::from(values.option_as_alt));
    put("cursor_style", text(&values.cursor));
    put("cursor_blink", Value::from(values.cursor_blink));
    put("startup_mode", text(&values.startup_mode));
    put("agent_view", text(&values.agent_view));
    put("share_reminders", Value::from(values.share_reminders));
    put("auto_check_updates", Value::from(values.auto_check_updates));
    if let Some(layouts) = layouts {
        put(
            "layout_templates",
            Value::Array(layouts.iter().map(template_object).collect()),
        );
    }
    // Toast values the user chose here are the file's to keep; the others keep
    // following Herdr's configuration.
    if toast_set.delivery {
        put(DELIVERY_KEY, text(&values.toast.delivery));
    }
    if toast_set.position {
        put(POSITION_KEY, text(&values.toast.position));
    }
    if toast_set.delay {
        put(DELAY_KEY, Value::from(values.toast.delay_seconds));
    }
    extra
}

/// `value` as a JSON number: an integral value is written without a fraction,
/// `13` rather than `13.0`, as the Go app writes it.
fn number(value: f32) -> Value {
    // NaN and infinity have no JSON number; `null` reads back as unset.
    value.to_string().parse::<Value>().unwrap_or(Value::Null)
}

fn template_object(template: &LayoutTemplate) -> Value {
    let mut object = Map::new();
    object.insert("name".into(), Value::String(template.name.clone()));
    object.insert("root".into(), template.root.clone());
    Value::Object(object)
}

fn create_dir_all(path: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o755);
    }
    builder.create(path)
}

fn write_file(path: &Path, data: &[u8]) -> io::Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o644);
    }
    let mut file = options.open(path)?;
    file.write_all(data)
}
