//! Wiring shared by the Windows and macOS entry points.

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use langflip_core::config::AppConfig;
use langflip_core::engine::{ConversionEngine, EngineOutcome};
use langflip_core::hotkey::HotkeySpec;
use langflip_core::key::InputEvent;
use langflip_core::layout::{InstalledLayout, LayoutPair, resolve_layouts};
use langflip_core::ports::{FocusObserver, InputInjector, LayoutController};

pub const EVENT_QUEUE_CAPACITY: usize = 256;

/// Live-config slot written by the Settings UI and read by the worker on each event.
pub type PendingUpdate = Arc<Mutex<Option<(LayoutPair, HotkeySpec)>>>;

/// Replaces configured language tags with exact installed layout IDs.
pub fn resolve_configured_layouts(installed: &[InstalledLayout], config: &mut AppConfig) {
    let (resolved_pair, warnings) = resolve_layouts(installed, &config.layouts);
    for w in warnings {
        eprintln!("langflip: warning: {}", w.message);
    }
    config.layouts = resolved_pair;
}

pub fn print_config(config: &AppConfig) {
    println!(
        "langflip: active layout pair: {} <-> {} (max_buffer={}, replay_delay={}ms)",
        config.layouts.primary,
        config.layouts.secondary,
        config.max_buffer_len,
        config.replay_delay_ms
    );
}

/// Feeds events to the engine until the listener hangs up. Prints diagnostics if
/// `metrics` holds the slowest hook callback time so far, in microseconds.
pub fn run_worker<I, L, F>(
    engine: &mut ConversionEngine,
    rx: &Receiver<InputEvent>,
    pending_update: &PendingUpdate,
    injector: &mut I,
    layouts: &mut L,
    focus: &F,
    metrics: Option<&AtomicU64>,
) where
    I: InputInjector,
    L: LayoutController,
    F: FocusObserver,
{
    while let Ok(event) = rx.recv() {
        if let Ok(mut guard) = pending_update.lock()
            && let Some((new_pair, new_hotkey)) = guard.take()
        {
            engine.update_config(new_pair, new_hotkey);
        }

        let start = Instant::now();
        let outcome = engine.handle_event(event, injector, layouts, focus);
        report(outcome, start, metrics);
    }
}

fn report(outcome: EngineOutcome, start: Instant, metrics: Option<&AtomicU64>) {
    match &outcome {
        EngineOutcome::FailedInjection(err) => eprintln!("langflip: warning: {err}"),
        EngineOutcome::LayoutError(err) => eprintln!("langflip: warning: layout error: {err}"),
        _ => {}
    }
    let Some(max_callback_us) = metrics else {
        return;
    };
    let elapsed = start.elapsed().as_millis();
    match outcome {
        EngineOutcome::Converted {
            erased,
            replayed,
            new_layout,
        } => println!(
            "[metrics] converted: erased={erased} replayed={replayed} layout={new_layout} elapsed={elapsed}ms max_hook_us={}",
            max_callback_us.load(Ordering::Relaxed)
        ),
        EngineOutcome::LayoutToggled(new_layout) => {
            println!("[metrics] toggled layout -> {new_layout} elapsed={elapsed}ms");
        }
        EngineOutcome::AbortedSwitchRejected => {
            println!("[metrics] aborted: layout switch rejected/timed out elapsed={elapsed}ms");
        }
        EngineOutcome::AbortedStale => {
            println!("[metrics] aborted: stale focus/sequence elapsed={elapsed}ms");
        }
        EngineOutcome::AbortedThirdLayout => {
            println!(
                "[metrics] aborted: active layout not in configured pair elapsed={elapsed}ms"
            );
        }
        _ => {}
    }
}

/// Persists settings from the Settings UI, then hands them to the running engine.
pub fn save_settings(
    active: &mut AppConfig,
    loaded_path: Option<&Path>,
    os_config_dir: Option<&Path>,
    (layouts, hotkey, auto_start): (LayoutPair, HotkeySpec, bool),
    pending_update: &PendingUpdate,
    sync_auto_start: impl FnOnce(bool) -> Result<(), String>,
) -> Result<(), String> {
    let mut updated = active.clone();
    updated.layouts = layouts.clone();
    updated.hotkey = hotkey;
    updated.auto_start = auto_start;

    let save_path =
        AppConfig::resolve_save_path(loaded_path, os_config_dir).map_err(|e| e.to_string())?;
    updated.save_to_path(&save_path).map_err(|e| e.to_string())?;
    sync_auto_start(auto_start)?;

    *active = updated;
    if let Ok(mut guard) = pending_update.lock() {
        *guard = Some((layouts, hotkey));
    }
    Ok(())
}
