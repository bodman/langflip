//! `LayoutController` on top of Text Input Sources.

use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use dispatch2::run_on_main;
use langflip_core::key::BufferedKeystroke;
use langflip_core::layout::{InstalledLayout, LayoutId};
use langflip_core::ports::{LayoutController, LayoutSwitchOutcome};

use crate::sources::{self, LayoutTable};
use crate::state::SharedState;

pub struct MacLayoutController {
    table: Arc<LayoutTable>,
    state: Arc<SharedState>,
}

impl MacLayoutController {
    pub fn new(table: Arc<LayoutTable>, state: Arc<SharedState>) -> Self {
        Self { table, state }
    }
}

impl LayoutController for MacLayoutController {
    type Error = String;

    fn active_layout(&self) -> Result<LayoutId, Self::Error> {
        let id = run_on_main(sources::current_layout_id)
            .ok_or_else(|| String::from("macOS reported no active input source"))?;
        self.state.set_layout(id.clone());
        Ok(id)
    }

    fn switch_and_confirm(
        &mut self,
        target: &LayoutId,
        confirm_timeout_ms: u64,
    ) -> Result<LayoutSwitchOutcome, Self::Error> {
        let table = &self.table;
        let status = run_on_main(|mtm| table.select(target, mtm))
            .ok_or_else(|| format!("target layout `{target}` is not enabled"))?;
        if status != 0 {
            return Err(format!("TISSelectInputSource failed with status {status}"));
        }

        let start = Instant::now();
        loop {
            if self.active_layout()? == *target {
                return Ok(LayoutSwitchOutcome::Confirmed(target.clone()));
            }
            if start.elapsed() >= Duration::from_millis(confirm_timeout_ms) {
                return Ok(LayoutSwitchOutcome::RejectedOrTimedOut);
            }
            thread::sleep(Duration::from_millis(2));
        }
    }

    fn list_installed_layouts(&self) -> Result<Vec<InstalledLayout>, Self::Error> {
        Ok(self.table.installed())
    }

    fn text_to_keystrokes(&self, text: &str, layout: &LayoutId) -> Option<Vec<BufferedKeystroke>> {
        self.table.text_to_keystrokes(text, layout)
    }
}
