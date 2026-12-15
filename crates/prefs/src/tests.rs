use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

use serde_json::{Value, json};

use super::*;

/// A private directory under the system's temp directory, removed when dropped.
struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "herdr-prefs-{}-{nanos}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn join(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn read_json(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

fn read_text(path: &Path) -> String {
    String::from_utf8(fs::read(path).unwrap()).unwrap()
}

#[test]
fn default_path_migrates_legacy_settings() {
    let dir = TempDir::new();
    let legacy = dir.join("herdr-ui/prefs.json");
    let current = dir.join("hergo/prefs.json");
    fs::create_dir_all(legacy.parent().unwrap()).unwrap();
    let original = r#"{"font_size":17,"future":{"enabled":true}}"#;
    fs::write(&legacy, original).unwrap();

    let store = Store::open_in(&dir.0).unwrap();
    assert_eq!(store.path.as_deref(), Some(current.as_path()));
    assert_eq!(store.settings().font_size, 17.0);
    // Opening settings does not write the new file.
    assert!(!current.exists());

    store.update(|v| v.font_size = 19.0).unwrap();
    let saved = read_json(&current);
    assert_eq!(saved["font_size"], 19);
    assert_eq!(saved["future"]["enabled"], true);
    assert_eq!(read_text(&legacy), original);

    // Once the new file exists, it takes precedence over the legacy one.
    let again = Store::open_in(&dir.0).unwrap();
    assert_eq!(again.settings().font_size, 19.0);

    // An explicit path never inherits the legacy settings.
    let explicit = Store::open(dir.join("explicit.json")).unwrap();
    assert_eq!(explicit.settings(), Settings::default());
}

