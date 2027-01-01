//! Several sessions in one game: each an account of its own on a server of its own. A crate above
//! the engine opens them with [`ask`] and reads [`now`]; the engine shows one at a time, all in
//! one window, or each in its own. Keyboard and mouse drive one of them.
use crate::accounts::Account;
use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

/// Key mappings the engine listens to itself, as they work in menus and in every session.
/// Register them with [`actions`](crate::actions) too.
#[derive(Clone, Copy, Debug)]
pub struct Keys {
    /// Go to the next session.
    pub next: &'static str,
    /// Free the pointer without a menu, or take it back.
    pub pointer: &'static str,
}

/// How the sessions share the screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Show {
    /// The one being played fills the window; the others go on unseen.
    #[default]
    One,
    Split,
    Windows,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    /// A new session of this account, which starts at the server list.
    Open(Account),
    /// Play the session on this seat.
    Go(usize),
    /// End the session on this seat. The first is the game itself and stays.
    Close(usize),
    Show(Show),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Session {
    /// Its [`seat`](crate::seat); 0 is the game's own player.
    pub seat: usize,
    pub name: String,
    /// The server it is on.
    pub server: Option<String>,
    /// Keyboard and mouse drive it.
    pub played: bool,
}

/// The sessions as they are. Without any opened, `all` holds at most the game's own player.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Now {
    pub all: Vec<Session>,
    pub show: Show,
    /// The last one asked for could not open.
    pub failed: bool,
}

struct State {
    asked: Vec<Ask>,
    now: Now,
}

static KEYS: OnceLock<Keys> = OnceLock::new();
static STATE: Mutex<State> = Mutex::new(State {
    asked: Vec::new(),
    now: Now {
        all: Vec::new(),
        show: Show::One,
        failed: false,
    },
});

fn lock() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Listen to these keys. The first call wins.
pub fn listen(keys: Keys) {
    let _ = KEYS.set(keys);
}

/// Done on the next frame, in order. Any thread.
pub fn ask(ask: Ask) {
    lock().asked.push(ask);
}

pub fn now() -> Now {
    lock().now.clone()
}

/// The engine's side.
pub mod engine {
    use super::*;

    pub fn keys() -> Option<Keys> {
        KEYS.get().copied()
    }

    pub fn take() -> Vec<Ask> {
        std::mem::take(&mut lock().asked)
    }

    pub fn publish(now: Now) {
        lock().now = now;
    }
}
