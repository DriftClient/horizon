//! Overlay screens (docs/layers.md, "Platform registries"): a crate above the engine registers
//! a screen drawn over the world without pausing it, opened from a key mapping, without an
//! engine file naming it. The engine forwards the trigger key, the digit keys, Escape, clicks
//! and the trigger key let go to the registered screen, and draws it through [`Canvas`]; what
//! it offers and does is the registering crate's, asked through [`Host`].
use std::sync::OnceLock;

use crate::TooLate;
use crate::registry::Registry;

#[derive(Clone, Debug, PartialEq, Eq)]
/// One thing an overlay screen offers: a stable `id` the host acts on, and its `label`.
pub struct Entry {
    pub id: String,
    pub label: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
/// A key the engine forwards to the open overlay screen. `Trigger` is the screen's own
/// trigger mapping pressed again; `Digit` is a digit key's 0-based slot.
pub enum Key {
    Escape,
    Trigger,
    Digit(u8),
    Backspace,
    Enter,
}

/// Nothing is seen outside `area`: left, top, width and height. What is inside fades out over
/// `soft` GUI pixels towards its left, top, right and bottom side.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mask {
    pub area: [f32; 4],
    pub soft: [f32; 4],
}

/// An edit shortcut pressed while an overlay screen is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edit {
    SelectAll,
    Copy,
    Cut,
    /// The clipboard's text follows as typed text.
    Paste,
    /// Take the last change back, and do it again. They leave the clipboard alone.
    Undo,
    Redo,
}

/// What the mouse did over the open overlay screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pointer {
    LeftDown,
    LeftUp,
    RightDown,
    /// Wheel notches, up positive.
    Wheel(f32),
}

/// The engine services an overlay screen asks for: `close` leaves to play, `choose` closes
/// and acts on an entry's id, or opens the registered screen of that id, `entries` is what it
/// offers now, `refresh` reloads them.
pub trait Host {
    fn close(&mut self);
    fn choose(&mut self, id: &str);
    fn entries(&mut self) -> Vec<Entry>;
    fn refresh(&mut self);
}

