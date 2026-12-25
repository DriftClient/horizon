//! Letters an executable draws itself in place of the default font's, everywhere the game writes
//! text that asks for no font: the engine asks for each letter once per interface scale, as a
//! picture, and keeps it with its own glyphs. Text that names a font keeps it, and a letter the
//! maker doesn't have is the game's. Off until [`set`].
use crate::TooLate;
use crate::registry::Registry;
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

/// A letter as a picture.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Letter {
    /// How far the pen moves, in GUI pixels.
    pub advance: f32,
    /// From the pen to the picture's left edge, in window pixels.
    pub left: i32,
    /// From the baseline up to its top edge, in window pixels.
    pub up: i32,
    pub width: u32,
    pub height: u32,
    /// How much of each pixel is covered, row by row from the top.
    pub cover: Vec<u8>,
}

/// Makes letters.
pub trait Maker: Sync {
    /// The letter `c` at `scale` window pixels to a GUI pixel; `None` for one it doesn't have.
    fn letter(&self, c: char, scale: u32) -> Option<Letter>;
}

static MAKERS: Registry<dyn Maker> = Registry::new();
static ON: AtomicBool = AtomicBool::new(false);
static SCALE: AtomicU32 = AtomicU32::new(1);
thread_local! {
    static PAUSED: Cell<bool> = const { Cell::new(false) };
}

/// Gives the letters to `maker`. The first one registered is used.
pub fn register(maker: &'static dyn Maker) -> Result<(), TooLate> {
    MAKERS.register(maker)
}

/// Whether its letters are used.
pub fn set(on: bool) {
    ON.store(on, Ordering::Relaxed);
}

/// The engine's side. Only the engine calls it.
pub mod engine {
    use super::*;

    /// Who makes the letters now, and at which scale.
    pub fn maker() -> Option<(&'static dyn Maker, u32)> {
        if !ON.load(Ordering::Relaxed) || paused() {
            return None;
        }
        let maker = MAKERS.all().first().copied()?;
        Some((maker, SCALE.load(Ordering::Relaxed)))
    }

    /// The interface's scale from now on.
    pub fn set_scale(scale: u32) {
        SCALE.store(scale.clamp(1, 16), Ordering::Relaxed);
    }

    /// Text is written in the game's own font just now.
    pub fn paused() -> bool {
        PAUSED.with(Cell::get)
    }

    /// Run `body` with the game's own font, whatever a skin or a maker would have.
    pub fn plain<R>(body: impl FnOnce() -> R) -> R {
        let before = PAUSED.with(|p| p.replace(true));
        let result = body();
        PAUSED.with(|p| p.set(before));
        result
    }
}
