//! macOS entry point: AppKit on the main thread, the event tap and the engine on their own.

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64};
use std::sync::mpsc::{self, sync_channel};
use std::thread;

use langflip_core::config::AppConfig;
use langflip_core::engine::ConversionEngine;
use langflip_core::ports::{InputListener, ListenerShutdown, SettingsSnapshot, TrayHost};
use langflip_platform_mac::autostart::sync_auto_start;
use langflip_platform_mac::focus::MacFocusObserver;
use langflip_platform_mac::hook::{MacInputListener, request_accessibility};
use langflip_platform_mac::injector::MacInputInjector;
use langflip_platform_mac::instance::SingleInstanceGuard;
use langflip_platform_mac::layout::MacLayoutController;
use langflip_platform_mac::sources::LayoutTable;
use langflip_platform_mac::state::StateObserver;
use langflip_platform_mac::tray::MacTrayHost;
use objc2::MainThreadMarker;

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
            eprintln!("langflip: already running.");
            return ExitCode::SUCCESS;
        }
        Err(err) => {
            eprintln!("langflip: lock error: {err}");
            return ExitCode::FAILURE;
        }
    };
    let Some(mtm) = MainThreadMarker::new() else {
        eprintln!("langflip: must start on the main thread");
        return ExitCode::FAILURE;
    };

    let table = Arc::new(LayoutTable::load(mtm));
    let installed = table.installed();
    resolve_configured_layouts(&installed, &mut config);

    if let Err(err) = sync_auto_start(config.auto_start) {
        eprintln!("langflip: warning: {err}");
    }
    if metrics {
        print_config(&config);
    }
    if !request_accessibility() {
        eprintln!(
            "langflip: waiting for permission in System Settings > Privacy & Security > Accessibility"
        );
    }

    let (_state_observer, state) = StateObserver::install(mtm);
    let (tx, rx) = sync_channel(EVENT_QUEUE_CAPACITY);
    let overflow_flag = Arc::new(AtomicBool::new(false));
    let latest_seq = Arc::new(AtomicU64::new(0));
    let max_callback_us = Arc::new(AtomicU64::new(0));

    let listener = MacInputListener::new(state.clone(), max_callback_us.clone());
    let hotkey = config.hotkey;
    let (ready_tx, ready_rx) = mpsc::channel();
    let overflow_for_tap = overflow_flag.clone();
    let seq_for_tap = latest_seq.clone();
    thread::spawn(move || {
        let on_ready = move |shutdown| {
            let _ = ready_tx.send(shutdown);
        };
        if let Err(err) = listener.run(hotkey, tx, overflow_for_tap, seq_for_tap, on_ready) {
            eprintln!("langflip: input listener error: {err}");
        }
    });
    let Ok(shutdown) = ready_rx.recv() else {
        eprintln!("langflip: input listener failed to initialize");
        return ExitCode::FAILURE;
    };

    let pending_update = PendingUpdate::default();
    let pending_for_worker = pending_update.clone();
    let worker_config = config.clone();
    let worker_state = state.clone();
    thread::spawn(move || {
        let mut engine = ConversionEngine::new(worker_config, overflow_flag, latest_seq);
        run_worker(
            &mut engine,
            &rx,
            &pending_for_worker,
            &mut MacInputInjector::new(table.clone(), worker_state.clone()),
            &mut MacLayoutController::new(table, worker_state.clone()),
            &MacFocusObserver::new(worker_state),
            metrics.then_some(&*max_callback_us),
        );
    });

    let snapshot = SettingsSnapshot {
        installed_layouts: installed,
        layouts: config.layouts.clone(),
        hotkey: config.hotkey,
        auto_start: config.auto_start,
    };
    let shutdown_for_save = shutdown.clone();
    // The worker may be waiting for the main thread, so it is never joined here; it ends
    // with the process.
    let result = MacTrayHost::new(state).run(
        snapshot,
        move |layouts, hotkey, auto_start| {
            save_settings(
                &mut config,
                loaded_path.as_deref(),
                os_config_dir.as_deref(),
                (layouts, hotkey, auto_start),
                &pending_update,
                sync_auto_start,
            )?;
            shutdown_for_save.update_hotkey(hotkey);
            Ok(())
        },
        move || shutdown.stop(),
    );
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("langflip: menu bar error: {err}");
            ExitCode::FAILURE
        }
    }
}
