use std::time::{SystemTime, UNIX_EPOCH};

use super::{button, card, column, heading, muted, property, row, toggle};
use crate::state::{AppUpdateStatus, SettingsProps, UiAction, UiCommandSink};
use gpui::{AnyElement, App, Window, div, prelude::*, px, relative};
use herdr_design::Icon;

const SHORTCUTS: &[(&str, &str)] = &[
    ("New workspace", "⌘⇧N"),
    ("New terminal", "⌘T"),
    ("Close pane", "⌘W"),
    ("Split vertical / horizontal", "⌘D / ⌘⇧D"),
    ("Previous / next pane", "⌘[ / ⌘]"),
    ("Focus pane by direction", "⌥⌘ + arrow"),
    ("Toggle sidebar", "⌘B"),
    ("Pane details", "⌘I"),
    ("Jump to attention", "⌘J"),
    ("Find in terminal", "⌘F"),
    ("Next / previous match", "⌘G / ⌘⇧G"),
    ("Clear terminal", "⌘K"),
    ("Command palette", "⌘P"),
    ("Settings", "⌘,"),
];

pub fn render(
    props: &SettingsProps,
    sink: &UiCommandSink,
    _window: &mut Window,
    _cx: &mut App,
) -> AnyElement {
    let theme = &props.theme;
    let p = theme.palette;
    let update = &props.app_update;
    let release_url = update.release_url();

    let mut updates_card = card(theme)
        .child(
            row()
                .justify_between()
                .child(heading("Software updates"))
                .child(muted(theme, update.repo.clone())),
        )
        .child(muted(
            theme,
            "Checks GitHub Releases for new versions. Your herdr-core sessions keep running while Hergo restarts.",
        ))
        .child(toggle(
            props,
            sink,
            "settings-auto-check-updates",
            "Automatically check for updates",
            props.settings.auto_check_updates,
            |s| s.auto_check_updates = !s.auto_check_updates,
        ));

    updates_card = match &update.status {
        AppUpdateStatus::Idle => updates_card
            .child(property(theme, "Status", "Not checked yet"))
            .child(
                row()
                    .flex_wrap()
                    .child(button(
                        "about-check-updates",
                        "Check for Updates",
                        theme,
                        sink,
                        UiAction::CheckAppUpdates,
                        !props.busy,
                    ))
                    .child(button(
                        "about-github-releases",
                        "GitHub Releases",
                        theme,
                        sink,
                        UiAction::OpenExternalUrl(release_url),
                        true,
                    )),
            ),
        AppUpdateStatus::Checking => updates_card
            .child(
                row()
                    .py(px(2.))
                    .child(crate::motion::spinner(p.accent, px(13.)))
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(p.text)
                            .child("Checking GitHub Releases…"),
                    ),
            )
            .child(row().flex_wrap().child(button(
                "about-check-updates",
                "Checking…",
                theme,
                sink,
                UiAction::CheckAppUpdates,
                false,
            ))),
        AppUpdateStatus::UpToDate => updates_card
            .child(
                row()
                    .py(px(2.))
                    .child(Icon::Check.svg(p.success).size(px(14.)))
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(p.text)
                            .child(format!("You're up to date (v{})", update.current_version)),
                    ),
            )
            .child(
                row()
                    .flex_wrap()
                    .child(button(
                        "about-check-updates",
                        "Check Again",
                        theme,
                        sink,
                        UiAction::CheckAppUpdates,
                        !props.busy,
                    ))
                    .child(button(
                        "about-github-releases",
                        "GitHub Releases",
                        theme,
                        sink,
                        UiAction::OpenExternalUrl(release_url),
                        true,
                    )),
            ),
        AppUpdateStatus::Available(release) => {
            let mut details = Vec::new();
            if let Some(date) = &release.published_date {
                details.push(date.clone());
            }
            if let Some(size) = release.asset_size.filter(|s| *s > 0) {
                details.push(format_bytes(size));
            }
            if let Some(name) = &release.asset_name {
                details.push(name.clone());
            }

            let mut banner = column()
                .gap_1()
                .p(px(10.))
                .rounded(px(8.))
                .bg(gpui::Hsla::from(p.accent.alpha(0.10)))
                .border_1()
                .border_color(gpui::Hsla::from(p.accent.alpha(0.32)))
                .child(
                    row()
                        .child(Icon::Download.svg(p.accent).size(px(14.)))
                        .child(
                            div()
                                .text_size(px(12.5))
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(p.text)
                                .child(format!("Version v{} is available", release.version)),
                        ),
                );
            if !details.is_empty() {
                banner = banner.child(muted(theme, details.join(" · ")));
            }
            updates_card = updates_card.child(banner);

            if let Some(notes) = release
                .notes
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                updates_card = updates_card.child(
                    div()
                        .id("update-release-notes")
                        .max_h(px(140.))
                        .overflow_y_scroll()
                        .p(px(10.))
                        .rounded(px(6.))
                        .bg(p.inset.to_rgba())
                        .border_1()
                        .border_color(p.border)
                        .text_size(px(11.5))
                        .text_color(p.secondary)
                        .child(notes.to_owned()),
                );
            }

            if release.can_install {
                updates_card.child(
                    row()
                        .flex_wrap()
                        .child(button(
                            "about-install-update",
                            "Download & Install",
                            theme,
                            sink,
                            UiAction::DownloadAndInstallAppUpdate,
                            !props.busy,
                        ))
                        .child(button(
                            "about-view-release",
                            "View Release",
                            theme,
                            sink,
                            UiAction::OpenExternalUrl(release.release_url.clone()),
                            true,
                        ))
                        .child(button(
                            "about-check-updates",
                            "Check Again",
                            theme,
                            sink,
                            UiAction::CheckAppUpdates,
                            !props.busy,
                        )),
                )
            } else {
                if let Some(reason) = &release.install_unavailable_reason {
                    updates_card = updates_card.child(muted(theme, reason.clone()));
                }
                updates_card.child(
                    row()
                        .flex_wrap()
                        .child(button(
                            "about-download-github",
                            "Download on GitHub",
                            theme,
                            sink,
                            UiAction::OpenExternalUrl(release.release_url.clone()),
                            true,
                        ))
                        .child(button(
                            "about-check-updates",
                            "Check Again",
                            theme,
                            sink,
                            UiAction::CheckAppUpdates,
                            !props.busy,
                        )),
                )
            }
        }
        AppUpdateStatus::Downloading {
            release,
            downloaded,
            total,
        } => {
            let ratio = download_progress_ratio(*downloaded, *total);
            let progress_text = match total.filter(|t| *t > 0) {
                Some(total) => {
                    let pct = (downloaded.saturating_mul(100) / total).min(100);
                    format!(
                        "Downloading v{}… {} / {} ({pct}%)",
                        release.version,
                        format_bytes(*downloaded),
                        format_bytes(total)
                    )
                }
                None => format!(
                    "Downloading v{}… {}",
                    release.version,
                    format_bytes(*downloaded)
                ),
            };
            updates_card
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(p.text)
                        .child(progress_text),
                )
                .child(
                    div()
                        .w_full()
                        .h(px(6.))
                        .rounded_full()
                        .bg(p.inset.to_rgba())
                        .overflow_hidden()
                        .child(
                            div()
                                .h_full()
                                .rounded_full()
                                .bg(p.accent.to_rgba())
                                .w(relative(ratio)),
                        ),
                )
                .child(row().flex_wrap().child(button(
                    "about-cancel-update",
                    "Cancel",
                    theme,
                    sink,
                    UiAction::CancelAppUpdate,
                    true,
                )))
        }
        AppUpdateStatus::Installing { release } => updates_card.child(
            row()
                .py(px(2.))
                .child(crate::motion::spinner(p.accent, px(13.)))
                .child(div().text_size(px(12.)).text_color(p.text).child(format!(
                    "Verifying SHA-256 and installing v{}…",
                    release.version
                ))),
        ),
        AppUpdateStatus::ReadyToRestart { release, .. } => updates_card
            .child(
                row()
                    .py(px(2.))
                    .child(Icon::Check.svg(p.success).size(px(14.)))
                    .child(div().text_size(px(12.)).text_color(p.text).child(format!(
                        "Version v{} is installed and ready.",
                        release.version
                    ))),
            )
            .child(
                row()
                    .flex_wrap()
                    .child(button(
                        "about-restart-update",
                        "Restart to Update",
                        theme,
                        sink,
                        UiAction::RestartToApplyAppUpdate,
                        true,
                    ))
                    .child(button(
                        "about-view-release",
                        "View Release",
                        theme,
                        sink,
                        UiAction::OpenExternalUrl(release.release_url.clone()),
                        true,
                    )),
            ),
        AppUpdateStatus::Error { message, .. } => updates_card
            .child(muted(theme, message.clone()).text_color(p.danger))
            .child(
                row()
                    .flex_wrap()
                    .child(button(
                        "about-retry-updates",
                        "Retry Check",
                        theme,
                        sink,
                        UiAction::CheckAppUpdates,
                        !props.busy,
                    ))
                    .child(button(
                        "about-github-releases",
                        "Open GitHub Releases",
                        theme,
                        sink,
                        UiAction::OpenExternalUrl(release_url),
                        true,
                    )),
            ),
    };

    if let Some(ts) = update.last_checked_unix_secs {
        updates_card = updates_card.child(property(
            theme,
            "Last successful check",
            format_last_checked(ts, now_unix_secs()),
        ));
    }

    column()
        .child(
            card(theme)
                .child(heading("Herdr UI"))
                .child(muted(theme, "A native terminal workspace for the hc core."))
                .child(property(theme, "UI version", update.current_version.clone()))
                .child(property(
                    theme,
                    "Core version",
                    if props.core_runtime.version.is_empty() {
                        "Not connected"
                    } else {
                        &props.core_runtime.version
                    },
                ))
                .child(property(theme, "GitHub", update.repo.clone()))
                .child(muted(theme, "GPUI 0.3 · MIT license")),
        )
        .child(updates_card)
        .child(
            card(theme)
                .child(heading("Keyboard shortcuts"))
                .children(SHORTCUTS.iter().map(|(label, key)| {
                    row()
                        .justify_between()
                        .py(px(2.))
                        .child(div().text_size(px(12.)).child((*label).to_owned()))
                        .child(
                            div()
                                .px(px(6.))
                                .py(px(2.))
                                .rounded(px(4.))
                                .bg(theme.palette.inset.to_rgba())
                                .border_1()
                                .border_color(theme.palette.border)
                                .text_size(px(11.))
                                .text_color(theme.palette.secondary)
                                .child(*key),
                        )
                }))
                .child(muted(
                    theme,
                    "Shown with macOS key symbols: ⌘ Command, ⌥ Option, ⇧ Shift. Prefix bindings follow the current key configuration.",
                ))
                .child(button(
                    "about-shortcuts",
                    "Open shortcut reference",
                    theme,
                    sink,
                    UiAction::ToggleShortcutPanel,
                    true,
                )),
        )
        .into_any_element()
}

