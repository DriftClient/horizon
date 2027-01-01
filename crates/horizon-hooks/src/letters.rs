//! Letters an executable draws itself in place of the default font's, everywhere the game writes
//! text that asks for no font: the engine asks for each letter once per size, as a picture, and
//! keeps it with its own glyphs. Text that names a font keeps it, and a letter the
//! maker doesn't have is the game's. Off until [`set`].
use crate::TooLate;
use crate::registry::Registry;
use std::cell::Cell;
use std::collections::BTreeMap;
use std::sync::Mutex;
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

/// A letter of the game's own font, as its picture has it: `dense` pixels to a pixel of the font,
/// which `left` and `up` count as well.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Own {
    pub letter: Letter,
    pub dense: f32,
}

/// What [`own`] answers.
#[derive(Clone, Debug, PartialEq)]
pub enum Asked {
    /// Ask again in a later frame.
    Soon,
    /// The game doesn't have it either.
    Missing,
    Here(Own),
}

/// Makes letters.
pub trait Maker: Sync {
    /// The letter `c` at `scale` window pixels to a pixel of the game's font; `None` for one it
    /// doesn't have. A `bold` one isn't thickened further.
    fn letter(&self, c: char, scale: f32, bold: bool) -> Option<Letter>;
}

static MAKERS: Registry<dyn Maker> = Registry::new();
static ON: AtomicBool = AtomicBool::new(false);
static SCALE: AtomicU32 = AtomicU32::new(1);
thread_local! {
    static PAUSED: Cell<bool> = const { Cell::new(false) };
    static SMOOTH: Cell<bool> = const { Cell::new(false) };
    static SIZE: Cell<Size> = const { Cell::new(Size::Interface(1.0)) };
}

/// How large text is drawn just now.
#[derive(Clone, Copy)]
enum Size {
    /// So many times the interface's scale.
    Interface(f32),
    /// Window pixels to a pixel of the font, of text in the world.
    World(f32),
}

/// Gives the letters to `maker`. The first one registered is used.
pub fn register(maker: &'static dyn Maker) -> Result<(), TooLate> {
    MAKERS.register(maker)
}

/// Whether its letters are used.
pub fn set(on: bool) {
    ON.store(on, Ordering::Relaxed);
}

/// No more are looked for at once.
const WISHES: usize = 256;
/// Letters asked for, and those that were found and not fetched yet.
static WISHES_OPEN: Mutex<BTreeMap<char, Option<Asked>>> = Mutex::new(BTreeMap::new());

/// The game's own letter `c`, for text an executable draws itself in a typeface that lacks it.
/// Found by the next frame and given once.
pub fn own(c: char) -> Asked {
    let mut wishes = WISHES_OPEN.lock().unwrap_or_else(|e| e.into_inner());
    if wishes.get(&c).is_some_and(Option::is_some) {
        return wishes.remove(&c).flatten().unwrap_or(Asked::Soon);
    }
    if wishes.len() < WISHES {
        wishes.entry(c).or_default();
    }
    Asked::Soon
}

/// The engine's side. Only the engine calls it.
pub mod engine {
    use super::*;

    /// Letters are made no larger than this: they have to fit where glyphs are kept.
    const LARGEST: f32 = 24.0;

    /// Finds the letters [`own`] was asked for.
    pub fn find_own(find: impl Fn(char) -> Option<Own>) {
        let mut wishes = WISHES_OPEN.lock().unwrap_or_else(|e| e.into_inner());
        for (c, found) in wishes.iter_mut().filter(|(_, found)| found.is_none()) {
            *found = Some(find(*c).map_or(Asked::Missing, Asked::Here));
        }
    }

