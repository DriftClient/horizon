//! The system clipboard for a crate above the engine. What it asks for is done by the engine in
//! the next frame, as the clipboard belongs to the game's window.
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// Something to do with the clipboard.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Ask {
    /// Put a text there.
    Text(String),
    /// Put the picture of this PNG file there.
    Picture(PathBuf),
    /// Read the text there, for [`take`].
    Read,
}

static ASKED: Mutex<Vec<(usize, Ask)>> = Mutex::new(Vec::new());
static READ: Mutex<Vec<(usize, String)>> = Mutex::new(Vec::new());

fn lock<T>(what: &'static Mutex<T>) -> MutexGuard<'static, T> {
    what.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Ask for something in the name of the player whose turn it is.
pub fn ask(what: Ask) {
    lock(&ASKED).push((crate::seat(), what));
}

/// The text an [`Ask::Read`] of this player found, once; empty when there is none.
pub fn take() -> Option<String> {
    let mut read = lock(&READ);
    let at = read.iter().position(|(seat, _)| *seat == crate::seat())?;
    Some(read.remove(at).1)
}

/// The engine's side.
pub mod engine {
    use super::*;

    /// What this seat asked for since the last call, in order.
    pub fn asked() -> Vec<Ask> {
        let (seat, mut all) = (crate::seat(), lock(&ASKED));
        if all.is_empty() {
            return Vec::new();
        }
        let (mine, others) = (all.drain(..)).partition::<Vec<_>, _>(|(of, _)| *of == seat);
        *all = others;
        mine.into_iter().map(|(_, ask)| ask).collect()
    }

    /// The text this seat asked to read.
    pub fn read(text: String) {
        let (seat, mut read) = (crate::seat(), lock(&READ));
        read.retain(|(of, _)| *of != seat);
        read.push((seat, text));
    }
}

#[cfg(test)]
#[test]
fn what_is_asked_comes_in_order_and_an_answer_once() {
    ask(Ask::Text("a".into()));
    ask(Ask::Read);
    assert_eq!(engine::asked(), [Ask::Text("a".into()), Ask::Read]);
    assert!(engine::asked().is_empty());
    assert_eq!(take(), None);
    engine::read("old".into());
    engine::read("new".into());
    assert_eq!((take(), take()), (Some("new".into()), None));
}
