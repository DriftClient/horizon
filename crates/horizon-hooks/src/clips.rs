//! Clips of what was played: the session's packets are recorded in the background, and a clip is
//! a part of such a recording, which is played and filmed from any place later. Everything is in
//! `clips/` in the game folder: recordings, and a small JSON file for each clip that names one.
//! A crate above the engine says whether to record, marks clips and steers the player of them.
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// From where a clip is seen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Camera {
    /// The eyes of the player who recorded it.
    #[default]
    Eyes,
    Behind,
    Front,
    /// Flown by the viewer.
    Free,
    /// Along the places that were set.
    Path,
}

impl Camera {
    pub const ALL: [Self; 5] = [
        Self::Eyes,
        Self::Behind,
        Self::Front,
        Self::Free,
        Self::Path,
    ];
}

/// Something to do with the clip that plays. Times are milliseconds of its recording.
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub enum Ask {
    Pause(bool),
    Speed(f32),
    Seek(u32),
    Camera(Camera),
    /// Put the camera's present place on the path at the present time.
    SetPlace,
    /// Take the place nearest to now off the path.
    DropPlace,
    /// Take the place at this time off the path.
    DropPlaceAt(u32),
    /// The camera is at the place of the first time at the second one instead.
    MovePlace(u32, u32),
    /// No names and no hand.
    Hide(bool),
    /// The clip starts, or ends, now.
    Start,
    End,
    /// The clip is from one time to the other.
    Range(u32, u32),
    /// Take the last change of the clip's ends or path back, or do it again.
    Undo,
    Redo,
    /// Leave it for the title screen.
    Close,
}

/// The clip that plays.
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct Playing {
    pub file: PathBuf,
    pub at: u32,
    pub from: u32,
    pub to: u32,
    /// Length of the whole recording.
    pub length: u32,
    pub paused: bool,
    pub speed: f32,
    pub camera: Camera,
    pub hide: bool,
    /// When the camera is at each place of the path.
    pub places: Vec<u32>,
    /// There is a change to take back, and one to do again.
    pub undo: bool,
    pub redo: bool,
}

/// How things are.
#[derive(Clone, Debug, Default, PartialEq)]
#[non_exhaustive]
pub struct Now {
    /// Milliseconds the present recording has, if there is one.
    pub recording: Option<u64>,
    /// How many clips were marked since the start, and how many could not be.
    pub marked: u32,
    pub failed: u32,
    /// A clip is being opened.
    pub opening: bool,
    pub playing: Option<Playing>,
}

/// A clip to play, and the overlay screen to show over it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Play {
    pub file: PathBuf,
    pub screen: String,
}

/// Commands nobody took are no more than this.
const MOST: usize = 64;

#[derive(Default)]
struct State {
    record: bool,
    marks: VecDeque<u32>,
    play: Option<Play>,
    asks: VecDeque<Ask>,
    now: Now,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn with<T>(f: impl FnOnce(&mut State) -> T) -> T {
    let mut guard: MutexGuard<'_, Option<State>> =
        STATE.lock().unwrap_or_else(PoisonError::into_inner);
    f(guard.get_or_insert_default())
}

/// Whether what is played is recorded. Off until somebody asks.
pub fn record(on: bool) {
    with(|state| state.record = on);
}

/// Make a clip of the last `seconds`.
pub fn mark(seconds: u32) {
    with(|state| {
        if state.marks.len() < MOST {
            state.marks.push_back(seconds);
        }
    });
}

/// Play the clip of this JSON file, leaving the world the player is in. The overlay screen with
/// the id `screen` is open over it, but while the viewer flies.
pub fn play(file: PathBuf, screen: &str) {
    let screen = screen.to_owned();
    with(|state| state.play = Some(Play { file, screen }));
}

pub fn ask(ask: Ask) {
    with(|state| {
        if state.asks.len() < MOST {
            state.asks.push_back(ask);
        }
    });
}

pub fn now() -> Now {
    with(|state| state.now.clone())
}

/// The engine's side.
pub mod engine {
    use super::*;

    pub fn wanted() -> bool {
        with(|state| state.record)
    }

    pub fn marks() -> Vec<u32> {
        with(|state| state.marks.drain(..).collect())
    }

    pub fn take_play() -> Option<Play> {
        with(|state| state.play.take())
    }

    pub fn asks() -> Vec<Ask> {
        with(|state| state.asks.drain(..).collect())
    }

    /// Change what [`super::now`] says.
    pub fn tell(change: impl FnOnce(&mut Now)) {
        with(|state| change(&mut state.now));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_asked_is_taken_once_and_in_order() {
        assert!(!engine::wanted());
        record(true);
        mark(30);
        mark(60);
        assert!(engine::wanted());
        assert_eq!(engine::marks(), [30, 60]);
        assert!(engine::marks().is_empty());
        for _ in 0..100 {
            ask(Ask::SetPlace);
        }
        assert_eq!(engine::asks().len(), MOST);
        play("clips/a.json".into(), "viewer");
        assert_eq!(engine::take_play().map(|p| p.screen), Some("viewer".into()));
        assert_eq!(engine::take_play(), None);
        engine::tell(|now| now.marked += 1);
        assert_eq!(now().marked, 1);
    }
}
