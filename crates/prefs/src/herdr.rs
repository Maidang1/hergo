//! Herdr's own `[ui.toast]` settings, which this window's toast follows until
//! the user chooses a value here.

use std::{fs, path::Path};

use serde::Deserialize;

use crate::{MAX_TOAST_DELAY, Toast, valid_position};

/// Reads the `[ui.toast]` settings from Herdr's config.toml at `path`. Anything
/// missing or invalid comes back empty (`delay_seconds` below zero), as does an
/// unreadable file, so [`Store::inherit_toast`](crate::Store::inherit_toast)
/// keeps its defaults for it. Herdr's "terminal" delivery prints into the outer
/// terminal, which this window is, so it maps to the in-app card.
pub fn herdr_toast(path: impl AsRef<Path>) -> Toast {
    let mut result = Toast {
        delivery: String::new(),
        position: String::new(),
        delay_seconds: -1,
    };
    let Ok(data) = fs::read(path.as_ref()) else {
        return result;
    };
    // A value of another type anywhere in [ui] makes the whole file unusable,
    // rather than half of its settings.
    let Ok(config) = toml::from_slice::<Config>(&data) else {
        return result;
    };
    let toast = config.ui.toast;
    match toast.delivery {
        Some(delivery) => match delivery.as_str() {
            "off" | "herdr" | "system" => result.delivery = delivery,
            "terminal" => result.delivery = "herdr".into(),
            _ => {}
        },
        // Herdr's legacy switch: on was the in-app toast.
        None => {
            if let Some(enabled) = toast.enabled {
                result.delivery = if enabled { "herdr" } else { "off" }.into();
            }
        }
    }
    if let Some(position) = toast.herdr.position
        && valid_position(&position)
    {
        result.position = position;
    }
    if let Some(delay) = toast.delay_seconds
        && (0..=MAX_TOAST_DELAY).contains(&delay)
    {
        result.delay_seconds = delay as i32;
    }
    result
}

/// The part of Herdr's config.toml this window reads.
#[derive(Deserialize)]
struct Config {
    #[serde(default)]
    ui: Ui,
}

#[derive(Deserialize, Default)]
struct Ui {
    #[serde(default)]
    toast: ToastTable,
}

#[derive(Deserialize, Default)]
struct ToastTable {
    delivery: Option<String>,
    enabled: Option<bool>,
    delay_seconds: Option<i64>,
    #[serde(default)]
    herdr: HerdrTable,
}

#[derive(Deserialize, Default)]
struct HerdrTable {
    position: Option<String>,
}
