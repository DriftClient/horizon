//! Buttons a crate above the engine adds to the title screen (`docs/layers.md`, "Title screen
//! buttons"). A crate implements [`Button`] and [`register`]s it before the game starts; the
//! engine asks each registered button whether it is [`shown`](Button::shown) and gives each shown
//! button a full-width row below Minecraft Realms. With none shown, the title keeps vanilla's
//! layout.
use crate::{TooLate, registry::Registry};

/// What the title screen knows when asking whether an added button should show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Title {
    /// The number of mod packages installed in the mods folder.
    pub mods: usize,
}

impl Title {
    pub fn new(mods: usize) -> Self {
        Self { mods }
    }
}

/// The engine screen pressing an added title button opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Opens {
    /// The Mods screen.
    Mods,
}

/// A button of the title screen as a [`Front`] gets it. Its height is always 20 GUI pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct FrontButton {
    /// `singleplayer`, `multiplayer`, `minecraft-realms`, `friends`, `language`,
    /// `accessibility-settings`, `options`, `quit-game`; empty for one a crate added.
    pub id: &'static str,
    pub label: String,
    /// It shows a picture instead of its label.
    pub icon: bool,
    pub enabled: bool,
    /// Under the mouse, or focused by the keyboard or a controller.
    pub hover: bool,
    pub x: f32,
    pub y: f32,
    pub w: f32,
}

/// Where a front puts a screen's list. Rows are `row` high; the engine writes each one's text
/// and 32 pixel picture into its middle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct List {
    pub top: f32,
    pub bottom: f32,
    pub width: f32,
    pub row: f32,
}

/// A row of the list that is on screen, as x, y, width and height.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FrontRow {
    pub area: [f32; 4],
    pub selected: bool,
    pub hover: bool,
    /// Something to choose, rather than a heading between the rows.
    pub entry: bool,
}

/// One frame of a screen.
pub struct Scene<'a> {
    /// `title`, `worlds`, `servers` or `pause`.
    pub screen: &'static str,
    /// Its heading in the player's language.
    pub heading: &'a str,
    /// The title screen's buttons. The other screens draw their own over the front.
    pub buttons: &'a [FrontButton],
    pub rows: &'a [FrontRow],
}

/// What a [`Front`] draws with, in GUI pixels.
pub trait Stage {
    fn size(&self) -> (f32, f32);
    /// Window pixels per GUI pixel.
    fn scale(&self) -> f32;
    /// How far the screen has faded in, from 0 to 1.
    fn fade(&self) -> f32;
    /// The front's own picture ([`crate::screens::Canvas::set_image`]), kept with the screen.
    fn set_image(&mut self, width: u32, height: u32, rgba: &[u8]);
    fn has_image(&self) -> bool;
    fn textured(&mut self, points: [[f32; 2]; 4], uv: [[f32; 2]; 4], argb: u32);
    /// The picture of an icon button, by its place in the list, `size` GUI pixels wide.
    fn icon(&mut self, button: usize, x: f32, y: f32, size: f32);
}

/// Lays out the title screen, the world list, the server list and the pause menu, and draws
/// what is theirs alone. The engine keeps the background, the words in lists and what buttons do.
pub trait Front: Sync {
    /// Move and size a screen's buttons for a window of `size`; it must answer the same for the
    /// same size, since clicks ask again. The pause menu's `save-and-quit-to-title` may also be
    /// called `disconnect` or `leave`.
    fn place(&self, screen: &str, buttons: &mut [FrontButton], size: (f32, f32));
    /// Where a screen's list goes, by the same rule.
    fn list(&self, screen: &str, size: (f32, f32)) -> List;
    /// Where the world list's search field goes: x, y and width.
    fn search(&self, size: (f32, f32)) -> [f32; 3];
    fn draw(&self, scene: &Scene<'_>, stage: &mut dyn Stage);
}

static FRONTS: Registry<dyn Front> = Registry::new();

/// Gives the title screen to `front`. The first one registered is used.
pub fn set_front(front: &'static dyn Front) -> Result<(), TooLate> {
    FRONTS.register(front)
}

/// A button a crate above the engine adds to the title screen.
pub trait Button: Sync {
    /// Translation key for the button's label.
    fn label(&self) -> &'static str;

    /// Whether the button is shown on the title screen given its current state.
    fn shown(&self, _title: &Title) -> bool {
        true
    }

    /// Which engine screen pressing this button opens.
    fn opens(&self) -> Opens;
}

static BUTTONS: Registry<dyn Button> = Registry::new();

/// Registers a title screen button before the game starts.
pub fn register(button: &'static dyn Button) -> Result<(), TooLate> {
    BUTTONS.register(button)
}

/// The engine's side. Only the engine calls it.
pub mod engine {
    /// The registered title buttons, sealing the list on the first call.
    pub fn all() -> &'static [&'static dyn super::Button] {
        super::BUTTONS.all()
    }

    /// Who draws the title screen's front.
    pub fn front() -> Option<&'static dyn super::Front> {
        super::FRONTS.all().first().copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct WhenMods;

    impl Button for WhenMods {
        fn label(&self) -> &'static str {
            "example.mods"
        }

        fn shown(&self, title: &Title) -> bool {
            title.mods > 0
        }

        fn opens(&self) -> Opens {
            Opens::Mods
        }
    }

    static WHEN_MODS: WhenMods = WhenMods;

    #[test]
    fn registered_buttons_are_returned_and_late_ones_are_refused() {
        register(&WHEN_MODS).unwrap();
        let all = engine::all();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].label(), "example.mods");
        assert!(!all[0].shown(&Title::new(0)));
        assert!(all[0].shown(&Title::new(1)));
        assert_eq!(all[0].opens(), Opens::Mods);
        assert_eq!(register(&WHEN_MODS), Err(TooLate));
    }
}
