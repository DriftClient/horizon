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
    /// The registered screen with this id ([`crate::screens::OverlayScreen`]), over the title.
    Screen(&'static str),
    /// The Multiplayer server list. From the pause menu it shows over the world, which runs on
    /// until a server is joined.
    Servers,
}

/// A button of a screen a [`Front`] draws, in GUI pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct FrontButton {
    /// `singleplayer`, `multiplayer`, `minecraft-realms`, `friends`, `language`,
    /// `accessibility-settings`, `options`, `quit-game` on the title screen; empty for one a
    /// crate added. In the lists buttons come in a fixed order and may have no id.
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
    pub h: f32,
}

/// Where a front puts a screen's list. Rows are `row` high.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct List {
    pub top: f32,
    pub bottom: f32,
    pub width: f32,
    pub row: f32,
}

/// A row of the list that is on screen.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FrontRow {
    /// Its place as x, y, width and height.
    pub area: [f32; 4],
    /// `about` is what a server says of itself, for [`Stage::motd`].
    pub motd: bool,
    pub selected: bool,
    pub hover: bool,
    /// Something to choose, rather than a heading between the rows.
    pub entry: bool,
    pub name: String,
    pub about: String,
    /// Short text for its far end: a date, or how many play.
    pub status: String,
    /// Something is wrong with it, and `about` says what.
    pub trouble: bool,
    /// A server's connection: 1 to 5 bars, 0 for none, -1 while asking. `None` for a world.
    pub bars: Option<i8>,
}

/// A text field of a small screen a front draws ([`Front::form`]).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FrontField {
    pub label: String,
    /// What is typed goes there.
    pub focused: bool,
}

/// One frame of a screen.
pub struct Scene<'a> {
    /// `title`, `worlds`, `servers`, `pause` or a small screen's ([`Front::form`]).
    pub screen: &'static str,
    /// Its heading in the player's language.
    pub heading: &'a str,
    pub buttons: &'a [FrontButton],
    pub rows: &'a [FrontRow],
    /// The search field's text, and whether it is being typed in.
    pub search: Option<(&'a str, bool)>,
    /// How far the list is scrolled, and the height of all its rows.
    pub scroll: [f32; 2],
    /// A small screen's text fields, and a line below its message.
    pub fields: &'a [FrontField],
    pub note: &'a str,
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
    /// Draw from this picture instead, which every surface shares ([`crate::pictures`]). Call it
    /// again when the picture changed.
    fn share_image(&mut self, _sheet: &crate::pictures::Sheet<'_>) {}
    fn has_image(&self) -> bool;
    fn textured(&mut self, points: [[f32; 2]; 4], uv: [[f32; 2]; 4], argb: u32);
    /// A rectangle drawn with the executable's own shader (`crate::shaders::Pane`).
    fn pane(&mut self, _pane: &crate::shaders::Pane) {}
    /// The picture of an icon button, by its place in the list, `size` GUI pixels wide.
    fn icon(&mut self, button: usize, x: f32, y: f32, size: f32);
    /// A row's picture, by its place in the list, its corners `round` GUI pixels,
    /// under `masks`.
    fn picture(
        &mut self,
        row: usize,
        at: [f32; 3],
        round: f32,
        masks: &[crate::screens::Mask],
        alpha: f32,
    );
    /// What a server says of itself, by its row, in the game's own font and colours: two lines at
    /// most, from `x` and `y`, `width` GUI pixels wide and `size` times as large as in the game.
    fn motd(
        &mut self,
        row: usize,
        at: [f32; 3],
        size: f32,
        masks: &[crate::screens::Mask],
        alpha: f32,
    );
    /// How high a small screen's message is (why a connection ended, what is asked) when `width`
    /// GUI pixels wide and `size` times as large as in the game; 0 without one.
    fn message_height(&self, _width: f32, _size: f32) -> f32 {
        0.0
    }
    /// The message in its own colours, its lines centred in `area` from the top and left out
    /// below it.
    fn message(&mut self, _area: [f32; 4], _size: f32, _alpha: f32) {}
    /// What is typed in a field, by its place in the list, with the cursor. The front draws the
    /// box around it; the text is as large as in the game in one 20 GUI pixels high, and grows
    /// with it.
    fn field(&mut self, _field: usize, _area: [f32; 4], _alpha: f32) {}
}

/// Lays out and draws the title screen, the world list, the server list and the pause menu, and
/// whichever small screens it takes. The engine keeps what they do: clicks, keys, narration and tooltips.
pub trait Front: Sync {
    /// Whether it draws `screen` now (`title`, `worlds`, `servers` with the small screens around
    /// it, or `pause`), or leaves it to vanilla.
    fn wants(&self, _screen: &str) -> bool {
        true
    }
    /// Move and size a screen's buttons for a window of `size`; it must answer the same for the
    /// same size, since clicks ask again. The pause menu's `save-and-quit-to-title` may also be
    /// called `disconnect` or `leave`.
    fn place(&self, screen: &str, buttons: &mut [FrontButton], size: (f32, f32));
    /// Where a screen's list goes, by the same rule.
    fn list(&self, screen: &str, size: (f32, f32)) -> List;
    /// Where the world list's search field goes: x, y, width and height.
    fn search(&self, size: (f32, f32)) -> [f32; 4];
    /// Whether the front draws the small screen called `screen` (`add_server`, `edit_server`,
    /// `direct_connect`, `server_delete`, `friends_join`, `disconnected`), and where its text
    /// fields go: x, y, width and height, by the rule of [`Self::place`].
    fn form(&self, _screen: &str, _fields: &mut [[f32; 4]], _size: (f32, f32)) -> bool {
        false
    }
    /// The colour of the few words the engine writes over the front, `0xAARRGGBB`.
    fn ink(&self) -> u32 {
        u32::MAX
    }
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

    /// Whether the pause menu has it too, as a full-width row above Options.
    fn in_pause(&self) -> bool {
        false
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

    /// Who draws `screen`: see [`super::Front::wants`].
    pub fn front(screen: &str) -> Option<&'static dyn super::Front> {
        let front = super::FRONTS.all().first().copied();
        front.filter(|front| front.wants(screen))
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
