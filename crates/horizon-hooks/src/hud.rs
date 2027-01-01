//! HUD drawing (docs/layers.md, "Platform registries"): a crate above the engine draws on the HUD
//! where the extras do, in the corners they share, without an engine file naming it. With no layer
//! registered the engine builds no canvas.
use crate::TooLate;
use crate::registry::Registry;

/// A corner of the screen. Boxes placed in one stack away from its edge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Corner {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

/// What a layer draws with, in GUI pixels (the player's GUI scale applied). Colours are
/// `0xAARRGGBB`.
pub trait Canvas {
    /// Rounded game frame rate, when available.
    fn fps(&self) -> Option<u32> {
        None
    }
    /// Attack and use clicks in the last second.
    fn clicks(&self) -> Option<(u32, u32)> {
        None
    }
    /// Player block coordinates, absent when debug information is restricted.
    fn block_position(&self) -> Option<[i32; 3]> {
        None
    }
    /// The screen's width and height.
    fn size(&self) -> (f32, f32);
    /// The text of a translation key in the player's language.
    fn tr(&self, key: &str) -> String;
    /// How wide `text` is drawn.
    fn text_width(&self, text: &str) -> f32;
    /// A line of text from its top-left corner, with the game's text shadow or not.
    fn text(&mut self, x: f32, y: f32, text: &str, argb: u32, shadow: bool);
    /// A filled rectangle.
    fn fill(&mut self, x: f32, y: f32, w: f32, h: f32, argb: u32);
    /// Where a `w` × `h` box goes in `corner`: below (or above) what the corner holds already,
    /// the minimap, the PvP widgets and mods' boxes. `None` while the corner is hidden (the debug
    /// screen covers the top left): draw nothing there then.
    fn place(&mut self, corner: Corner, w: f32, h: f32) -> Option<(f32, f32)>;
}

/// Something a crate draws on the HUD, every frame the HUD is drawn (not with F1, nor under a
/// screen that hides it). It reads its own state and must return quickly.
pub trait Layer: Sync {
    fn draw(&self, canvas: &mut dyn Canvas);
}

static LAYERS: Registry<dyn Layer> = Registry::new();

/// Adds `layer` to the HUD, above the layers registered before it. Before the game starts, as
/// [`crate::register`].
pub fn register(layer: &'static dyn Layer) -> Result<(), TooLate> {
    LAYERS.register(layer)
}

/// One line of a [`Widget`].
#[derive(Clone, Debug, PartialEq)]
pub struct WidgetLine {
    /// It has a picture ([`Stage::icon`]).
    pub icon: bool,
    pub text: String,
    /// Smaller text that goes with it (an effect's time left).
    pub detail: Option<String>,
    /// `0xAARRGGBB`; opaque white when the line has no colour of its own.
    pub colour: u32,
}

/// A key of the keystrokes widget.
#[derive(Clone, Debug, PartialEq)]
pub struct WidgetKey {
    pub label: String,
    pub held: bool,
    /// A mouse button's clicks in the last second, as the widget words them.
    pub clicks: Option<String>,
}

/// A PvP & HUD widget the player has on, with what it shows now.
#[derive(Clone, Debug, PartialEq)]
pub struct Widget {
    /// Its name in the settings file (`fps`, `armour`...).
    pub id: &'static str,
    /// Empty when it has nothing to show.
    pub lines: Vec<WidgetLine>,
    /// Keystrokes only: forward, left, back, right, attack, use and jump, in the engine's order.
    pub keys: Vec<WidgetKey>,
}

/// What a [`Presenter`] draws with, in GUI pixels.
pub trait Stage {
    fn size(&self) -> (f32, f32);
    /// Window pixels per GUI pixel.
    fn scale(&self) -> f32;
    /// The debug screen is open and covers the corners.
    fn covered(&self) -> bool;
    /// The presenter's own picture, as an overlay screen's
    /// ([`crate::screens::Canvas::set_image`]); kept while the game lives.
    fn set_image(&mut self, width: u32, height: u32, rgba: &[u8]);
    /// Draw from this picture instead, which every surface shares ([`crate::pictures`]). Call it
    /// again when the picture changed.
    fn share_image(&mut self, _sheet: &crate::pictures::Sheet<'_>) {}
    fn has_image(&self) -> bool;
    fn textured(&mut self, points: [[f32; 2]; 4], uv: [[f32; 2]; 4], argb: u32);
    /// A rectangle drawn with the executable's own shader (`crate::shaders::Pane`).
    fn pane(&mut self, _pane: &crate::shaders::Pane) {}
    /// Keep a picture under a number of the presenter's own, besides [`Self::set_image`]'s: an
    /// image or a frame of one. It stays until it is given anew or dropped.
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
    /// The mouse while it is free over the HUD, which is while the chat is open.
    fn cursor(&self) -> Option<(f32, f32)> {
        None
    }
    /// The picture of a line of `widgets`, `size` GUI pixels wide.
    fn icon(&mut self, widget: usize, line: usize, x: f32, y: f32, size: f32);
}

/// How a [`Presenter`] wants one of the game's own HUD layers drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LayerLook {
    /// Without this nothing of it is drawn.
    pub shown: bool,
    pub scale: f32,
    /// The rectangles behind its text; the bars of the boss bars.
    pub background: bool,
    /// Whether its text casts a shadow; `None` leaves each as it is.
    pub shadow: Option<bool>,
    /// The scores of the sidebar; in the player list, the latency as a number.
    pub numbers: bool,
    /// Extra room between the title and the subtitle in GUI pixels, before the layer's scale.
    pub gap: f32,
    /// Draw a stand-in while the title or the action bar has nothing to show, so that it can be
    /// placed and styled.
    pub sample: bool,
}

