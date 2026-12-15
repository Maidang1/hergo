//! Main binary entry point for `herdr-ui`: launches the GPUI desktop app and
//! connects to `herdr-core` (`hc`) via the pure-Rust framed socket protocol.

mod menus;
mod notifications;
mod supervisor;
mod updater;

use std::sync::{Arc, Mutex};

use clap::Parser;
use gpui::{
    App, Bounds, Size, TitlebarOptions, WindowBounds, WindowHandle, WindowOptions, point,
    prelude::*, px, size,
};
use herdr_core_client::CoreTarget;
use herdr_prefs::Store as PrefsStore;
use herdr_ui_views::state::AppUpdateState;
use herdr_ui_views::window::{
    AppPlatformHooks, MainWindow, MainWindowConfig, PlainWindow, PlainWindowConfig, WindowCoreEvent,
};
use supervisor::{CoreSupervisor, SupervisorEvent};
use updater::UpdateSupervisor;

#[derive(Debug, Parser)]
#[command(
    name = "herdr-ui",
    version,
    about = "Native GPUI desktop UI for herdr-core"
)]
struct CliArgs {
    /// Start directly in plain local-shell mode without sidebar.
    #[arg(long)]
    plain: bool,
    /// Connect to an explicit herdr-core socket or named pipe path.
    #[arg(long)]
    socket: Option<std::path::PathBuf>,
    /// Named herdr-core session (`HC_SESSION`).
    #[arg(long)]
    session: Option<String>,
    /// Explicit path to `hc` / `herdr-core` binary.
    #[arg(long)]
    hc_bin: Option<std::path::PathBuf>,
    /// Connect only; do not auto-start `hc server`.
    #[arg(long)]
    connect: bool,
}

#[derive(Clone)]
enum ActiveWindow {
    Main(WindowHandle<MainWindow>),
    Plain(WindowHandle<PlainWindow>),
}

#[derive(Default)]
struct WindowRegistry {
    windows: Vec<ActiveWindow>,
    latest_lifecycle: Option<WindowCoreEvent>,
    latest_update: Option<AppUpdateState>,
}