    /// How letters are made.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Cut {
        /// [`Maker::letter`]'s.
        pub scale: f32,
        /// For the world, where text keeps its width whatever the scale and is smoothed.
        pub world: bool,
    }

    /// Who makes the letters now, and how.
    pub fn maker() -> Option<(&'static dyn Maker, Cut)> {
        if (!ON.load(Ordering::Relaxed) && !SMOOTH.get()) || paused() {
            return None;
        }
        let maker = MAKERS.all().first().copied()?;
        let (scale, world) = match SIZE.get() {
            Size::Interface(times) => (SCALE.load(Ordering::Relaxed) as f32 * times, false),
            Size::World(scale) => (scale, true),
        };
        let scale = scale.clamp(1.0, LARGEST);
        Some((maker, Cut { scale, world }))
    }

    /// Puts the size back that text had before.
    #[must_use]
    pub struct Sized {
        size: Size,
        smooth: bool,
    }
    impl Drop for Sized {
        fn drop(&mut self) {
            SIZE.set(self.size);
            SMOOTH.set(self.smooth);
        }
    }

    /// Interface text is drawn `times` larger until the guard is dropped.
    pub fn sized(times: f32) -> Sized {
        Sized {
            size: SIZE.replace(match SIZE.get() {
                Size::Interface(before) => Size::Interface(before * times),
                Size::World(scale) => Size::World(scale),
            }),
            smooth: SMOOTH.get(),
        }
    }

    /// Like [`sized`], and uses the registered smooth maker even while global custom letters are off.
    pub fn smooth(times: f32) -> Sized {
        let smooth = SMOOTH.replace(true);
        let size = SIZE.replace(match SIZE.get() {
            Size::Interface(before) => Size::Interface(before * times),
            Size::World(scale) => Size::World(scale),
        });
        Sized { size, smooth }
    }

    /// Use the registered maker, or with false the game's own font, until the guard is dropped.
    #[must_use]
    pub struct Chosen {
        smooth: bool,
        paused: bool,
    }
    impl Drop for Chosen {
        fn drop(&mut self) {
            SMOOTH.set(self.smooth);
            PAUSED.set(self.paused);
        }
    }
    pub fn choose(maker: bool) -> Chosen {
        Chosen {
            smooth: SMOOTH.replace(maker),
            paused: PAUSED.replace(!maker),
        }
    }

    /// Text is drawn in the world until the guard is dropped, `scale` window pixels to a pixel of
    /// the font. It is made at the next power of two, so that moving doesn't make it anew.
    pub fn in_world(scale: f32) -> Sized {
        // `max` also turns what is no number into 1.
        let scale = scale.max(1.0).clamp(1.0, 16.0).log2().ceil().exp2();
        Sized {
            size: SIZE.replace(Size::World(scale)),
            smooth: SMOOTH.get(),
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    struct Squares;
    impl Maker for Squares {
        fn letter(&self, _: char, scale: f32, _: bool) -> Option<Letter> {
            Some(Letter {
                advance: scale,
                ..Letter::default()
            })
        }
    }

    #[test]
    fn the_games_own_letters_come_a_frame_later_and_once() {
        let found = Own {
            dense: 2.0,
            ..Own::default()
        };
        assert_eq!((own('語'), own('?')), (Asked::Soon, Asked::Soon));
        engine::find_own(|c| (c == '語').then(|| found.clone()));
        assert_eq!(own('語'), Asked::Here(found));
        assert_eq!(own('?'), Asked::Missing);
        assert_eq!(own('語'), Asked::Soon, "asked anew");
    }

    #[test]
    fn letters_are_made_for_the_size_they_are_drawn_at() {
        let scale = || engine::maker().map(|(_, cut)| (cut.scale, cut.world));
        register(&Squares).unwrap();
        assert_eq!(scale(), None, "off until it is set");
        engine::set_scale(2);
        {
            let _smooth = engine::smooth(2.0);
            assert_eq!(scale(), Some((4.0, false)), "smooth bypasses global toggle");
            engine::plain(|| assert_eq!(scale(), None, "plain still pauses smooth"));
        }
        assert_eq!(scale(), None, "smooth restores off state");
        {
            let _world = engine::in_world(5.0);
            let _ours = engine::choose(true);
            assert_eq!(
                scale(),
                Some((8.0, true)),
                "chosen while the rest is the game's"
            );
            let _game = engine::choose(false);
            assert_eq!(scale(), None);
        }
        assert_eq!(scale(), None, "the choice ends with its guard");
        set(true);
        engine::set_scale(3);
        {
            let _layer = engine::sized(1.5);
            let _title = engine::sized(4.0);
            assert_eq!(scale(), Some((18.0, false)));
            let _world = engine::in_world(5.0);
            assert_eq!(scale(), Some((8.0, true)));
        }
        assert_eq!(scale(), Some((3.0, false)));
        let _huge = engine::sized(100.0);
        assert_eq!(scale(), Some((24.0, false)));
        let _far = engine::in_world(f32::NAN);
        assert_eq!(scale(), Some((1.0, true)));
    }
}