/// A bar of the boss bars, where the game has it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BossBar {
    /// Left, top, width and height in GUI pixels.
    pub area: [f32; 4],
    /// How much of it is full, 0 to 1.
    pub part: f32,
    /// Pink, blue, red, green, yellow, purple or white, counted from 0.
    pub color: u32,
    /// How many parts lines divide it into, or 0.
    pub notches: u32,
}

/// How the names over heads are drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NameTags {
    /// Whether they are drawn at all; off leaves the world as it is without them.
    pub shown: bool,
    pub scale: f32,
    /// Whether the plate behind the words is drawn.
    pub background: bool,
    /// The plate's colour, alpha included.
    pub plate: u32,
    /// Its corners' radius in GUI pixels; 0 is square.
    pub round: f32,
    /// Extra room around the words in GUI pixels: across, then up and down.
    pub pad: [f32; 2],
    /// The player's own as well, in third person.
    pub own: bool,
    /// Whether the registered letter maker writes them; `None` follows the rest of the game.
    pub letters: Option<bool>,
    /// The words cast a shadow.
    pub shadow: bool,
    /// The colour of words that have none of their own, `0xRRGGBB`.
    pub ink: u32,
    /// Draw every word in [`Self::ink`], whatever colour a server gave it.
    pub plain: bool,
    /// A line around the plate: its colour, alpha included, and its width in GUI pixels.
    pub edge: (u32, f32),
    /// How much higher they hang, in GUI pixels at the game's size.
    pub lift: f32,
}

impl Default for NameTags {
    fn default() -> Self {
        Self {
            shown: true,
            scale: 1.0,
            background: true,
            plate: 0x3F00_0000,
            round: 0.0,
            pad: [0.0, 0.0],
            own: false,
            letters: None,
            shadow: false,
            ink: 0xFF_FFFF,
            plain: false,
            edge: (0, 0.0),
            lift: 0.0,
        }
    }
}

/// Draws the PvP & HUD widgets in the engine's place: it gets what they show and decides how and
/// where. The engine then draws none and its own HUD editor has nothing to move.
pub trait Presenter: Sync {
    fn draw(&self, widgets: &[Widget], stage: &mut dyn Stage);
    /// The left button was pressed at a place on the HUD while the chat is open; whether it was
    /// meant for something there.
    fn click(&self, _at: (f32, f32)) -> bool {
        false
    }
    /// The key of a registered mapping ([`crate::actions::register`]) went down during play;
    /// whether it was one of the presenter's.
    fn action(&self, _mapping: &'static str) -> bool {
        false
    }
    /// Local flight multiplier for Creative mode. Called once per movement
    /// tick, including inactive ticks so temporary choices can be cleared. The
    /// engine checks permission and supplies the state of registered mappings.
    fn creative_flight(&self, _active: bool, _down: &dyn Fn(&str) -> bool) -> f32 {
        1.0
    }
    /// How to draw a layer of the game's own (`minecraft:title`), which must be one of flat
    /// quads; `None` leaves it alone. Asked every frame, as the layer is about to be drawn.
    fn layer(&self, _id: &str) -> Option<LayerLook> {
        None
    }
    /// Where the top left corner of such a layer goes, in GUI pixels. `area` is where the game
    /// has it, before its scale: left, top, width and height.
    fn place(&self, _id: &str, area: [f32; 4]) -> [f32; 2] {
        [area[0], area[1]]
    }
    fn name_tags(&self) -> NameTags {
        NameTags::default()
    }
    /// The bars of `minecraft:boss_overlay` when its look has no background: only their names
    /// are drawn. Comes before [`Presenter::place`].
    fn boss_bars(&self, _bars: &[BossBar]) {}
}

static PRESENTERS: Registry<dyn Presenter> = Registry::new();

/// Hands the PvP & HUD widgets to `presenter`. The first one registered is used.
pub fn present(presenter: &'static dyn Presenter) -> Result<(), TooLate> {
    PRESENTERS.register(presenter)
}

/// The engine's side. Only the engine calls it.
pub mod engine {
    use super::*;

    /// Who draws the widgets instead of the engine.
    pub fn presenter() -> Option<&'static dyn Presenter> {
        PRESENTERS.all().first().copied()
    }

    /// [`Presenter::layer`] of who draws the widgets.
    pub fn layer(id: &str) -> Option<LayerLook> {
        presenter()?.layer(id)
    }

    /// [`Presenter::place`] of who draws the widgets.
    pub fn place(id: &str, area: [f32; 4]) -> [f32; 2] {
        presenter().map_or([area[0], area[1]], |presenter| presenter.place(id, area))
    }

    /// [`Presenter::boss_bars`] of who draws the widgets.
    pub fn boss_bars(bars: &[BossBar]) {
        if let Some(presenter) = presenter() {
            presenter.boss_bars(bars);
        }
    }

    /// [`Presenter::name_tags`] of who draws the widgets.
    pub fn name_tags() -> NameTags {
        presenter().map(Presenter::name_tags).unwrap_or_default()
    }

    /// Every registered layer, sealing the list on the first call.
    pub fn all() -> &'static [&'static dyn Layer] {
        LAYERS.all()
    }
}