fn main() {
    let args = CliArgs::parse();

    let env_filter = tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| {
        tracing_subscriber::EnvFilter::new(
            "herdr_ui=info,herdr_ui_views=info,herdr_core_client=info,warn",
        )
    });
    tracing_subscriber::fmt().with_env_filter(env_filter).init();

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("failed to build Tokio runtime");
    // Keep `runtime` owned on `main()`'s stack so it outlives the `run` startup callback.
    let tokio_handle = runtime.handle().clone();

    let prefs = Arc::new(PrefsStore::open_default().unwrap_or_else(|err| {
        tracing::warn!("falling back to in-memory preferences: {err}");
        PrefsStore::memory()
    }));

    let target = CoreTarget {
        socket: args.socket,
        session: args.session,
        hc_bin: args.hc_bin,
        connect_only: args.connect,
    };
    let start_plain = args.plain || prefs.settings().startup_mode == "plain";

    gpui_platform::application()
        .with_assets(herdr_design::Assets)
        .run(move |cx: &mut App| {
            gpui_component::init(cx);
            menus::install_menus_and_keybindings(cx);

            let (supervisor, mut event_rx) = CoreSupervisor::spawn(&tokio_handle, target.clone());
            let (updater, mut update_rx) =
                UpdateSupervisor::spawn(&tokio_handle, Arc::clone(&prefs));
            let registry = Arc::new(Mutex::new(WindowRegistry::default()));

            let hook_deps = HookDeps {
                tokio: tokio_handle.clone(),
                target: target.clone(),
                prefs: Arc::clone(&prefs),
                supervisor,
                updater,
                registry: Arc::clone(&registry),
            };
            let hooks = build_hooks(&hook_deps, true);

            if start_plain {
                open_plain_window(
                    cx,
                    PlainWindowConfig {
                        tokio: tokio_handle,
                        target,
                        prefs: Arc::clone(&prefs),
                        hooks,
                    },
                    &registry,
                );
            } else {
                open_main_window(
                    cx,
                    MainWindowConfig {
                        tokio: tokio_handle,
                        target,
                        prefs: Arc::clone(&prefs),
                        hooks,
                    },
                    &registry,
                );
            }

            let registry_pump = Arc::clone(&registry);
            cx.spawn(async move |cx| {
                while let Some(ev) = event_rx.recv().await {
                    let mapped = map_supervisor_event(ev);
                    let snapshot = {
                        let mut guard = registry_pump.lock().unwrap();
                        if matches!(
                            mapped,
                            WindowCoreEvent::Connecting
                                | WindowCoreEvent::Connected { .. }
                                | WindowCoreEvent::Disconnected { .. }
                        ) {
                            guard.latest_lifecycle = Some(mapped.clone());
                        }
                        guard.windows.clone()
                    };
                    let mut had_stale = false;
                    for win in snapshot {
                        let res = match win {
                            ActiveWindow::Main(handle) => {
                                let m = mapped.clone();
                                handle.update(cx, |main_win, window, cx| {
                                    main_win.apply_core_event(m, window, cx);
                                })
                            }
                            ActiveWindow::Plain(handle) => {
                                let m = mapped.clone();
                                handle.update(cx, |plain_win, window, cx| {
                                    plain_win.apply_core_event(m, window, cx);
                                })
                            }
                        };
                        if res.is_err() {
                            had_stale = true;
                        }
                    }
                    if had_stale {
                        let mut guard = registry_pump.lock().unwrap();
                        guard.windows.retain(|win| match win {
                            ActiveWindow::Main(h) => h.update(cx, |_, _, _| {}).is_ok(),
                            ActiveWindow::Plain(h) => h.update(cx, |_, _, _| {}).is_ok(),
                        });
                    }
                }
            })
            .detach();

            let update_registry_pump = Arc::clone(&registry);
            cx.spawn(async move |cx| {
                while let Some(update_state) = update_rx.recv().await {
                    let snapshot = {
                        let mut guard = update_registry_pump.lock().unwrap();
                        guard.latest_update = Some(update_state.clone());
                        guard.windows.clone()
                    };
                    let mut had_stale = false;
                    for win in snapshot {
                        if let ActiveWindow::Main(handle) = win {
                            let state = update_state.clone();
                            if handle
                                .update(cx, |main_win, _, cx| {
                                    main_win.apply_update_state(state, cx);
                                })
                                .is_err()
                            {
                                had_stale = true;
                            }
                        }
                    }
                    if had_stale {
                        let mut guard = update_registry_pump.lock().unwrap();
                        guard.windows.retain(|win| match win {
                            ActiveWindow::Main(h) => h.update(cx, |_, _, _| {}).is_ok(),
                            ActiveWindow::Plain(h) => h.update(cx, |_, _, _| {}).is_ok(),
                        });
                    }
                }
            })
            .detach();
        });
}

#[derive(Clone)]
struct HookDeps {
    tokio: tokio::runtime::Handle,
    target: CoreTarget,
    prefs: Arc<PrefsStore>,
    supervisor: CoreSupervisor,
    updater: UpdateSupervisor,
    registry: Arc<Mutex<WindowRegistry>>,
}

fn build_hooks(deps: &HookDeps, allow_window_spawning: bool) -> AppPlatformHooks {
    let sup_reconn = deps.supervisor.clone();
    let sup_switch = deps.supervisor.clone();
    let upd_check = deps.updater.clone();
    let upd_install = deps.updater.clone();
    let upd_cancel = deps.updater.clone();
    let upd_auto = deps.updater.clone();

    let on_open_plain: Arc<dyn Fn(&mut App) + Send + Sync> = if allow_window_spawning {
        let child_deps = deps.clone();
        Arc::new(move |cx| {
            let hooks = build_hooks(&child_deps, false);
            open_plain_window(
                cx,
                PlainWindowConfig {
                    tokio: child_deps.tokio.clone(),
                    target: child_deps.target.clone(),
                    prefs: Arc::clone(&child_deps.prefs),
                    hooks,
                },
                &child_deps.registry,
            );
        })
    } else {
        Arc::new(|_| {})
    };

    let on_open_full: Arc<dyn Fn(&mut App) + Send + Sync> = if allow_window_spawning {
        let child_deps = deps.clone();
        Arc::new(move |cx| {
            let hooks = build_hooks(&child_deps, false);
            open_main_window(
                cx,
                MainWindowConfig {
                    tokio: child_deps.tokio.clone(),
                    target: child_deps.target.clone(),
                    prefs: Arc::clone(&child_deps.prefs),
                    hooks,
                },
                &child_deps.registry,
            );
        })
    } else {
        Arc::new(|_| {})
    };

    AppPlatformHooks {
        on_reconnect: Arc::new(move || {
            sup_reconn.request_reconnect();
        }),
        on_switch_target: Arc::new(move |next_target| {
            sup_switch.switch_target(next_target);
        }),
        on_notify: Arc::new(|title, body| {
            notifications::send_system_notification(&title, &body);
        }),
        on_open_plain,
        on_open_full,
        on_quit: Arc::new(|cx| cx.quit()),
        on_check_updates: Arc::new(move || {
            upd_check.check_now();
        }),
        on_install_update: Arc::new(move || {
            upd_install.download_and_install();
        }),
        on_cancel_update: Arc::new(move || {
            upd_cancel.cancel_download();
        }),
        on_restart_for_update: Arc::new(|path, cx| {
            if let Some(path) = path {
                cx.set_restart_path(path);
            }
            cx.restart();
        }),
        on_auto_check_updates_changed: Arc::new(move |enabled| {
            upd_auto.set_auto_check(enabled);
        }),
    }
}

