//! `--benchmark full` for code above the engine that shows it: how far it is, for something drawn
//! over it, and what it measured, for a screen that opens before the game quits. Without such a
//! screen ([`show_in`]) the game quits as soon as it is done.
use std::sync::{Arc, OnceLock, RwLock};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Doing {
    /// Building or loading a scene.
    Preparing,
    /// Timing its frames.
    Measuring,
    /// Watching which functions run.
    Profiling,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Run {
    /// Empty before the first scene.
    pub scene: &'static str,
    /// Which one it is, from 1.
    pub step: u32,
    pub steps: u32,
    pub doing: Doing,
}

static SCREEN: OnceLock<&'static str> = OnceLock::new();
static RUN: RwLock<Option<Run>> = RwLock::new(None);
static RESULT: OnceLock<Arc<str>> = OnceLock::new();

/// The benchmark while it runs, `None` before and after.
pub fn run() -> Option<Run> {
    *RUN.read().unwrap_or_else(|e| e.into_inner())
}

/// The report (docs/benchmark-report.md), once the benchmark is done and a screen shows it.
pub fn result() -> Option<Arc<str>> {
    RESULT.get().cloned()
}

/// Opens the registered overlay screen `id` when the benchmark is done; the game quits when it
/// closes. The first call counts.
pub fn show_in(id: &'static str) {
    let _ = SCREEN.set(id);
}

/// The engine's side. Only the engine calls it.
pub mod engine {
    use super::{Arc, RESULT, RUN, Run, SCREEN};

    pub fn set_run(run: Option<Run>) {
        *RUN.write().unwrap_or_else(|e| e.into_inner()) = run;
    }

    /// Whether the benchmark has a result on screen, so the player's input counts again.
    pub fn shows_result() -> bool {
        RESULT.get().is_some()
    }

    /// The screen that shows `report`, if one does.
    pub fn show(report: &str) -> Option<&'static str> {
        let screen = SCREEN.get()?;
        RESULT.get_or_init(|| Arc::from(report));
        Some(screen)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_result_is_kept_only_for_a_screen_that_shows_it() {
        assert_eq!(engine::show("{}"), None);
        assert!(!engine::shows_result() && result().is_none());
        show_in("example.result");
        assert_eq!(engine::show("{}"), Some("example.result"));
        assert!(engine::shows_result());
        assert_eq!(result().as_deref(), Some("{}"));
    }
}
