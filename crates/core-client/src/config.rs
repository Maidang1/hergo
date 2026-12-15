//! Helpers for reading/writing `herdr-core/config.toml` and `herdr-core/templates/*.md`.

use std::io;
use std::path::{Path, PathBuf};

/// Editable settings stored in `~/.config/herdr-core/config.toml` (preserving other keys).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CoreConfig {
    pub shell: Option<Vec<String>>,
    pub restore_screen: Option<bool>,
    pub notes: Option<bool>,
    pub draft_wait: Option<f64>,
    pub notes_quiet: Option<f64>,
    pub socket: Option<String>,
}

/// Parsed `~/.config/herdr-core/templates/<name>.md` file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HcTemplateFile {
    pub name: String,
    pub description: String,
    pub command: String,
    pub body: String,
}

/// Resolves `<XDG_CONFIG_HOME or ~/.config>/herdr-core`.
#[must_use]
pub fn core_config_dir() -> Option<PathBuf> {
    let root = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(dirs::config_dir)
        .or_else(|| dirs::home_dir().map(|h| h.join(".config")))?;
    Some(root.join("herdr-core"))
}

/// Resolves `<core_config_dir>/config.toml`.
#[must_use]
pub fn core_config_path() -> Option<PathBuf> {
    core_config_dir().map(|d| d.join("config.toml"))
}

/// Resolves `<core_config_dir>/templates`.
#[must_use]
pub fn templates_dir() -> Option<PathBuf> {
    core_config_dir().map(|d| d.join("templates"))
}

/// Loads known keys from `herdr-core/config.toml`. Missing file returns defaults.
pub fn load_core_config(path: &Path) -> io::Result<CoreConfig> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(CoreConfig::default()),
        Err(err) => return Err(err),
    };
    let table: toml::Table = toml::from_str(&text)
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err.to_string()))?;

    let shell = table.get("shell").and_then(|v| {
        v.as_array().map(|arr| {
            arr.iter()
                .filter_map(|item| item.as_str().map(str::to_owned))
                .collect()
        })
    });
    let restore_screen = table.get("restore_screen").and_then(toml::Value::as_bool);
    let notes = table.get("notes").and_then(toml::Value::as_bool);
    let draft_wait = table.get("draft_wait").and_then(as_f64);
    let notes_quiet = table.get("notes_quiet").and_then(as_f64);
    let socket = table
        .get("socket")
        .and_then(toml::Value::as_str)
        .map(str::to_owned);

    Ok(CoreConfig {
        shell,
        restore_screen,
        notes,
        draft_wait,
        notes_quiet,
        socket,
    })
}

fn as_f64(value: &toml::Value) -> Option<f64> {
    value
        .as_float()
        .or_else(|| value.as_integer().map(|i| i as f64))
}

/// Updates known keys in `herdr-core/config.toml` while preserving unrelated user keys.
pub fn save_core_config(path: &Path, cfg: &CoreConfig) -> io::Result<()> {
    let mut table = match std::fs::read_to_string(path) {
        Ok(text) if !text.trim().is_empty() => toml::from_str::<toml::Table>(&text)
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err.to_string()))?,
        Ok(_) => toml::Table::new(),
        Err(err) if err.kind() == io::ErrorKind::NotFound => toml::Table::new(),
        Err(err) => return Err(err),
    };

    match &cfg.shell {
        Some(items) if !items.is_empty() => {
            let arr = items
                .iter()
                .map(|s| toml::Value::String(s.clone()))
                .collect();
            table.insert("shell".into(), toml::Value::Array(arr));
        }
        _ => {
            table.remove("shell");
        }
    }
    set_opt_bool(&mut table, "restore_screen", cfg.restore_screen);
    set_opt_bool(&mut table, "notes", cfg.notes);
    set_opt_f64(&mut table, "draft_wait", cfg.draft_wait);
    set_opt_f64(&mut table, "notes_quiet", cfg.notes_quiet);
    match cfg
        .socket
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(sock) => {
            table.insert("socket".into(), toml::Value::String(sock.to_owned()));
        }
        None => {
            table.remove("socket");
        }
    }

    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let serialized = toml::to_string_pretty(&table)
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err.to_string()))?;
    std::fs::write(path, serialized)
}

fn set_opt_bool(table: &mut toml::Table, key: &str, value: Option<bool>) {
    match value {
        Some(v) => {
            table.insert(key.into(), toml::Value::Boolean(v));
        }
        None => {
            table.remove(key);
        }
    }
}

fn set_opt_f64(table: &mut toml::Table, key: &str, value: Option<f64>) {
    match value {
        Some(v) if v.is_finite() => {
            let val = if (v.fract()).abs() < 1e-9 && v >= i64::MIN as f64 && v <= i64::MAX as f64 {
                toml::Value::Integer(v as i64)
            } else {
                toml::Value::Float(v)
            };
            table.insert(key.into(), val);
        }
        _ => {
            table.remove(key);
        }
    }
}

pub fn validate_template_name(name: &str) -> io::Result<&str> {
    let trimmed = name.trim();
    if trimmed.is_empty()
        || !trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "template name must use only ASCII letters, digits, '-' or '_'",
        ));
    }
    Ok(trimmed)
}

