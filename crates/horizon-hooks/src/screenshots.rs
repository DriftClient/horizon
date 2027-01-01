//! The player's screenshots, for a crate above the engine that shows or keeps them. It says how
//! they are taken with [`set`] and hears of each finished file from [`take`].
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// How the player's own screenshots are taken. As vanilla takes them by default.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Wishes {
    /// The frame that is captured is drawn as F1 draws it: no HUD, chat or hand.
    pub clean: bool,
    /// No line in the chat about one that was saved. One that failed is still told.
    pub quiet: bool,
}

/// Finished ones nobody took are forgotten from here on.
const KEPT: usize = 16;

#[derive(Default)]
struct State {
    wishes: Vec<(usize, Wishes)>,
    done: Vec<(usize, PathBuf)>,
}

static STATE: Mutex<State> = Mutex::new(State {
    wishes: Vec::new(),
    done: Vec::new(),
});

fn lock() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// How the screenshots of the player whose turn it is are taken from now on.
pub fn set(wishes: Wishes) {
    let (seat, mut state) = (crate::seat(), lock());
    state.wishes.retain(|(of, _)| *of != seat);
    state.wishes.push((seat, wishes));
}

/// The oldest finished screenshot of this player not taken yet, once.
pub fn take() -> Option<PathBuf> {
    let mut state = lock();
    let at = (state.done.iter()).position(|(seat, _)| *seat == crate::seat())?;
    Some(state.done.remove(at).1)
}

/// The engine's side.
pub mod engine {
    use super::*;

    /// How this seat's screenshots are taken.
    pub fn wishes() -> Wishes {
        let state = lock();
        let mine = state.wishes.iter().find(|(of, _)| *of == crate::seat());
        mine.map(|(_, wishes)| *wishes).unwrap_or_default()
    }

    /// A screenshot of this seat's was written to `path`.
    pub fn done(path: PathBuf) {
        let mut state = lock();
        // Without anybody above the engine there is nobody to tell.
        if !state.wishes.iter().any(|(of, _)| *of == crate::seat()) {
            return;
        }
        state.done.push((crate::seat(), path));
        let over = state.done.len().saturating_sub(KEPT);
        state.done.drain(..over);
    }
}

#[cfg(test)]
#[test]
fn finished_ones_are_told_once_and_only_to_who_listens() {
    engine::done("before.png".into());
    assert_eq!(take(), None);
    assert_eq!(engine::wishes(), Wishes::default());
    let wishes = Wishes {
        clean: true,
        quiet: false,
    };
    set(wishes);
    assert_eq!(engine::wishes(), wishes);
    for n in 0..KEPT + 2 {
        engine::done(format!("{n}.png").into());
    }
    assert_eq!(take(), Some("2.png".into()), "the oldest are forgotten");
    while take().is_some() {}
    engine::done("last.png".into());
    assert_eq!((take(), take()), (Some("last.png".into()), None));
}
