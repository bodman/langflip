//! LangFlip desktop entry point (`T011`).
//!
//! Runs as a background Windows GUI-subsystem tray utility (zero console window
//! on normal launch; attaches to parent console if `--metrics` is passed) or as a
//! macOS menu bar app.

#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

use std::path::PathBuf;
use std::process::ExitCode;

use langflip_core::config::AppConfig;

#[cfg(target_os = "macos")]
mod mac_main;
#[cfg(any(target_os = "windows", target_os = "macos"))]
mod runtime;

fn main() -> ExitCode {
    let metrics = std::env::args().any(|a| a == "--metrics");

    #[cfg(target_os = "windows")]
    if metrics {
        langflip_platform_win::tray::attach_parent_console();
    }

    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(PathBuf::from));
    let os_config_dir = os_config_dir();

    let (config, loaded_path) = match AppConfig::load_with_precedence_and_defaults(
        exe_dir.as_deref(),
        os_config_dir.as_deref(),
        os_default_config(),
    ) {
        Ok(res) => res,
        Err(err) => {
            eprintln!("langflip: configuration error: {err}");
            return ExitCode::FAILURE;
        }
    };

    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        let _ = (config, loaded_path, metrics);
        eprintln!(
            "langflip: only Windows 11 and macOS are supported. Run `./scripts/cargo.sh test --workspace --locked` on Linux for core tests."
        );
        ExitCode::SUCCESS
    }

    #[cfg(target_os = "windows")]
    {
        win_main::run(config, loaded_path, os_config_dir, metrics)
    }

    #[cfg(target_os = "macos")]
    {
        mac_main::run(config, loaded_path, os_config_dir, metrics)
    }
}

/// Settings used when `langflip.toml` is missing or omits them.
fn os_default_config() -> AppConfig {
    #[cfg(target_os = "macos")]
    {
        AppConfig {
            hotkey: langflip_platform_mac::keymap::DEFAULT_HOTKEY,
            ..AppConfig::default()
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        AppConfig::default()
    }
}

fn os_config_dir() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        std::env::var_os("APPDATA").map(PathBuf::from)
    }
    #[cfg(target_os = "macos")]
    {
        std::env::var_os("HOME").map(|h| PathBuf::from(h).join("Library/Application Support"))
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
    }
}

#[cfg(target_os = "windows")]
mod win_main {
    use std::path::PathBuf;
    use std::process::ExitCode;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, AtomicU64};
    use std::sync::mpsc::{self, sync_channel};
    use std::thread;

    use langflip_core::config::AppConfig;
    use langflip_core::engine::ConversionEngine;
    use langflip_core::ports::{
        InputListener, LayoutController, ListenerShutdown, SettingsSnapshot, TrayHost,
    };
    use langflip_platform_win::autostart::sync_auto_start;
    use langflip_platform_win::focus::WinFocusObserver;
    use langflip_platform_win::hook::WinInputListener;
    use langflip_platform_win::injector::WinInputInjector;
    use langflip_platform_win::layout::WinLayoutController;
    use langflip_platform_win::tray::{SingleInstanceGuard, WinTrayHost};

    use crate::runtime::{
        EVENT_QUEUE_CAPACITY, PendingUpdate, print_config, resolve_configured_layouts, run_worker,
        save_settings,
    };

    pub fn run(
        mut config: AppConfig,
        loaded_path: Option<PathBuf>,
        os_config_dir: Option<PathBuf>,
        metrics: bool,
    ) -> ExitCode {
        let _single_instance = match SingleInstanceGuard::acquire() {
            Ok(Some(guard)) => guard,
            Ok(None) => {
                if metrics {
                    eprintln!("langflip: already running.");
                }
                return ExitCode::SUCCESS;
            }
            Err(err) => {
                eprintln!("langflip: mutex error: {err}");
                return ExitCode::FAILURE;
            }
        };

        let mut layouts = WinLayoutController::new();
        let installed = match layouts.list_installed_layouts() {
            Ok(list) => list,
            Err(err) => {
                eprintln!("langflip: failed to enumerate installed layouts: {err}");
                return ExitCode::FAILURE;
            }
        };

        resolve_configured_layouts(&installed, &mut config);

        if let Err(err) = sync_auto_start(config.auto_start) {
            eprintln!("langflip: warning: {err}");
        }

        if metrics {
            print_config(&config);
        }

        let (tx, rx) = sync_channel(EVENT_QUEUE_CAPACITY);
        let overflow_flag = Arc::new(AtomicBool::new(false));
        let latest_seq = Arc::new(AtomicU64::new(0));
        let max_callback_us = Arc::new(AtomicU64::new(0));

        let listener = WinInputListener::new(layouts.hkl_map_snapshot(), max_callback_us.clone());
        let hotkey = config.hotkey;
        let (ready_tx, ready_rx) = mpsc::channel();

        let overflow_for_hook = overflow_flag.clone();
        let seq_for_hook = latest_seq.clone();
        let hook_thread = thread::spawn(move || {
            if let Err(err) = listener.run(
                hotkey,
                tx,
                overflow_for_hook,
                seq_for_hook,
                move |shutdown| {
                    let _ = ready_tx.send(shutdown);
                },
            ) {
                eprintln!("langflip: input listener error: {err}");
            }
        });

        let Ok(shutdown_handle) = ready_rx.recv() else {
            eprintln!("langflip: input listener failed to initialize");
            return ExitCode::FAILURE;
        };

        // Shared live-config update slot read by the worker thread on each event.
        let pending_update = PendingUpdate::default();
        let pending_for_worker = pending_update.clone();

        let worker_config = config.clone();
        let worker_thread = thread::spawn(move || {
            let mut engine = ConversionEngine::new(worker_config, overflow_flag, latest_seq);
            let mut injector = WinInputInjector;
            let focus = WinFocusObserver;

            run_worker(
                &mut engine,
                &rx,
                &pending_for_worker,
                &mut injector,
                &mut layouts,
                &focus,
                metrics.then_some(&*max_callback_us),
            );
        });

        let initial_snapshot = SettingsSnapshot {
            installed_layouts: installed,
            layouts: config.layouts.clone(),
            hotkey: config.hotkey,
            auto_start: config.auto_start,
        };

        let mut active_config = config;
        let shutdown_for_save = shutdown_handle.clone();
        let shutdown_for_exit = shutdown_handle.clone();

        let tray_res = WinTrayHost.run(
            initial_snapshot,
            move |new_pair, new_hotkey, new_auto_start| {
                save_settings(
                    &mut active_config,
                    loaded_path.as_deref(),
                    os_config_dir.as_deref(),
                    (new_pair, new_hotkey, new_auto_start),
                    &pending_update,
                    sync_auto_start,
                )?;
                shutdown_for_save.update_hotkey(new_hotkey);
                Ok(())
            },
            move || {
                shutdown_for_exit.stop();
            },
        );

        shutdown_handle.stop();
        let _ = hook_thread.join();
        let _ = worker_thread.join();

        if let Err(err) = tray_res {
            eprintln!("langflip: tray error: {err}");
            return ExitCode::FAILURE;
        }
        ExitCode::SUCCESS
    }
}
