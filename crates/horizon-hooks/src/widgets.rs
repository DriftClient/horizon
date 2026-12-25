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
    fn has_image(&self) -> bool;
    fn textured(&mut self, points: [[f32; 2]; 4], uv: [[f32; 2]; 4], argb: u32);
}

/// Draws the widgets of menus in the engine's place, not those of inventories and other
/// containers. Called for each one, each frame: it must be quick.
pub trait Skin: Sync {
    /// Draw the widget whose sprite is `name` (`button`, `button_highlighted`,
    /// `slider_handle`...) over `area` (x, y, width, height) at `alpha`, or answer false to
    /// leave it to the engine.
    fn draw(&self, name: &str, area: [f32; 4], alpha: f32, stage: &mut dyn Stage) -> bool;
    /// The font menus are written in where a text asks for none (`namespace:name`), at
    /// `scale` window pixels to a GUI pixel. A TrueType font whose `oversample` is `scale` is
    /// drawn pixel for pixel.
    fn font(&self, _scale: u32) -> Option<&'static str> {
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

    /// Who draws the widgets.
    pub fn skin() -> Option<&'static dyn Skin> {
        SKINS.all().first().copied()
    }
}
