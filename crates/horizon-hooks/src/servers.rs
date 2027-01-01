//! Going to another server without the menus between. A crate above the engine asks with [`go`];
//! the engine leaves the world or server the player is in, as its pause menu does, and joins.
use std::sync::{Mutex, MutexGuard, PoisonError};

/// A server to go to.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Target {
    /// The name it is saved under, which its resource pack answer is kept with.
    pub name: String,
    pub address: String,
    /// A world shared on the local network.
    pub lan: bool,
}

/// The last one each [`seat`](crate::seat) asked for.
static WANTED: Mutex<Vec<(usize, Target)>> = Mutex::new(Vec::new());

fn lock() -> MutexGuard<'static, Vec<(usize, Target)>> {
    WANTED.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Take the player whose turn it is to this server from the next frame on. The last call wins.
pub fn go(name: &str, address: &str) {
    engine::go(name, address, false);
}

/// The engine's side.
pub mod engine {
    use super::*;

    /// As [`super::go`], also to a world on the local network.
    pub fn go(name: &str, address: &str, lan: bool) {
        let mut wanted = lock();
        wanted.retain(|(seat, _)| *seat != crate::seat());
        let (name, address) = (name.to_owned(), address.to_owned());
        wanted.push((crate::seat(), Target { name, address, lan }));
    }

    /// Whether this seat asked to go somewhere.
    pub fn wanted() -> bool {
        lock().iter().any(|(seat, _)| *seat == crate::seat())
    }

    /// Where this seat asked to go, once.
    pub fn take() -> Option<Target> {
        let mut wanted = lock();
        let at = wanted.iter().position(|(seat, _)| *seat == crate::seat())?;
        Some(wanted.remove(at).1)
    }
}
