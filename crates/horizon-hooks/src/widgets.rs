//! Who draws the game's shared widgets (docs/layers.md, "Platform registries"): the buttons,
//! sliders, fields, tick boxes, tabs and scroll bars every menu is made of. With a skin
//! registered the engine asks it wherever it would draw one of their sprites; what the skin
//! leaves is drawn as ever. The widgets' places, labels and behaviour stay the engine's.
use crate::TooLate;
use crate::registry::Registry;

/// What a [`Skin`] draws with, in GUI pixels.
pub trait Stage {
    /// Window pixels per GUI pixel.
    fn scale(&self) -> f32;
    /// The skin's own picture ([`crate::screens::Canvas::set_image`]), kept for the process.
    fn set_image(&mut self, width: u32, height: u32, rgba: &[u8]);
    /// Draw from this picture instead, which every surface shares ([`crate::pictures`]). Call it
    /// again when the picture changed.
    fn share_image(&mut self, _sheet: &crate::pictures::Sheet<'_>) {}
    fn has_image(&self) -> bool;
    fn textured(&mut self, points: [[f32; 2]; 4], uv: [[f32; 2]; 4], argb: u32);
    /// A rectangle drawn with the executable's own shader (`crate::shaders::Pane`).
    fn pane(&mut self, _pane: &crate::shaders::Pane) {}
}

/// What a [`Control`] is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Look {
    /// Does something, opens a page or steps through values.
    Button,
    /// The button that finishes a page.
    Main,
    /// On or off.
    Switch(bool),
    /// From 0 to 1.
    Slider(f32),
    /// A value alone, in a row that names it, which a press steps through.
    Step,
    /// The same for a key; whether it waits for one.
    Key(bool),
    /// The name of a settings page beside its list of pages.
    Heading,
}

/// A control with its words, before the engine draws any of it.
#[derive(Clone, Copy, Debug)]
pub struct Control<'a> {
    pub look: Look,
    /// x, y, width and height in GUI pixels.
    pub area: [f32; 4],
    /// What it is called; empty where a row names it.
    pub name: &'a str,
    /// What it is set to, or empty.
    pub value: &'a str,
    /// Can be used now.
    pub live: bool,
    /// Pointed at, focused or held.
    pub lit: bool,
    /// Its words' own colour, `0xRRGGBB`.
    pub tint: Option<u32>,
    /// Kept free at its left for a controller's button.
    pub room: f32,
}

/// Sizes a skin wants in lists of options, in GUI pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sizes {
    /// How high a control is; vanilla's are 20.
    pub height: f32,
    /// Between one row and the next.
    pub gap: f32,
    /// How wide a list may get; vanilla's are 310.
    pub width: f32,
}

/// Draws the widgets of menus in the engine's place, not those of inventories and other
/// containers. Called for each one, each frame: it must be quick.
pub trait Skin: Sync {
    /// Draw the widget whose sprite is `name` (`button`, `button_highlighted`,
    /// `slider_handle`...) over `area` (x, y, width, height) at `alpha`, or answer false to
    /// leave it to the engine. Besides the sprites these parts of a menu are asked for:
    /// `menu_background` and `inworld_menu_background` (behind everything), `panel` (around what
    /// a dialog holds, once that is known), `menu_list_background`, `header_separator`,
    /// `footer_separator` with their `inworld_` twins, `tab_header_background` and `tooltip`. Pages
    /// of settings also ask for `plate` (around the list), `note` (around a description) and `card`
    /// (under each row).
    fn draw(&self, name: &str, area: [f32; 4], alpha: f32, stage: &mut dyn Stage) -> bool;
    /// Draw a control and its words, or answer false: the engine then asks [`Self::draw`] for its
    /// sprites and writes the words itself.
    fn control(&self, _control: &Control<'_>, _stage: &mut dyn Stage) -> bool {
        false
    }
    /// Sizes of the controls in lists of options; `None` for vanilla's. Read once a frame.
    fn sizes(&self) -> Option<Sizes> {
        None
    }
    /// The font menus are written in where a text asks for none (`namespace:name`), at
    /// `scale` window pixels to a GUI pixel. A TrueType font whose `oversample` is `scale` is
    /// drawn pixel for pixel.
    fn font(&self, _scale: u32) -> Option<&'static str> {
        None
    }
    /// A new frame begins.
    fn frame(&self) {}
    /// Write a menu's title in the engine's place, whose own would fill `area`, or answer false.
    fn title(&self, _text: &str, _area: [f32; 4], _stage: &mut dyn Stage) -> bool {
        false
    }
    /// The colour, `0xAARRGGBB`, for text at `at` that the engine would write in `argb`, on a
    /// menu whose background the skin has drawn.
    fn ink(&self, argb: u32, _at: [f32; 2]) -> u32 {
        argb
    }
    /// The same for a plain rectangle; a clear colour draws none. The skin may draw something
    /// of its own there.
    fn fill(&self, argb: u32, _area: [f32; 4], _stage: &mut dyn Stage) -> u32 {
        argb
    }
    /// How a menu that opened `age` seconds ago stands: how far below its place and how strong,
    /// from 0 to 1. Its background is not moved.
    fn enter(&self, _age: f32) -> [f32; 2] {
        [0.0, 1.0]
    }
    /// Whether it draws `part` now, or leaves it to vanilla: `menus`, `toasts`, or a screen a front
    /// may draw (`title`, `worlds`, `servers`, `pause`), whose controls then stay vanilla's too.
    /// Read once a frame.
    fn wants(&self, _part: &str) -> bool {
        true
    }
    /// Colours, `0xAARRGGBB`, for the flat greys inventories and other containers are drawn in, where
    /// the picture is the game's own: the panel, its light edge, its shade, its outline, a slot, a
    /// slot's shade, and the words on the panel. Read once a frame.
    fn tones(&self) -> Option<[u32; 7]> {
        None
    }
    /// A pressed control's colour and the accent, `0xRRGGBB`, for what the engine draws itself.
    fn accents(&self) -> Option<[u32; 2]> {
        None
    }
}

static SKINS: Registry<dyn Skin> = Registry::new();

/// Gives the shared widgets to `skin`. The first one registered is used. Text in menus then has
/// no shadow.
pub fn register(skin: &'static dyn Skin) -> Result<(), TooLate> {
    SKINS.register(skin)
}

/// The engine's side. Only the engine calls it.
pub mod engine {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    static MENUS: AtomicBool = AtomicBool::new(true);
    static TOASTS: AtomicBool = AtomicBool::new(false);

    fn registered() -> Option<&'static dyn Skin> {
        SKINS.all().first().copied()
    }
    /// A new frame begins, on a screen a front may draw or on another one.
    pub fn frame(screen: Option<&str>) {
        let wants = |part| registered().is_some_and(|skin| skin.wants(part));
        MENUS.store(wants(screen.unwrap_or("menus")), Ordering::Relaxed);
        TOASTS.store(wants("toasts"), Ordering::Relaxed);
    }
    /// Who draws the widgets of the screen this frame shows.
    pub fn skin() -> Option<&'static dyn Skin> {
        registered().filter(|_| MENUS.load(Ordering::Relaxed))
    }
    /// The skin's pictures for toasts are to be used: those with `_skinned` behind their name.
    pub fn toasts() -> bool {
        TOASTS.load(Ordering::Relaxed)
    }
    /// See [`Skin::tones`].
    pub fn tones() -> Option<[u32; 7]> {
        registered()?.tones()
    }
}