#[test]
fn legacy_is_read_only_when_the_default_file_is_missing() {
    let dir = TempDir::new();
    let legacy = dir.join("herdr-ui/prefs.json");
    fs::create_dir_all(legacy.parent().unwrap()).unwrap();
    fs::write(&legacy, r#"{"window_theme":"dark"}"#).unwrap();

    let store = Store::open_in(&dir.0).unwrap();
    assert_eq!(store.settings().window_theme, "dark");
    store.update(|_| {}).unwrap();
    // The legacy file's fields that this version knows are copied, not moved.
    assert_eq!(
        read_json(&dir.join("hergo/prefs.json"))["window_theme"],
        "dark"
    );
    assert_eq!(
        read_text(&legacy),
        r#"{"window_theme":"dark"}"#,
        "the legacy file must stay as it was"
    );
}

#[test]
fn open_missing_file_returns_defaults() {
    let dir = TempDir::new();
    let store = Store::open(dir.join("nested/prefs.json")).unwrap();
    let got = store.settings();
    assert_eq!(got, Settings::default());
    assert_eq!(got.minimum_contrast, 4.5);
    assert!(store.layout_templates().is_empty());
    assert_eq!(
        store.path.as_deref(),
        Some(dir.join("nested/prefs.json").as_path())
    );
}

#[test]
fn unreadable_files_report_their_path() {
    let dir = TempDir::new();
    // A directory stands where the file should be, which cannot be read as one.
    let blocked = dir.join("prefs.json");
    fs::create_dir(&blocked).unwrap();
    let error = Store::open(&blocked).unwrap_err().to_string();
    assert!(error.contains("prefs.json"), "{error}");

    let legacy = dir.join("herdr-ui/prefs.json");
    fs::create_dir_all(legacy.parent().unwrap()).unwrap();
    fs::create_dir(&legacy).unwrap();
    let error = Store::open_in(&dir.0).unwrap_err().to_string();
    assert!(error.contains("herdr-ui"), "{error}");
}

#[test]
fn update_persists_and_reloads() {
    let dir = TempDir::new();
    let path = dir.join("prefs.json");
    let store = Store::open(&path).unwrap();
    store
        .update(|v| {
            v.window_theme = "dark".into();
            v.color_scheme = "gruvbox".into();
            v.font_size = 15.0;
        })
        .unwrap();

    let got = Store::open(&path).unwrap().settings();
    assert_eq!(got.window_theme, "dark");
    assert_eq!(got.color_scheme, "gruvbox");
    assert_eq!(got.font_size, 15.0);
}

#[test]
fn terminal_behavior_round_trips() {
    let dir = TempDir::new();
    let path = dir.join("prefs.json");
    let store = Store::open(&path).unwrap();
    let got = store.settings();
    assert!(got.font_family.is_empty() && !got.option_as_alt);
    assert_eq!(got.cursor, "block");
    assert!(got.cursor_blink);

    store
        .update(|v| {
            v.font_family = "Menlo".into();
            v.option_as_alt = true;
            v.cursor = "bar".into();
            v.cursor_blink = false;
        })
        .unwrap();
    let got = Store::open(&path).unwrap().settings();
    assert_eq!(got.font_family, "Menlo");
    assert!(got.option_as_alt && !got.cursor_blink);
    assert_eq!(got.cursor, "bar");

    fs::write(&path, r#"{"cursor_style":"beam"}"#).unwrap();
    let got = Store::open(&path).unwrap().settings();
    assert_eq!(got.cursor, "block");
}

#[test]
fn invalid_values_fall_back_to_defaults() {
    let dir = TempDir::new();
    let path = dir.join("prefs.json");
    fs::write(
        &path,
        r#"{"window_theme":"neon","font_size":99,"future":"kept"}"#,
    )
    .unwrap();
    let store = Store::open(&path).unwrap();
    let got = store.settings();
    assert_eq!(got.window_theme, "system");
    assert_eq!(got.color_scheme, "herdr");
    assert_eq!(got.font_size, 13.0);

    let persisted = store.update(|_| {}).unwrap();
    assert_eq!(persisted, got);
    assert!(read_text(&path).contains(r#""future": "kept""#));
}

#[test]
fn values_of_the_wrong_type_keep_defaults() {
    let dir = TempDir::new();
    let path = dir.join("prefs.json");
    fs::write(
        &path,
        json!({
            "window_theme": null,
            "color_scheme": ["herdr"],
            "font_family": 13,
            "font_size": "13",
            "font_weight": 400.0,
            "line_height": 1.5,
            "copy_on_select": "yes",
            "minimum_contrast": 4.5,
            "option_as_alt": null,
            "cursor_style": true,
            "cursor_blink": 1,
            "startup_mode": 3,
            "agent_view": {},
            "share_reminders": "true"
        })
        .to_string(),
    )
    .unwrap();
    let expected = Settings {
        line_height: 1.5,
        minimum_contrast: 4.5,
        ..Settings::default()
    };
    assert_eq!(Store::open(&path).unwrap().settings(), expected);
}

#[test]
fn values_outside_their_range_keep_defaults() {
    let dir = TempDir::new();
    let path = dir.join("prefs.json");
    fs::write(
        &path,
        json!({
            "font_size": 7.5,
            "font_weight": 90,
            "line_height": 2.01,
            "minimum_contrast": 0.5,
            "cursor_style": "beam",
            "startup_mode": "sometimes",
            "toast_delivery": "loud",
            "toast_position": "middle",
            "toast_delay_seconds": 3601
        })
        .to_string(),
    )
    .unwrap();
    let got = Store::open(&path).unwrap().settings();
    assert_eq!(got, Settings::default());
    // The other end of each range is valid.
    fs::write(
        &path,
        json!({
            "font_size": 48,
            "font_weight": 900,
            "line_height": 2,
            "minimum_contrast": 21,
            "toast_delay_seconds": 3600
        })
        .to_string(),
    )
    .unwrap();
    let got = Store::open(&path).unwrap().settings();
    assert_eq!(got.font_size, 48.0);
    assert_eq!(got.font_weight, 900);
    assert_eq!(got.line_height, 2.0);
    assert_eq!(got.minimum_contrast, 21.0);
    assert_eq!(got.toast.delay_seconds, 3600);
}

#[test]
fn files_that_are_not_settings_objects_keep_defaults() {
    let dir = TempDir::new();
    for text in ["", "not json {", "[]", "3", r#""text""#, "null"] {
        let path = dir.join("prefs.json");
        fs::write(&path, text).unwrap();
        let store = Store::open(&path).unwrap();
        assert_eq!(store.settings(), Settings::default(), "{text:?}");
    }
}

#[test]
fn saves_numbers_and_order_as_the_go_app_does() {
    let dir = TempDir::new();
    let path = dir.join("prefs.json");
    let store = Store::open(&path).unwrap();
    store
        .update(|v| {
            v.font_size = 13.0;
            v.line_height = 1.1;
            v.minimum_contrast = 4.5;
        })
        .unwrap();
    let text = read_text(&path);
    assert!(text.contains(r#""font_size": 13,"#), "{text}");
    assert!(text.contains(r#""font_weight": 400,"#), "{text}");
    assert!(text.contains(r#""line_height": 1.1,"#), "{text}");
    assert!(text.contains(r#""minimum_contrast": 4.5,"#), "{text}");
    assert!(text.ends_with("}\n"), "{text}");
    let keys: Vec<&str> = text
        .lines()
        .filter_map(|line| line.trim_start().strip_prefix('"'))
        .map(|rest| rest.split('"').next().unwrap())
        .collect();
    let mut sorted = keys.clone();
    sorted.sort_unstable();
    assert_eq!(keys, sorted, "keys are written in sorted order");

    // Go's own file reads back the same.
    fs::write(
        &path,
        r#"{"font_size": 14, "line_height": 1.25, "font_weight": 500}"#,
    )
    .unwrap();
    let got = Store::open(&path).unwrap().settings();
    assert_eq!(got.font_size, 14.0);
    assert_eq!(got.line_height, 1.25);
    assert_eq!(got.font_weight, 500);
}

#[test]
fn toast_follows_herdr_until_chosen_here() {
    let dir = TempDir::new();
    let config = dir.join("config.toml");
    fs::write(
        &config,
        "[ui.toast]\ndelivery = \"system\"\ndelay_seconds = 3\n[ui.toast.herdr]\nposition = \"top-left\"\n",
    )
    .unwrap();
    let path = dir.join("prefs.json");
    let store = Store::open(&path).unwrap();
    store.inherit_toast(herdr_toast(&config));
    assert_eq!(
        store.settings().toast,
        Toast {
            delivery: "system".into(),
            position: "top-left".into(),
            delay_seconds: 3
        }
    );

    // An unrelated change must not pin the inherited values.
    store.update(|v| v.font_size = 15.0).unwrap();
    let text = read_text(&path);
    assert!(!text.contains("toast_"), "{text}");
    assert!(
        !text.contains("top-left") && !text.contains("delay"),
        "{text}"
    );

    store.update(|v| v.toast.delivery = "herdr".into()).unwrap();
    let text = read_text(&path);
    assert!(text.contains(r#""toast_delivery": "herdr""#), "{text}");
    assert!(
        !text.contains("toast_position") && !text.contains("toast_delay"),
        "{text}"
    );

    let again = Store::open(&path).unwrap();
    again.inherit_toast(Toast {
        delivery: "off".into(),
        position: "bottom-left".into(),
        delay_seconds: 0,
    });
    assert_eq!(
        again.settings().toast,
        Toast {
            delivery: "herdr".into(),
            position: "bottom-left".into(),
            delay_seconds: 0
        }
    );
}

#[test]
fn toast_values_chosen_here_survive_a_reload() {
    let dir = TempDir::new();
    let path = dir.join("prefs.json");
    let store = Store::open(&path).unwrap();
    store
        .update(|v| {
            v.toast.delivery = "off".into();
            v.toast.position = "top-right".into();
            v.toast.delay_seconds = 60;
        })
        .unwrap();
    let again = Store::open(&path).unwrap();
    again.inherit_toast(Toast {
        delivery: "system".into(),
        position: "bottom-left".into(),
        delay_seconds: 1,
    });
    assert_eq!(again.settings().toast, store.settings().toast);
    assert_eq!(again.settings().toast.delay_seconds, 60);
}

#[test]
fn herdr_toast_reads_legacy_and_ignores_invalid() {
    let dir = TempDir::new();
    let config = dir.join("config.toml");
    let unset = Toast {
        delivery: String::new(),
        position: String::new(),
        delay_seconds: -1,
    };
    for (text, want) in [
        (
            "[ui.toast]\nenabled = true\n",
            Toast {
                delivery: "herdr".into(),
                ..unset.clone()
            },
        ),
        (
            "[ui.toast]\nenabled = false\n",
            Toast {
                delivery: "off".into(),
                ..unset.clone()
            },
        ),
        (
            "[ui.toast]\ndelivery = \"terminal\"\n",
            Toast {
                delivery: "herdr".into(),
                ..unset.clone()
            },
        ),
        (
            "[ui.toast]\ndelivery = \"loud\"\ndelay_seconds = 9999\n",
            unset.clone(),
        ),
        (
            "[ui.toast.herdr]\nposition = \"middle\"\n[keys]\nprefix = 1",
            unset.clone(),
        ),
        ("not toml [", unset.clone()),
        ("[ui]\n[ui.toast]\ndelivery = 1\n", unset.clone()),
        ("[ui]\n[ui.toast]\ndelay_seconds = \"3\"\n", unset.clone()),
        ("[ui]\n[ui.toast]\ndelay_seconds = 3.0\n", unset.clone()),
        ("[ui]\ntoast = \"off\"\n", unset.clone()),
        ("[ui]\n[ui.toast]\nenabled = \"yes\"\n", unset.clone()),
        ("[ui]\n[ui.toast.herdr]\nposition = 4\n", unset.clone()),
        ("[ui]\n[ui.toast]\ndelay_seconds = -5\n", unset.clone()),
    ] {
        fs::write(&config, text).unwrap();
        assert_eq!(herdr_toast(&config), want, "{text:?}");
    }
    assert_eq!(herdr_toast(dir.join("missing.toml")), unset);
}

#[test]
fn herdr_toast_reads_every_valid_setting() {
    let dir = TempDir::new();
    let config = dir.join("config.toml");
    fs::write(
        &config,
        "[ui.toast]\ndelivery = \"off\"\ndelay_seconds = 0\n[ui.toast.herdr]\nposition = \"bottom-left\"\n",
    )
    .unwrap();
    assert_eq!(
        herdr_toast(&config),
        Toast {
            delivery: "off".into(),
            position: "bottom-left".into(),
            delay_seconds: 0
        }
    );
    // An inline table says the same as a [ui.toast] header.
    fs::write(&config, "ui = { toast = { delivery = \"system\", herdr = { position = \"top-right\" }, delay_seconds = 3600 } }").unwrap();
    assert_eq!(
        herdr_toast(&config),
        Toast {
            delivery: "system".into(),
            position: "top-right".into(),
            delay_seconds: 3600
        }
    );
}

#[test]
fn legacy_notifications_off_means_delivery_off() {
    let dir = TempDir::new();
    let path = dir.join("prefs.json");
    fs::write(&path, r#"{"notifications":false}"#).unwrap();
    let store = Store::open(&path).unwrap();
    store.inherit_toast(Toast {
        delivery: "system".into(),
        position: String::new(),
        delay_seconds: -1,
    });
    assert_eq!(store.settings().toast.delivery, "off");

    // The earlier switch left on, or unreadable, follows Herdr as before.
    for text in [r#"{"notifications":true}"#, r#"{"notifications":"false"}"#] {
        fs::write(&path, text).unwrap();
        let store = Store::open(&path).unwrap();
        store.inherit_toast(Toast {
            delivery: "system".into(),
            ..herdr_toast(dir.join("missing.toml"))
        });
        assert_eq!(store.settings().toast.delivery, "system", "{text}");
    }

    // A delivery named here, even an invalid one, replaces the earlier switch.
    fs::write(&path, r#"{"notifications":false,"toast_delivery":"loud"}"#).unwrap();
    let store = Store::open(&path).unwrap();
    store.inherit_toast(Toast {
        delivery: "system".into(),
        ..herdr_toast(dir.join("missing.toml"))
    });
    assert_eq!(store.settings().toast.delivery, "system");
}

#[test]
fn startup_and_layouts_persist() {
    let dir = TempDir::new();
    let path = dir.join("prefs.json");
    let store = Store::open(&path).unwrap();
    let got = store.settings();
    assert_eq!(got.startup_mode, "auto");
    assert_eq!(got.agent_view, "all");
    assert!(!got.share_reminders);

    store
        .update(|v| {
            v.startup_mode = "plain".into();
            v.agent_view = "working".into();
            v.share_reminders = true;
        })
        .unwrap();
    let root = json!({"type": "pane", "cwd": "/src"});
    store
        .save_layout_template(LayoutTemplate {
            name: "Review".into(),
            root: root.clone(),
        })
        .unwrap();
    // Saving a layout again replaces the earlier one instead of adding it.
    store
        .save_layout_template(LayoutTemplate {
            name: "Review".into(),
            root: root.clone(),
        })
        .unwrap();
    store
        .save_layout_template(LayoutTemplate {
            name: "Build".into(),
            root: root.clone(),
        })
        .unwrap();

    let reopened = Store::open(&path).unwrap();
    let got = reopened.settings();
    assert_eq!(got.startup_mode, "plain");
    assert_eq!(got.agent_view, "working");
    assert!(got.share_reminders);
    let layouts = reopened.layout_templates();
    let names: Vec<&str> = layouts.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["Review", "Build"]);
    assert_eq!(layouts[0].root, root);

    reopened.delete_layout_template("Review").unwrap();
    let layouts = reopened.layout_templates();
    let names: Vec<&str> = layouts.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["Build"]);

    fs::write(&path, r#"{"startup_mode":"sometimes"}"#).unwrap();
    assert_eq!(Store::open(&path).unwrap().settings().startup_mode, "auto");
}

#[test]
fn deleting_the_last_layout_clears_the_saved_list() {
    let dir = TempDir::new();
    let path = dir.join("prefs.json");
    let store = Store::open(&path).unwrap();
    store
        .save_layout_template(LayoutTemplate {
            name: "Review".into(),
            root: json!({"type": "pane"}),
        })
        .unwrap();
    assert!(read_text(&path).contains(r#""layout_templates""#));

    store.delete_layout_template("Review").unwrap();
    assert_eq!(read_json(&path)["layout_templates"], json!([]));
    let reopened = Store::open(&path).unwrap();
    assert!(reopened.layout_templates().is_empty());
    reopened.delete_layout_template("Review").unwrap();
    assert_eq!(read_json(&path)["layout_templates"], json!([]));
}

#[test]
fn layout_templates_keep_their_json_as_written() {
    let dir = TempDir::new();
    let path = dir.join("prefs.json");
    fs::write(
        &path,
        json!({
            "layout_templates": [
                {"name": "Kept", "root": {"type": "pane", "cwd": "/src", "env": {"A": 1}, "ratio": 0.25}},
                {"name": "NoRoot"},
                {"name": "", "root": {"type": "pane"}},
                {"name": "NullRoot", "root": null}
            ]
        })
        .to_string(),
    )
    .unwrap();
    let layouts = Store::open(&path).unwrap().layout_templates();
    let names: Vec<&str> = layouts.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["Kept", "NullRoot"]);
    assert_eq!(layouts[0].root["env"]["A"], 1);
    assert_eq!(layouts[1].root, Value::Null);

    // A list this version cannot read keeps the file's entry until layouts are
    // saved over it.
    for text in [
        r#"{"layout_templates":{"name":"Review","root":{}}}"#,
        r#"{"layout_templates":[{"root":{}}]}"#,
        r#"{"layout_templates":[{"name":"Review","root":{}},"x"]}"#,
    ] {
        fs::write(&path, text).unwrap();
        let store = Store::open(&path).unwrap();
        assert!(store.layout_templates().is_empty(), "{text}");
        store.update(|_| {}).unwrap();
        let saved: Value = serde_json::from_str(&read_text(&path)).unwrap();
        assert_eq!(
            saved["layout_templates"],
            serde_json::from_str::<Value>(text).unwrap()["layout_templates"],
            "{text}"
        );
    }
}

#[test]
fn memory_store_writes_nothing() {
    let dir = TempDir::new();
    let store = Store::memory();
    assert!(store.path.is_none());
    let got = store
        .update(|v| {
            v.startup_mode = "plain".into();
            v.toast.delivery = "system".into();
        })
        .unwrap();
    assert_eq!(got.startup_mode, "plain");
    assert_eq!(store.settings().startup_mode, "plain");
    assert_eq!(store.settings().toast.delivery, "system");
    store
        .save_layout_template(LayoutTemplate {
            name: "Review".into(),
            root: json!({"type": "pane"}),
        })
        .unwrap();
    assert_eq!(store.layout_templates()[0].name, "Review");
    assert_eq!(
        fs::read_dir(&dir.0).unwrap().count(),
        0,
        "the memory store wrote a file"
    );
}

#[test]
fn a_failed_save_keeps_the_values_applied() {
    let dir = TempDir::new();
    let path = dir.join("settings").join("prefs.json");
    let store = Store::open(&path).unwrap();
    // A file now stands where the settings directory should be, so the directory
    // cannot be made.
    fs::write(dir.join("settings"), "not a directory").unwrap();
    let error = store.update(|v| v.font_size = 16.0).unwrap_err();
    assert!(matches!(error, Error::Write { .. }), "{error:?}");
    assert_eq!(store.settings().font_size, 16.0);
    assert!(!path.exists());
}

#[test]
fn validators_know_their_values() {
    for mode in ["auto", "herdr", "plain"] {
        assert!(valid_startup_mode(mode));
    }
    for mode in ["", "AUTO", "herdo", "system"] {
        assert!(!valid_startup_mode(mode));
    }
    for cursor in ["block", "bar", "underline"] {
        assert!(valid_cursor(cursor));
    }
    for cursor in ["", "Block", "beam", "blocky"] {
        assert!(!valid_cursor(cursor));
    }
}

#[test]
fn auto_check_updates_defaults_true_and_persists_false() {
    let dir = TempDir::new();
    let path = dir.join("prefs.json");
    let store = Store::open(&path).unwrap();
    assert!(store.settings().auto_check_updates);

    store
        .update(|v| {
            v.auto_check_updates = false;
        })
        .unwrap();
    assert!(!store.settings().auto_check_updates);

    let reopened = Store::open(&path).unwrap();
    assert!(!reopened.settings().auto_check_updates);

    let bad_path = dir.join("bad_prefs.json");
    fs::write(&bad_path, r#"{"auto_check_updates":"yes"}"#).unwrap();
    assert!(
        Store::open(&bad_path)
            .unwrap()
            .settings()
            .auto_check_updates
    );
}