fn default_window_options(cx: &App, default_size: Size<gpui::Pixels>) -> WindowOptions {
    let bounds = Bounds::centered(None, default_size, cx);
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(size(px(820.0), px(560.0))),
        titlebar: Some(TitlebarOptions {
            title: Some("Herdr UI".into()),
            appears_transparent: true,
            traffic_light_position: Some(point(px(14.0), px(13.0))),
        }),
        ..Default::default()
    }
}

fn open_main_window(cx: &mut App, config: MainWindowConfig, registry: &Arc<Mutex<WindowRegistry>>) {
    let opts = default_window_options(cx, size(px(1200.0), px(800.0)));
    let task = cx.open_window(opts, |window, cx| {
        cx.new(|cx| MainWindow::new(config, window, cx))
    });
    let registry = Arc::clone(registry);
    cx.spawn(async move |cx| {
        if let Ok(handle) = task.await {
            let (replay_core, replay_update) = {
                let mut guard = registry.lock().unwrap();
                guard.windows.push(ActiveWindow::Main(handle));
                (guard.latest_lifecycle.clone(), guard.latest_update.clone())
            };
            if let Some(ev) = replay_core {
                let _ = handle.update(cx, |win, window, cx| {
                    win.apply_core_event(ev, window, cx);
                });
            }
            if let Some(update_state) = replay_update {
                let _ = handle.update(cx, |win, _, cx| {
                    win.apply_update_state(update_state, cx);
                });
            }
        }
    })
    .detach();
}

fn open_plain_window(
    cx: &mut App,
    config: PlainWindowConfig,
    registry: &Arc<Mutex<WindowRegistry>>,
) {
    let opts = default_window_options(cx, size(px(900.0), px(620.0)));
    let task = cx.open_window(opts, |window, cx| {
        cx.new(|cx| PlainWindow::new(config, window, cx))
    });
    let registry = Arc::clone(registry);
    cx.spawn(async move |cx| {
        if let Ok(handle) = task.await {
            let replay = {
                let mut guard = registry.lock().unwrap();
                guard.windows.push(ActiveWindow::Plain(handle));
                guard.latest_lifecycle.clone()
            };
            if let Some(ev) = replay {
                let _ = handle.update(cx, |win, window, cx| {
                    win.apply_core_event(ev, window, cx);
                });
            }
        }
    })
    .detach();
}

fn map_supervisor_event(ev: SupervisorEvent) -> WindowCoreEvent {
    match ev {
        SupervisorEvent::Connecting => WindowCoreEvent::Connecting,
        SupervisorEvent::Connected {
            epoch,
            client,
            version,
            snapshot_value,
        } => WindowCoreEvent::Connected {
            epoch,
            client,
            version,
            snapshot_value,
        },
        SupervisorEvent::SubscriptionEvent(msg) => WindowCoreEvent::Subscription(msg),
        SupervisorEvent::Disconnected { epoch, reason } => {
            WindowCoreEvent::Disconnected { epoch, reason }
        }
    }
}