/// Reads and parses `<dir>/<name>.md` template file.
pub fn read_hc_template(dir: &Path, name: &str) -> io::Result<HcTemplateFile> {
    let safe_name = validate_template_name(name)?;
    let path = dir.join(format!("{safe_name}.md"));
    let raw = std::fs::read_to_string(&path)?;
    Ok(parse_template_markdown(safe_name, &raw))
}

fn parse_template_markdown(fallback_name: &str, raw: &str) -> HcTemplateFile {
    let normalized = raw.replace("\r\n", "\n");
    let mut name = fallback_name.to_owned();
    let mut description = String::new();
    let mut command = String::new();
    let mut body = normalized.clone();

    if let Some(after_open) = normalized.strip_prefix("---\n")
        && let Some(end_idx) = after_open.find("\n---\n")
    {
        let frontmatter = &after_open[..end_idx];
        body = after_open[end_idx + 5..]
            .trim_start_matches('\n')
            .trim_end_matches('\n')
            .to_owned();
        for line in frontmatter.lines() {
            if let Some((k, v)) = line.split_once(':') {
                let val = unquote_yaml_scalar(v.trim());
                match k.trim() {
                    "name" if !val.is_empty() => name = val,
                    "description" => description = val,
                    "command" => command = val,
                    _ => {}
                }
            }
        }
    }

    HcTemplateFile {
        name,
        description,
        command,
        body,
    }
}

fn unquote_yaml_scalar(raw: &str) -> String {
    if raw.len() >= 2
        && ((raw.starts_with('"') && raw.ends_with('"'))
            || (raw.starts_with('\'') && raw.ends_with('\'')))
    {
        raw[1..raw.len() - 1].to_owned()
    } else {
        raw.to_owned()
    }
}

fn yaml_scalar(value: &str) -> String {
    let single = value.replace(['\r', '\n'], " ");
    let escaped = single.replace('\\', "\\\\").replace('"', "\\\"");
    format!("\"{escaped}\"")
}

/// Writes `<dir>/<tpl.name>.md` atomically-safe with YAML frontmatter.
pub fn write_hc_template(dir: &Path, tpl: &HcTemplateFile) -> io::Result<PathBuf> {
    let safe_name = validate_template_name(&tpl.name)?;
    if tpl.command.trim().is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "template command cannot be empty",
        ));
    }
    std::fs::create_dir_all(dir)?;
    let path = dir.join(format!("{safe_name}.md"));
    let body = tpl.body.trim_end();
    let content = if body.is_empty() {
        format!(
            "---\nname: {safe_name}\ndescription: {}\ncommand: {}\n---\n",
            yaml_scalar(tpl.description.trim()),
            yaml_scalar(tpl.command.trim()),
        )
    } else {
        format!(
            "---\nname: {safe_name}\ndescription: {}\ncommand: {}\n---\n\n{body}\n",
            yaml_scalar(tpl.description.trim()),
            yaml_scalar(tpl.command.trim()),
        )
    };
    std::fs::write(&path, content)?;
    Ok(path)
}

/// Deletes `<dir>/<name>.md` if it exists.
pub fn delete_hc_template(dir: &Path, name: &str) -> io::Result<()> {
    let safe_name = validate_template_name(name)?;
    let path = dir.join(format!("{safe_name}.md"));
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn core_config_round_trip_preserves_unknown_keys() {
        let dir = std::env::temp_dir().join(format!("herdr-cfg-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("config.toml");
        std::fs::write(
            &path,
            "wait_timeout = 120\ncustom_flag = \"keep-me\"\nrestore_screen = false\n",
        )
        .unwrap();

        let mut cfg = load_core_config(&path).unwrap();
        assert_eq!(cfg.restore_screen, Some(false));
        cfg.shell = Some(vec!["nu".into()]);
        cfg.restore_screen = Some(true);
        cfg.notes = Some(false);
        cfg.draft_wait = Some(5.0);
        cfg.notes_quiet = Some(1.5);
        save_core_config(&path, &cfg).unwrap();

        let raw = std::fs::read_to_string(&path).unwrap();
        assert!(raw.contains("wait_timeout = 120"), "{raw}");
        assert!(raw.contains("custom_flag = \"keep-me\""), "{raw}");

        let reloaded = load_core_config(&path).unwrap();
        assert_eq!(reloaded, cfg);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn template_markdown_write_read_delete_round_trip() {
        let dir = std::env::temp_dir().join(format!("herdr-tpl-{}", std::process::id()));
        let tpl = HcTemplateFile {
            name: "reviewer".into(),
            description: "Read-only code review".into(),
            command: "claude --model opus".into(),
            body: "Review only changed files.\nReport findings back.".into(),
        };
        let path = write_hc_template(&dir, &tpl).unwrap();
        assert!(path.is_file());
        let read_back = read_hc_template(&dir, "reviewer").unwrap();
        assert_eq!(read_back, tpl);

        assert!(validate_template_name("../bad").is_err());
        delete_hc_template(&dir, "reviewer").unwrap();
        assert!(!path.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
