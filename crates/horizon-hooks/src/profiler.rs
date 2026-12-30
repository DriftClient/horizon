//! Performance captures (`/profiler`) for code above the engine that has a switch for them: ask for
//! one, end it, and see how it stands. One capture runs at a time, of the first player's game.
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Doing {
    #[default]
    Nothing,
    /// For so many seconds.
    Recording(f32),
    /// The file is being written.
    Saving,
}

/// How it stands.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Now {
    pub doing: Doing,
    /// The capture saved last since the game started.
    pub saved: Option<Arc<Path>>,
    /// Why the last one failed, until the next begins.
    pub trouble: Option<Arc<str>>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Wish {
    Start(Capture),
    Stop,
}

/// What a capture should record. The game's own choice when nothing is asked.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Capture {
    /// Look at the stack for functions, so the capture can say where the time went.
    pub samples: bool,
    /// How often a second to look, or `None` for the recorder's own choice.
    pub hz: Option<u32>,
    /// How long to record, or `None` until stopped. The game ends one after ten minutes.
    pub seconds: Option<u32>,
    /// Every thread's spans, not only the main one.
    pub all_threads: bool,
    /// How long the GPU passes took.
    pub gpu: bool,
}

impl Default for Capture {
    fn default() -> Self {
        Self {
            samples: true,
            hz: None,
            seconds: None,
            all_threads: true,
            gpu: true,
        }
    }
}

static STATE: Mutex<(Option<Wish>, Option<Now>)> = Mutex::new((None, None));

fn state() -> MutexGuard<'static, (Option<Wish>, Option<Now>)> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Asks for a capture of this game and, in an own world, of its server, with what the game records
/// by itself. It ends by itself after ten minutes.
pub fn start() {
    start_with(Capture::default());
}

/// Asks for a capture that records what `capture` asks of it.
pub fn start_with(capture: Capture) {
    state().0 = Some(Wish::Start(capture));
}

/// Ends the capture and saves it.
pub fn stop() {
    state().0 = Some(Wish::Stop);
}

pub fn now() -> Now {
    state().1.clone().unwrap_or_default()
}

/// The engine's side. Only the engine calls it.
pub mod engine {
    use super::{Arc, Doing, Now, Path, Wish, state};

    pub fn wish() -> Option<Wish> {
        state().0.take()
    }

    pub fn doing(doing: Doing) {
        state().1.get_or_insert_with(Now::default).doing = doing;
    }

    /// A capture began, or why it did not, or how one ended.
    pub fn ended(result: Result<Option<&Path>, &str>) {
        let mut state = state();
        let now = state.1.get_or_insert_with(Now::default);
        match result {
            Ok(None) => now.trouble = None,
            Ok(Some(file)) => (now.saved, now.trouble) = (Some(Arc::from(file)), None),
            Err(why) => now.trouble = Some(Arc::from(why)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wish_is_heard_once_and_the_last_file_is_kept() {
        assert_eq!((engine::wish(), now()), (None, Now::default()));
        start();
        stop();
        assert_eq!((engine::wish(), engine::wish()), (Some(Wish::Stop), None));
        start_with(Capture {
            samples: false,
            hz: Some(500),
            seconds: Some(9),
            all_threads: false,
            gpu: false,
        });
        assert_eq!(
            engine::wish(),
            Some(Wish::Start(Capture {
                samples: false,
                hz: Some(500),
                seconds: Some(9),
                all_threads: false,
                gpu: false,
            }))
        );
        engine::doing(Doing::Recording(2.0));
        assert_eq!(now().doing, Doing::Recording(2.0));
        engine::doing(Doing::Nothing);
        engine::ended(Ok(Some(Path::new("a.hzperf"))));
        engine::ended(Err("full"));
        assert_eq!(now().saved.as_deref(), Some(Path::new("a.hzperf")));
        assert_eq!(now().trouble.as_deref(), Some("full"));
        engine::ended(Ok(None));
        assert!(now().trouble.is_none() && now().saved.is_some());
    }
}