fn now_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

pub(crate) fn download_progress_ratio(downloaded: u64, total: Option<u64>) -> f32 {
    match total {
        Some(total) if total > 0 => (downloaded as f64 / total as f64).clamp(0.0, 1.0) as f32,
        _ => 0.0,
    }
}

pub(crate) fn format_bytes(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = 1024.0 * 1024.0;
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
    let b = bytes as f64;
    if b >= GIB {
        format!("{:.2} GB", b / GIB)
    } else if b >= MIB {
        format!("{:.1} MB", b / MIB)
    } else if b >= KIB {
        format!("{:.0} KB", b / KIB)
    } else {
        format!("{bytes} B")
    }
}

pub(crate) fn format_last_checked(checked_secs: u64, now_secs: u64) -> String {
    let elapsed = now_secs.saturating_sub(checked_secs);
    if elapsed < 60 {
        "Just now".into()
    } else if elapsed < 3600 {
        let mins = elapsed / 60;
        if mins == 1 {
            "1 minute ago".into()
        } else {
            format!("{mins} minutes ago")
        }
    } else if elapsed < 86_400 {
        let hours = elapsed / 3600;
        if hours == 1 {
            "1 hour ago".into()
        } else {
            format!("{hours} hours ago")
        }
    } else {
        let days = elapsed / 86_400;
        if days == 1 {
            "1 day ago".into()
        } else {
            format!("{days} days ago")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shortcuts_have_unique_nonempty_labels() {
        let labels: std::collections::BTreeSet<_> = SHORTCUTS
            .iter()
            .map(|(label, key)| {
                assert!(!key.is_empty());
                *label
            })
            .collect();
        assert_eq!(labels.len(), SHORTCUTS.len());
    }

    #[test]
    fn formats_byte_sizes_and_progress_ratios() {
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(2048), "2 KB");
        assert_eq!(format_bytes(5 * 1024 * 1024), "5.0 MB");
        assert_eq!(format_bytes(2 * 1024 * 1024 * 1024), "2.00 GB");

        assert_eq!(download_progress_ratio(50, Some(100)), 0.5);
        assert_eq!(download_progress_ratio(150, Some(100)), 1.0);
        assert_eq!(download_progress_ratio(50, None), 0.0);
        assert_eq!(download_progress_ratio(50, Some(0)), 0.0);
    }

    #[test]
    fn formats_relative_last_checked_times() {
        assert_eq!(format_last_checked(1000, 1020), "Just now");
        assert_eq!(format_last_checked(1000, 1060), "1 minute ago");
        assert_eq!(format_last_checked(1000, 1300), "5 minutes ago");
        assert_eq!(format_last_checked(1000, 4600), "1 hour ago");
        assert_eq!(format_last_checked(1000, 8200), "2 hours ago");
        assert_eq!(format_last_checked(1000, 87_400), "1 day ago");
        assert_eq!(format_last_checked(1000, 200_000), "2 days ago");
    }
}