/// What an overlay screen draws with, in GUI pixels. Colours are `0xAARRGGBB`.
/// `background` and `foreground` mark where the screen-render phases listeners draw.
pub trait Canvas {
    fn size(&self) -> (f32, f32);
    fn cursor(&self) -> (f32, f32);
    fn quad(&mut self, points: [[f32; 2]; 4], argb: u32);
    fn text(&mut self, x: f32, y: f32, text: &str, argb: u32, shadow: bool);
    fn text_key(&mut self, x: f32, y: f32, key: &str, argb: u32, shadow: bool);
    fn text_width(&self, text: &str) -> f32;
    fn key_width(&self, key: &str) -> f32;
    fn key_text(&self, key: &str) -> String;
    /// Window pixels per GUI pixel.
    fn scale(&self) -> f32 {
        1.0
    }
    /// The screen's own picture: `width` × `height` RGBA, kept until the screen closes or gives
    /// another. Ignored unless `rgba` has that size.
    fn set_image(&mut self, _width: u32, _height: u32, _rgba: &[u8]) {}
    /// Draw from this picture instead, which every surface shares ([`crate::pictures`]). Call it
    /// again when the picture changed.
    fn share_image(&mut self, _sheet: &crate::pictures::Sheet<'_>) {}
    /// A quad of the screen's picture, smoothly filtered: `uv` from 0 to 1, tinted by `argb`.
    fn textured(&mut self, _points: [[f32; 2]; 4], _uv: [[f32; 2]; 4], _argb: u32) {}
    /// A rectangle drawn with the executable's own shader (`crate::shaders::Pane`).
    fn pane(&mut self, _pane: &crate::shaders::Pane) {}
    /// Keep a picture under a number of the screen's own, besides [`Self::set_image`]'s. It stays
    /// until the screen closes, or it is given anew or dropped.
    fn keep_picture(&mut self, _id: u32, _width: u32, _height: u32, _rgba: &[u8]) {}
    /// Let one go.
    fn drop_picture(&mut self, _id: u32) {}
    /// A quad of a kept picture; whether there is one under this number.
    fn picture(
        &mut self,
        _id: u32,
        _points: [[f32; 2]; 4],
        _uv: [[f32; 2]; 4],
        _argb: u32,
    ) -> bool {
        false
    }
    /// The picture of the item `id` (`minecraft:shield`), `size` GUI pixels wide; nothing for an
    /// item the game doesn't know.
    fn item(&mut self, _id: &str, _x: f32, _y: f32, _size: f32) {}
    fn background(&mut self);
    fn foreground(&mut self);
}

/// One overlay screen. Its state lives in the crate (statics, per `crate::seat`).
pub trait OverlayScreen: Sync {
    fn id(&self) -> &'static str;
    fn title(&self) -> &'static str;
    fn control_name(&self) -> &'static str {
        self.id()
    }
    fn trigger(&self) -> Option<&'static str> {
        None
    }
    fn enabled(&self) -> bool {
        true
    }
    /// How far the world and HUD behind the screen blur now, as the menu blur option counts it;
    /// 0 for sharp. The player's own menu blur of 0 keeps every screen sharp.
    fn blur(&self) -> f32 {
        0.0
    }
    fn opened(&self, _host: &mut dyn Host) {}
    fn closed(&self) {}
    fn key(&self, _key: Key, _host: &mut dyn Host) {}
    fn click(&self, _host: &mut dyn Host) {}
    /// The mouse, for a screen that needs more than [`Self::click`], which a left press calls
    /// unless this is implemented. `at` is where it is now, in GUI pixels: the frame drawn last
    /// may have seen it elsewhere.
    fn pointer(&self, pointer: Pointer, _at: (f32, f32), host: &mut dyn Host) {
        if pointer == Pointer::LeftDown {
            self.click(host);
        }
    }
    /// A key went down (`key.keyboard.k`), before anything else hears of it; whether the screen
    /// took it, for one that is choosing a key.
    fn pressed(&self, _key: &'static str) -> bool {
        false
    }
    /// An edit shortcut, before [`Self::pressed`]; `None` when nothing is being typed here. The
    /// text goes into the clipboard unless it is empty.
    fn edit(&self, _edit: Edit) -> Option<String> {
        None
    }
    /// Text typed while the screen is open; whether the screen took it. A screen that doesn't
    /// leaves its keys to [`Self::key`].
    fn typed(&self, _text: &str, _host: &mut dyn Host) -> bool {
        false
    }
    /// Whether the player is currently typing in a field on this screen.
    fn typing(&self) -> bool {
        false
    }
    fn trigger_released(&self, _host: &mut dyn Host) {}
    fn draw(&self, _canvas: &mut dyn Canvas, _host: &mut dyn Host) {}
}

static REGISTRY: OnceLock<Registry<dyn OverlayScreen>> = OnceLock::new();

fn registry() -> &'static Registry<dyn OverlayScreen> {
    REGISTRY.get_or_init(Registry::new)
}

/// Registers an overlay screen. Too late once the engine has sealed the registries.
pub fn register(screen: &'static dyn OverlayScreen) -> Result<(), TooLate> {
    registry().register(screen)
}

pub mod engine {
    use super::*;

    pub fn all() -> &'static [&'static dyn OverlayScreen] {
        registry().all()
    }

    pub fn find(id: &str) -> Option<&'static dyn OverlayScreen> {
        all().iter().copied().find(|screen| screen.id() == id)
    }

    pub fn find_by_trigger(mapping: &str) -> Option<&'static dyn OverlayScreen> {
        all()
            .iter()
            .copied()
            .find(|screen| screen.trigger() == Some(mapping))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fake {
        id: &'static str,
        trigger: Option<&'static str>,
    }

    impl OverlayScreen for Fake {
        fn id(&self) -> &'static str {
            self.id
        }
        fn title(&self) -> &'static str {
            self.id
        }
        fn trigger(&self) -> Option<&'static str> {
            self.trigger
        }
    }

    static ONE: Fake = Fake {
        id: "test_one",
        trigger: Some("key.test_one"),
    };
    static TWO: Fake = Fake {
        id: "test_two",
        trigger: None,
    };

    #[test]
    fn registers_finds_and_seals() {
        register(&ONE).unwrap();
        register(&TWO).unwrap();
        assert_eq!(engine::find("test_one").unwrap().id(), "test_one");
        assert_eq!(
            engine::find_by_trigger("key.test_one").unwrap().id(),
            "test_one"
        );
        assert!(engine::find("missing").is_none());
        assert!(engine::find_by_trigger("key.missing").is_none());
        // The finds above sealed this registry only; sealing every
        // registry here would refuse the other registries' tests.
        assert_eq!(register(&ONE), Err(TooLate));
    }
}
