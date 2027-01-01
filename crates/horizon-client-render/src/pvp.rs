//! PvP and HUD options (`docs/pvp.md`): a custom crosshair, block outline, hit colour and HUD
//! widgets (`pvp_hud`). Kept in
//! `horizon-extras.txt` with the other extras ([`crate::extras::Extras::pvp`]) and shown on
//! Horizon Settings > PvP & HUD. Every option is off by default, so the game looks like
//! vanilla until the player changes one, and none of them shows anything vanilla doesn't
//! already tell the player.
/// What the renderer reads of these options each frame (`gfx::Frame::look`), through the look.
pub use horizon_hooks::look::Frame;
use horizon_hooks::look::Look;
use std::borrow::Cow;

/// A colour of the PvP options: one of the picker's palette, or any other ([`Colour::Rgb`]).
/// `Inverted` is vanilla's crosshair blend: the colour under it, inverted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Colour {
    Inverted,
    White,
    Red,
    Orange,
    Yellow,
    Green,
    Cyan,
    Blue,
    Magenta,
    Black,
    /// Any other, as `0xAARRGGBB`: written `#aarrggbb` in the file. It keeps its own opacity
    /// where the named ones take the option's.
    Custom(u32),
    Rgb([u8; 3]),
}
impl std::fmt::Display for Colour {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Colour::Custom(argb) => write!(f, "#{argb:08x}"),
            named => f.write_str(&named.name()),
        }
    }
}
impl Colour {
    /// The palette.
    pub const ALL: [Colour; 10] = [
        Colour::Inverted,
        Colour::White,
        Colour::Red,
        Colour::Orange,
        Colour::Yellow,
        Colour::Green,
        Colour::Cyan,
        Colour::Blue,
        Colour::Magenta,
        Colour::Black,
    ];
    /// How the settings file writes it: a palette colour's name, else `#rrggbb`.
    pub fn name(self) -> Cow<'static, str> {
        Cow::Borrowed(match self {
            Colour::Inverted => "inverted",
            Colour::White => "white",
            Colour::Red => "red",
            Colour::Orange => "orange",
            Colour::Yellow => "yellow",
            Colour::Green => "green",
            Colour::Cyan => "cyan",
            Colour::Blue => "blue",
            Colour::Magenta => "magenta",
            Colour::Black => "black",
            Colour::Custom(_) => "custom",
            Colour::Rgb([r, g, b]) => return Cow::Owned(format!("#{r:02x}{g:02x}{b:02x}")),
        })
    }
    fn english(self) -> &'static str {
        match self {
            Colour::Inverted => "Inverted",
            Colour::White => "White",
            Colour::Red => "Red",
            Colour::Orange => "Orange",
            Colour::Yellow => "Yellow",
            Colour::Green => "Green",
            Colour::Cyan => "Cyan",
            Colour::Blue => "Blue",
            Colour::Magenta => "Magenta",
            Colour::Black => "Black",
            Colour::Custom(_) => "Custom",
            Colour::Rgb(_) => "",
        }
    }
    /// What its setting shows: `#RRGGBB`, or the name of `Inverted`, which has no code.
    pub fn code(self) -> String {
        match self {
            Colour::Inverted => self.label(),
            _ => Colour::Rgb(self.rgb()).name().to_uppercase(),
        }
    }
    /// The name in the current language; `#RRGGBB` for a mixed one.
    pub fn label(self) -> String {
        if let Colour::Rgb(_) = self {
            return self.name().to_uppercase();
        }
        crate::lang::get_or(
            &format!("horizon.pvp.colour.{}", self.name()),
            self.english(),
        )
    }
    /// Opaque ARGB; white for `Inverted` (the blend makes it the inverse).
    pub fn argb(self) -> u32 {
        match self {
            Colour::Inverted | Colour::White => 0xFFFF_FFFF,
            Colour::Red => 0xFFFF_0000,
            Colour::Orange => 0xFFFF_A020,
            Colour::Yellow => 0xFFFF_FF40,
            Colour::Green => 0xFF40_FF40,
            Colour::Cyan => 0xFF40_FFFF,
            Colour::Blue => 0xFF40_80FF,
            Colour::Magenta => 0xFFFF_40FF,
            Colour::Black => 0xFF00_0000,
            Colour::Custom(argb) => argb,
            Colour::Rgb([r, g, b]) => u32::from_be_bytes([0xFF, r, g, b]),
        }
    }
    /// The solid colour of these bytes: the palette's where it has it.
    pub fn from_rgb(rgb: [u8; 3]) -> Colour {
        let mut palette = Self::ALL[1..].iter().copied();
        palette.find(|c| c.rgb() == rgb).unwrap_or(Colour::Rgb(rgb))
    }
    /// Its red, green and blue; white's for `Inverted`.
    pub fn rgb(self) -> [u8; 3] {
        let [_, r, g, b] = self.argb().to_be_bytes();
        [r, g, b]
    }
    /// A colour's code as a player types it: six digits, with or without the `#`.
    pub fn from_code(code: &str) -> Option<Colour> {
        let code = code.trim();
        let digits = code.strip_prefix('#').unwrap_or(code);
        if digits.len() != 6 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let [_, r, g, b] = u32::from_str_radix(digits, 16).ok()?.to_be_bytes();
        Some(Self::from_rgb([r, g, b]))
    }
    fn parse(s: &str) -> Option<Colour> {
        if let Some(hex) = s.strip_prefix('#').filter(|h| h.len() == 8) {
            let whole = hex.len() == 8 && hex.bytes().all(|b| b.is_ascii_hexdigit());
            return u32::from_str_radix(hex, 16)
                .ok()
                .filter(|_| whole)
                .map(Colour::Custom);
        }
        if s.starts_with('#') {
            return Self::from_code(s);
        }
        Self::ALL.into_iter().find(|c| c.name() == s)
    }
    /// The colour at `percent` opacity, as ARGB.
    pub fn with_opacity(self, percent: u8) -> u32 {
        if let Colour::Custom(argb) = self {
            return argb;
        }
        self.argb() & 0x00FF_FFFF | alpha(percent) << 24
    }
}
/// `percent` of 255, rounded.
fn alpha(percent: u8) -> u32 {
    (u32::from(percent.min(100)) * 255 + 50) / 100
}

/// The next (or previous) value of `all` after `v`, wrapping.
fn step<T: Copy + PartialEq>(all: &[T], v: T, back: bool) -> T {
    let i = all.iter().position(|&x| x == v).unwrap_or(0);
    let n = all.len();
    all[if back { (i + n - 1) % n } else { (i + 1) % n }]
}
/// `v` `by` up or down within `lo..=hi`, wrapping.
fn step_by(v: u8, (lo, hi): (u8, u8), by: u8, back: bool) -> u8 {
    match (back, v) {
        (false, v) if v >= hi => lo,
        (false, v) => (v + by).min(hi),
        (true, v) if v <= lo => hi,
        (true, v) => v.saturating_sub(by).max(lo),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    /// Four arms, as vanilla's.
    Cross,
    /// No arm above.
    T,
    /// Four diagonal arms.
    X,
    Circle,
    Square,
    /// Only the dot.
    Dot,
}
impl Shape {
    pub const ALL: [Shape; 6] = [
        Shape::Cross,
        Shape::T,
        Shape::X,
        Shape::Circle,
        Shape::Square,
        Shape::Dot,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Shape::Cross => "cross",
            Shape::T => "t",
            Shape::X => "x",
            Shape::Circle => "circle",
            Shape::Square => "square",
            Shape::Dot => "dot",
        }
    }
    fn english(self) -> &'static str {
        match self {
            Shape::Cross => "Cross",
            Shape::T => "T",
            Shape::X => "X",
            Shape::Circle => "Circle",
            Shape::Square => "Square",
            Shape::Dot => "Dot",
        }
    }
    pub fn label(self) -> String {
        crate::lang::get_or(
            &format!("horizon.pvp.shape.{}", self.name()),
            self.english(),
        )
    }
    fn parse(s: &str) -> Option<Shape> {
        Self::ALL.into_iter().find(|c| c.name() == s)
    }
}

/// A time of day this player's view can stay at (`ViewTime::day_time` in vanilla's ticks).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewTime {
    Morning,
    Noon,
    Sunset,
    Midnight,
    /// Any other, in ticks of the day: written as the number in the file.
    At(u16),
}
impl std::fmt::Display for ViewTime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ViewTime::At(ticks) => write!(f, "{ticks}"),
            named => f.write_str(&named.name()),
        }
    }
}
impl ViewTime {
    pub const ALL: [ViewTime; 4] = [
        ViewTime::Morning,
        ViewTime::Noon,
        ViewTime::Sunset,
        ViewTime::Midnight,
    ];
    pub fn name(self) -> &'static str {
        match self {
            ViewTime::Morning => "morning",
            ViewTime::Noon => "noon",
            ViewTime::Sunset => "sunset",
            ViewTime::Midnight => "midnight",
            ViewTime::At(_) => "custom",
        }
    }
    fn english(self) -> &'static str {
        match self {
            ViewTime::Morning => "Morning",
            ViewTime::Noon => "Noon",
            ViewTime::Sunset => "Sunset",
            ViewTime::Midnight => "Midnight",
            ViewTime::At(_) => "Custom",
        }
    }
    /// The time of day it shows, as `/time set` takes it.
    pub fn day_time(self) -> i64 {
        match self {
            ViewTime::Morning => 1000,
            ViewTime::Noon => 6000,
            ViewTime::Sunset => 12500,
            ViewTime::Midnight => 18000,
            ViewTime::At(ticks) => i64::from(ticks % 24000),
        }
    }
    pub fn label(self) -> String {
        crate::lang::get_or(&format!("horizon.pvp.time.{}", self.name()), self.english())
    }
    fn parse(s: &str) -> Option<Self> {
        if let Ok(ticks) = s.parse::<u16>() {
            return (ticks < 24000).then_some(ViewTime::At(ticks));
        }
        Self::ALL.into_iter().find(|c| c.name() == s)
    }
}
/// The weather this player's view can show.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewWeather {
    Clear,
    Rain,
    Thunder,
}
impl ViewWeather {
    pub const ALL: [ViewWeather; 3] = [ViewWeather::Clear, ViewWeather::Rain, ViewWeather::Thunder];
    pub fn name(self) -> &'static str {
        match self {
            ViewWeather::Clear => "clear",
            ViewWeather::Rain => "rain",
            ViewWeather::Thunder => "thunder",
        }
    }
    fn english(self) -> &'static str {
        match self {
            ViewWeather::Clear => "Clear",
            ViewWeather::Rain => "Rain",
            ViewWeather::Thunder => "Thunder",
        }
    }
    /// `Level.getRainLevel` and `getThunderLevel` as `/weather` leaves them.
    pub fn levels(self) -> (f32, f32) {
        match self {
            ViewWeather::Clear => (0.0, 0.0),
            ViewWeather::Rain => (1.0, 0.0),
            ViewWeather::Thunder => (1.0, 1.0),
        }
    }
    pub fn label(self) -> String {
        crate::lang::get_or(
            &format!("horizon.pvp.weather.{}", self.name()),
            self.english(),
        )
    }
    fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.name() == s)
    }
}
/// The crosshair's look. Its defaults draw vanilla's: a 15-pixel cross, one pixel thick,
/// inverting what is under it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Crosshair {
    /// Whether this replaces vanilla's sprite at all. A file from before the
    /// change alone was enough writes it too (`switched_off`).
    pub custom: bool,
    pub shape: Shape,
    /// Arm length in GUI pixels (the circle's and square's radius past the gap).
    pub size: u8,
    pub gap: u8,
    pub thickness: u8,
    pub colour: Colour,
    /// A one-pixel black rim around every part.
    pub outline: bool,
    /// A dot in the middle.
    pub dot: bool,
    /// Tint over players and enemies, and over other visible mobs.
    pub hover: Option<Colour>,
    pub passive: Option<Colour>,
    /// Use the active pack's full sprite at this GUI size.
    pub pack: bool,
    pub pack_size: u8,
    /// Allow the pack sprite or inverted ink to blend against the world.
    pub invert: bool,
    /// Shown in third person as well.
    pub third_person: bool,
}
pub const SIZES: (u8, u8) = (1, 12);
pub const GAPS: (u8, u8) = (0, 8);
pub const THICKNESSES: (u8, u8) = (1, 4);
impl Default for Crosshair {
    fn default() -> Self {
        Self {
            custom: false,
            shape: Shape::Cross,
            size: 7,
            gap: 0,
            thickness: 1,
            colour: Colour::Inverted,
            outline: false,
            dot: false,
            hover: None,
            passive: None,
            pack: false,
            pack_size: 15,
            invert: true,
            third_person: false,
        }
    }
}

/// The crosshair's pixels on a 64x64 grid centred on bit 32 of row 32 (the middle pixel of
/// vanilla's 15x15 sprite): bit `x` of row `y` is the pixel `x - 32`, `y - 32` from it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mask(pub [u64; 64]);
pub const MASK_CENTRE: i32 = 32;
impl Mask {
    fn set(&mut self, x: i32, y: i32) {
        let (gx, gy) = (x + MASK_CENTRE, y + MASK_CENTRE);
        if (0..64).contains(&gx) && (0..64).contains(&gy) {
            self.0[gy as usize] |= 1 << gx;
        }
    }
    fn rect(&mut self, x0: i32, y0: i32, x1: i32, y1: i32) {
        for y in y0..=y1 {
            for x in x0..=x1 {
                self.set(x, y);
            }
        }
    }
    pub fn get(&self, x: i32, y: i32) -> bool {
        let (gx, gy) = (x + MASK_CENTRE, y + MASK_CENTRE);
        (0..64).contains(&gx) && (0..64).contains(&gy) && self.0[gy as usize] >> gx & 1 == 1
    }
    /// The pixels around this mask's (eight neighbours) that are not in it.
    pub fn rim(&self) -> Mask {
        let mut grown = [0u64; 64];
        for (y, &row) in self.0.iter().enumerate() {
            let spread = row | row << 1 | row >> 1;
            for dy in [y.wrapping_sub(1), y, y + 1] {
                if let Some(g) = grown.get_mut(dy) {
                    *g |= spread;
                }
            }
        }
        for (g, &row) in grown.iter_mut().zip(&self.0) {
            *g &= !row;
        }
        Mask(grown)
    }
    /// Each row's runs of set pixels as (x0, y, x1) offsets from the centre, `x1` exclusive.
    pub fn runs(&self) -> impl Iterator<Item = (i32, i32, i32)> + '_ {
        self.0.iter().enumerate().flat_map(|(y, &row)| {
            let mut bits = row;
            std::iter::from_fn(move || {
                if bits == 0 {
                    return None;
                }
                let start = bits.trailing_zeros();
                let len = (bits >> start).trailing_ones();
                bits &= !((((1u128 << len) - 1) as u64) << start);
                let y = y as i32 - MASK_CENTRE;
                let x0 = start as i32 - MASK_CENTRE;
                Some((x0, y, x0 + len as i32))
            })
        })
    }
}
impl Crosshair {
    /// The pixels of the shape and its dot.
    pub fn mask(&self) -> Mask {
        let mut m = Mask([0; 64]);
        let t = i32::from(self.thickness.clamp(THICKNESSES.0, THICKNESSES.1));
        // A thickness band centred on the middle pixel (the extra pixel of an even one
        // below and right).
        let (lo, hi) = (-(t - 1) / 2, -(t - 1) / 2 + t - 1);
        let size = i32::from(self.size.clamp(SIZES.0, SIZES.1));
        let gap = i32::from(self.gap.min(GAPS.1));
        let (near, far) = (hi + 1 + gap, hi + gap + size);
        let (near_neg, far_neg) = (lo - 1 - gap, lo - gap - size);
        match self.shape {
            Shape::Cross | Shape::T => {
                m.rect(near, lo, far, hi);
                m.rect(far_neg, lo, near_neg, hi);
                m.rect(lo, near, hi, far);
                if self.shape == Shape::Cross {
                    m.rect(lo, far_neg, hi, near_neg);
                }
                if gap == 0 {
                    m.rect(lo, lo, hi, hi);
                }
            }
            Shape::X => {
                for d in gap + 1..=gap + size {
                    for (sx, sy) in [(1, 1), (1, -1), (-1, 1), (-1, -1)] {
                        let (x, y) = (sx * d, sy * d);
                        m.rect(x + lo, y + lo, x + hi, y + hi);
                    }
                }
                if gap == 0 {
                    m.rect(lo, lo, hi, hi);
                }
            }
            Shape::Circle | Shape::Square => {
                let outer = gap + size;
                let inner = outer - t;
                for y in -outer..=outer {
                    for x in -outer..=outer {
                        let inside = |r: i32| match self.shape {
                            Shape::Circle => {
                                let d = ((x * x + y * y) as f32).sqrt();
                                d <= r as f32 + 0.5
                            }
                            _ => x.abs().max(y.abs()) <= r,
                        };
                        if inside(outer) && !inside(inner) {
                            m.set(x, y);
                        }
                    }
                }
            }
            Shape::Dot => {}
        }
        if self.dot || self.shape == Shape::Dot {
            m.rect(lo, lo, hi, hi);
        }
        m
    }
}

/// The crosshair's draw list, cached: rebuilt only when its settings change.
#[derive(Default)]
pub struct CrosshairCache {
    key: Option<Crosshair>,
    shape: Vec<(i32, i32, i32)>,
    rim: Vec<(i32, i32, i32)>,
}
impl CrosshairCache {
    /// The shape's runs and its outline's (empty without one), as [`Mask::runs`].
    pub fn runs(&mut self, c: &Crosshair) -> (&[(i32, i32, i32)], &[(i32, i32, i32)]) {
        if self.key != Some(*c) {
            let mask = c.mask();
            self.shape.clear();
            self.shape.extend(mask.runs());
            self.rim.clear();
            if c.outline {
                self.rim.extend(mask.rim().runs());
            }
            self.key = Some(*c);
        }
        (&self.shape, &self.rim)
    }
}

/// The block outline (`LevelRenderer.submitBlockOutline`). With nothing changed, vanilla's:
/// black at 40%, or the accessibility option's high contrast one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Outline {
    /// Whether this replaces vanilla's outline at all.
    pub custom: bool,
    /// The edges are drawn; without them only the fill is.
    pub lines: bool,
    /// A solid colour, at `opacity` percent.
    pub colour: Colour,
    pub opacity: u8,
    /// Times vanilla's width (`Window.getAppropriateLineWidth`).
    pub thickness: u8,
    /// The block's faces tinted with this colour, lightly.
    pub fill: Option<Colour>,
}
pub const OPACITIES: (u8, u8) = (10, 100);
pub const OUTLINE_THICKNESSES: (u8, u8) = (1, 8);
/// How much the fill covers the block's faces, in percent.
pub const FILL_OPACITY: u8 = 25;
impl Default for Outline {
    fn default() -> Self {
        Self {
            custom: false,
            lines: true,
            colour: Colour::Black,
            opacity: 40,
            thickness: 1,
            fill: None,
        }
    }
}
impl Outline {
    /// The stroke's ARGB and its width as a multiple of vanilla's; none while the switch is off.
    pub fn stroke(&self) -> Option<(u32, f32)> {
        self.custom.then(|| {
            (
                if self.lines {
                    self.colour.with_opacity(self.opacity)
                } else {
                    0
                },
                f32::from(self.thickness),
            )
        })
    }
    /// The fill's ARGB, when there is one and the switch is on.
    pub fn fill(&self) -> Option<u32> {
        self.fill
            .filter(|_| self.custom)
            .map(|c| c.with_opacity(FILL_OPACITY))
    }
}
/// The tint a hurt entity flashes (`OverlayTexture`'s red rows). With nothing changed,
/// vanilla's: red over 30%.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hit {
    /// Whether this replaces the game's own flash at all.
    pub custom: bool,
    pub colour: Colour,
    /// How much of the colour covers the entity, in percent.
    pub opacity: u8,
    /// Worn armour flashes too.
    pub armour: bool,
}
pub const HIT_OPACITIES: (u8, u8) = (0, 100);
impl Default for Hit {
    fn default() -> Self {
        Self {
            custom: false,
            colour: Colour::Red,
            opacity: 30,
            armour: false,
        }
    }
}
impl Hit {
    /// The overlay texel as RGBA bytes in a little-endian u32 (WGSL's `unpack4x8unorm`), its alpha
    /// what of the entity's own colour stays (`entity.fsh` mixes by it); 0 for vanilla's texel.
    pub fn texel(&self) -> u32 {
        if !self.custom {
            return 0;
        }
        let [a, r, g, b] = self.colour.with_opacity(self.opacity).to_be_bytes();
        u32::from_le_bytes([r, g, b, 255 - a])
    }
}

/// The hitboxes F3+B shows. Its first settings are vanilla's; it only restyles them, so there is
/// no thickness over vanilla's (docs/pvp.md, Fair play).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hitboxes {
    /// The red line at the eye height.
    pub eye_line: bool,
    /// The blue line along the view.
    pub look_line: bool,
    /// The lines' width, in tenths of a pixel.
    pub thickness: u8,
    /// A solid colour.
    pub colour: Colour,
}
/// From one pixel, as a thinner line misses pixels and shows gaps, to vanilla's.
pub const HITBOX_THICKNESSES: (u8, u8) = (10, 25);
impl Default for Hitboxes {
    fn default() -> Self {
        Self {
            eye_line: true,
            look_line: true,
            thickness: HITBOX_THICKNESSES.1,
            colour: Colour::White,
        }
    }
}
impl Hitboxes {
    /// The lines' width in pixels.
    pub fn width(&self) -> f32 {
        f32::from(self.thickness) / 10.0
    }
}

impl Pvp {
    /// What the engine reads of these options (`horizon_hooks::look`): all it draws differently.
    /// Sets PvP & HUD's fields of `look`, the others' stay.
    pub fn apply(&self, look: &mut Look) {
        let (c, t) = (self.combat, self.tweaks);
        look.legacy_pose = c.legacy && c.hold;
        look.legacy_block = c.legacy && c.block;
        look.legacy_swing = c.legacy && c.swing;
        look.paced_swing = c.legacy && c.swing && c.paced;
        look.hide_attack_indicator = c.legacy && !c.indicator;
        look.mute_attack_sounds = c.legacy && c.sounds;
        look.hide_attack_particles = c.legacy && c.particles;
        look.frame.outline = self.outline.stroke();
        let (p, part) = (self.picture, |v: u8| f32::from(v) / 100.0);
        let blur = part(p.blur);
        (look.frame.picture.blur, look.frame.picture.smear) = match p.blur_kind {
            BlurKind::Smooth => (blur * 0.6, blur / 25.0),
            BlurKind::Camera => (0.0, blur / 20.0),
            BlurKind::Trail => (blur, 0.0),
        };
        look.frame.picture.blur_hand = p.blur_hand;
        look.frame.picture.smear_samples = u32::from(p.blur_samples);
        look.frame.picture.sharpness = part(p.sharpness);
        look.frame.picture.saturation = part(p.saturation);
        look.frame.picture.contrast = part(p.contrast);
        look.frame.picture.warmth = f32::from(p.warmth) / 100.0;
        look.frame.hurt_texel = self.hit.texel();
        look.frame.hurt_armor = self.hit.custom && self.hit.armour;
        look.frame.glint = t.glint_texel();
        look.shield_size = t.shield_size;
        look.totem_scale = f32::from(t.totem_size) / 100.0;
        look.fire_lower = f32::from(t.fire_lower) / 100.0;
        look.clear_lava = t.clear_lava;
        look.clear_water = t.clear_water || t.water_sight > 0;
        look.water_sight = f32::from(t.water_sight);
        look.lava_sight = f32::from(t.lava_sight);
        look.items_lie = t.items_lie;
        look.chat.timestamps = self.chat.timestamps;
        look.chat.compact = self.chat.compact;
        look.chat.copy = self.chat.copy;
        look.chat.search = self.chat.search;
        look.chat.history = self.chat.history;
        look.chat.clear_on_join = self.chat.clear_on_join;
        look.hide_effect_icons = self.hud.effects;
        look.time_of_day = t.time.map(ViewTime::day_time);
        look.weather = t.weather.map(ViewWeather::levels);
        let b = &self.hitboxes;
        look.hitboxes.hide_eye_line = !b.eye_line;
        look.hitboxes.hide_look_line = !b.look_line;
        look.hitboxes.colour = b.colour.argb();
        look.hitboxes.width = b.width();
    }
    /// [`Pvp::apply`] on vanilla's look.
    pub fn look(&self) -> Look {
        let mut look = Look::default();
        self.apply(&mut look);
        look
    }
}

/// The HUD widgets (`pvp_hud`), each in a corner of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hud {
    /// The armour worn, head first, with each piece's durability.
    pub armour: bool,
    pub armour_corner: Corner,
    pub armour_percent: bool,
    /// The space between two pieces, in GUI pixels.
    pub armour_gap: u8,
    /// The active effects: icon, name and level, time left. They replace vanilla's icons.
    pub effects: bool,
    pub effects_corner: Corner,
    /// How many of the held item the inventory holds (arrows with a bow or crossbow).
    pub held: bool,
    pub held_corner: Corner,
    /// The latency the server reports for this player (the tab list's bars), in multiplayer.
    pub ping: bool,
    pub ping_corner: Corner,
    /// The block position and the direction faced, as F3 shows them; hidden when F3 is
    /// reduced (`reducedDebugInfo`).
    pub coords: bool,
    pub coords_corner: Corner,
    /// The server's address, in multiplayer.
    pub server: bool,
    pub server_corner: Corner,
    /// Hits in a row the server confirmed, until this player is hurt or 3 seconds pass.
    pub combo: bool,
    pub combo_corner: Corner,
    /// Frames drawn in the last second.
    pub fps: bool,
    pub fps_corner: Corner,
    /// Left and right clicks in the last second.
    pub cps: bool,
    pub cps_corner: Corner,
    /// The movement keys, mouse buttons and jump, lit while held, with clicks per second.
    pub keys: bool,
    pub keys_corner: Corner,
    /// The computer's local time.
    pub clock: bool,
    pub clock_corner: Corner,
    /// How far the last hit landed from the eyes, for 3 seconds; it only measures.
    pub reach: bool,
    pub reach_corner: Corner,
    /// Horizontal speed in blocks per second.
    pub speed: bool,
    pub speed_corner: Corner,
    /// A dark box behind each widget.
    pub background: bool,
    /// The boxes' opacity, in percent.
    pub opacity: u8,
    /// The widgets' text colour (durability keeps its own).
    pub text: Colour,
    /// A shadow under the widgets' text, as vanilla's HUD text has.
    pub shadow: bool,
}
impl Hud {
    /// Whether any widget is on: with none, the HUD draws nothing and reads nothing.
    pub fn any(&self) -> bool {
        [
            self.armour,
            self.effects,
            self.held,
            self.ping,
            self.coords,
            self.server,
            self.combo,
            self.fps,
            self.cps,
            self.keys,
            self.clock,
            self.reach,
            self.speed,
        ]
        .contains(&true)
    }
}
impl Default for Hud {
    fn default() -> Self {
        Self {
            armour: false,
            armour_corner: Corner::BottomRight,
            armour_percent: false,
            armour_gap: pvp_hud::LINE_GAP,
            effects: false,
            effects_corner: Corner::TopRight,
            held: false,
            held_corner: Corner::BottomRight,
            ping: false,
            ping_corner: Corner::TopLeft,
            coords: false,
            coords_corner: Corner::TopLeft,
            server: false,
            server_corner: Corner::TopLeft,
            combo: false,
            combo_corner: Corner::TopLeft,
            fps: false,
            fps_corner: Corner::TopLeft,
            cps: false,
            cps_corner: Corner::TopLeft,
            keys: false,
            keys_corner: Corner::BottomLeft,
            clock: false,
            clock_corner: Corner::TopRight,
            reach: false,
            reach_corner: Corner::TopLeft,
            speed: false,
            speed_corner: Corner::TopLeft,
            background: true,
            opacity: HUD_OPACITY,
            text: Colour::White,
            shadow: true,
        }
    }
}
pub use crate::extras::Corner;
use crate::pvp_hud;
/// The widgets' boxes at first: the extras' 0x78 alpha, 47%.
pub const HUD_OPACITY: u8 = 47;
pub const HUD_OPACITIES: (u8, u8) = (0, 100);
pub const ARMOUR_GAPS: (u8, u8) = (0, 16);
impl Hud {
    /// The boxes' colour, ARGB.
    pub fn background_argb(&self) -> u32 {
        alpha(self.opacity) << 24
    }
}
/// The value of the view options while they follow the world.
fn world_label() -> String {
    crate::lang::get_or("horizon.pvp.view.world", "World's")
}
fn corner_label(c: Corner) -> String {
    crate::lang::get_or(&format!("horizon.pvp.corner.{}", c.name()), c.label())
}

/// Smaller changes to what vanilla shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tweaks {
    /// Enchantment levels as numbers in tooltips ("Sharpness 5").
    pub numeric_enchants: bool,
    /// How far down the first-person fire overlay moves, in percent of its height (0: vanilla).
    pub fire_lower: u8,
    /// The first-person shield's size, in percent (100: vanilla).
    pub shield_size: u8,
    /// The totem animation's size, in percent (100: vanilla).
    pub totem_size: u8,
    /// The enchantment glint's colour; `None` is vanilla's purple.
    pub glint: Option<Colour>,
    /// Water fog as after 30 seconds under water (vanilla's clearest), from the first moment.
    pub clear_water: bool,
    /// Lava fog as with Fire Resistance (vanilla's clearest), without the effect.
    pub clear_lava: bool,
    /// How far one sees under water, in blocks; 0 for as far as the options above say.
    pub water_sight: u8,
    /// The same in lava.
    pub lava_sight: u8,
    /// Dropped items lie on the ground and tumble as they fall instead of floating and turning.
    pub items_lie: bool,
    /// 1.8.9's sneak camera: the eye height jumps instead of easing halfway.
    pub sneak_snap: bool,
    /// The mouse wheel turns the hotbar.
    pub hotbar_scroll: bool,
    /// 1.8.9's crouch pose: the legs rise and the head drops only a little
    /// instead of the body and arms sinking (see `mobs::anim::crouch_offsets`).
    pub legacy_crouch_pose: bool,
    /// The time of day this player sees, `None` for the world's. Never sent to the server.
    pub time: Option<ViewTime>,
    /// The weather this player sees, `None` for the world's. Never sent to the server.
    pub weather: Option<ViewWeather>,
}
impl Default for Tweaks {
    fn default() -> Self {
        Self {
            numeric_enchants: false,
            fire_lower: 0,
            shield_size: 100,
            totem_size: 100,
            glint: None,
            clear_water: false,
            clear_lava: false,
            water_sight: 0,
            lava_sight: 0,
            items_lie: false,
            sneak_snap: false,
            hotbar_scroll: true,
            legacy_crouch_pose: false,
            time: None,
            weather: None,
        }
    }
}
pub const FIRE_LOWER: (u8, u8) = (0, 80);
pub const SHIELD_SIZES: (u8, u8) = (50, 100);
pub const TOTEM_SIZES: (u8, u8) = (25, 100);
impl Tweaks {
    /// `colour` as the glint shaders read it: `0` for vanilla's, else `0xFF` alpha over RGB in
    /// little-endian bytes (`unpack4x8unorm`'s order).
    pub fn glint_texel(&self) -> u32 {
        self.glint.map_or(0, |c| {
            // The glint is added to what is under it: a fainter one is a darker one.
            let [a, r, g, b] = c.argb().to_be_bytes();
            let part = |v: u8| (u32::from(v) * u32::from(a) / 255) as u8;
            u32::from_le_bytes([part(r), part(g), part(b), 255])
        })
    }
}

/// Chat options.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChatOptions {
    /// The local time before each message.
    pub timestamps: bool,
    /// A message repeated in a row shows once with its count.
    pub compact: bool,
    /// A click on a message (where it has no click action) copies it.
    pub copy: bool,
    /// Ctrl+F in the chat searches the chat's messages.
    pub search: bool,
    /// Maximum messages kept in each chat history (100 to 16,384).
    pub history: u32,
    /// Clear chat history when joining or switching servers.
    pub clear_on_join: bool,
}

impl Default for ChatOptions {
    fn default() -> Self {
        Self {
            timestamps: false,
            compact: false,
            copy: false,
            search: false,
            history: 1000,
            clear_on_join: true,
        }
    }
}

/// Combat feel (`docs/pvp.md`): how fights look. Legacy draws them as 1.8.9 did; what the
/// game sends to a server never changes, so a vanilla server and its anticheat see 26.3.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Combat {
    /// Legacy (1.8.9) instead of Modern.
    pub legacy: bool,
    /// Under Legacy, a sword is held up while use is held.
    pub block: bool,
    /// Under Legacy, flat items are held as 1.8.9 held them.
    pub hold: bool,
    /// Under Legacy, the hand doesn't dip after a hit.
    pub swing: bool,
    /// With `swing`, a hit's swing is stretched over the attack cooldown.
    pub paced: bool,
    /// Under Legacy, the sweep and the damage hearts are left out.
    pub particles: bool,
    /// Keep the attack indicator under Legacy (1.8.9 had none).
    pub indicator: bool,
    /// Under Legacy, silence the attack sounds 1.9 added (1.8.9 played none on a hit).
    pub sounds: bool,
    /// The worlds this game hosts (single player and LAN) fight by 1.8.9's rules: no attack
    /// cooldown, no sweep, 1.8 weapon damage, effects, enchantments and critical hits
    /// (`horizon_client::legacy_combat`). Never used as a client of a server.
    pub rules: bool,
}

impl Default for Combat {
    fn default() -> Self {
        Self {
            legacy: false,
            block: true,
            hold: true,
            swing: true,
            paced: false,
            particles: true,
            indicator: false,
            sounds: false,
            rules: false,
        }
    }
}

/// Where a hand and what it holds are drawn in first person, off vanilla's place. Lengths are
/// hundredths of a block, turns degrees; the left side mirrors the right one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HandPlace {
    /// Outward, up, and away.
    pub at: [i8; 3],
    /// Up and down, left and right, and about its own axis.
    pub turn: [i16; 3],
    /// In percent.
    pub size: u8,
}
impl Default for HandPlace {
    fn default() -> Self {
        Self {
            at: [0; 3],
            turn: [0; 3],
            size: 100,
        }
    }
}
impl HandPlace {
    /// Translation, rotation in degrees and scale on the `left` or right; `None` for vanilla's.
    pub fn pose(&self, left: bool) -> Option<[f32; 7]> {
        if *self == Self::default() {
            return None;
        }
        let side = if left { -1.0 } else { 1.0 };
        let [x, y, z] = self.at.map(|v| f32::from(v) / 100.0);
        let [pitch, yaw, roll] = self.turn.map(f32::from);
        let size = f32::from(self.size) / 100.0;
        Some([x * side, y, -z, pitch, yaw * side, roll * side, size])
    }
    fn set(&mut self, key: &str, value: &str) -> bool {
        match key {
            "X" => self.at[0] = signed(value, 100, self.at[0]),
            "Y" => self.at[1] = signed(value, 100, self.at[1]),
            "Z" => self.at[2] = signed(value, 100, self.at[2]),
            "Pitch" => self.turn[0] = signed(value, 180, self.turn[0]),
            "Yaw" => self.turn[1] = signed(value, 180, self.turn[1]),
            "Roll" => self.turn[2] = signed(value, 180, self.turn[2]),
            "Size" => self.size = num(value, (20, 200), self.size),
            _ => return false,
        }
        true
    }
    fn write(&self, out: &mut String, name: &str) {
        use std::fmt::Write as _;
        let ([x, y, z], [pitch, yaw, roll]) = (self.at, self.turn);
        let _ = write!(
            out,
            "{name}X:{x}\n{name}Y:{y}\n{name}Z:{z}\n{name}Pitch:{pitch}\n{name}Yaw:{yaw}\n{name}Roll:{roll}\n{name}Size:{}\n",
            self.size,
        );
    }
}

/// How a swing looks in first person.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SwingStyle {
    #[default]
    Vanilla,
    /// The item turns where it is, without travelling across the screen.
    InPlace,
    /// No swing.
    Still,
}

/// The hands in first person. Only pictures: clicks, reach and what is sent stay the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HandView {
    pub main: HandPlace,
    /// The off hand's own place, while `apart`; else it mirrors the main one.
    pub off: HandPlace,
    pub apart: bool,
    pub hide_off: bool,
    /// No bare arm.
    pub hide_empty: bool,
    pub swing: SwingStyle,
    /// How fast swings look, in percent.
    pub swing_speed: u16,
    /// How far the hands lag behind the view, in percent.
    pub sway: u8,
    /// The hands don't sink when the held item changes.
    pub no_switch: bool,
    /// Food and drinks stay in place while used.
    pub no_eat: bool,
}
impl Default for HandView {
    fn default() -> Self {
        Self {
            main: HandPlace::default(),
            off: HandPlace::default(),
            apart: false,
            hide_off: false,
            hide_empty: false,
            swing: SwingStyle::Vanilla,
            swing_speed: 100,
            sway: 100,
            no_switch: false,
            no_eat: false,
        }
    }
}
impl HandView {
    /// The place of the main or `off` hand, on the `left` or right.
    pub fn pose(&self, off: bool, left: bool) -> Option<[f32; 7]> {
        let place = if off && self.apart {
            &self.off
        } else {
            &self.main
        };
        place.pose(left)
    }
    fn set(&mut self, key: &str, value: &str) -> bool {
        match key {
            "handApart" => self.apart = flag(value, self.apart),
            "handHideOff" => self.hide_off = flag(value, self.hide_off),
            "handHideEmpty" => self.hide_empty = flag(value, self.hide_empty),
            "handSwing" => {
                self.swing = match value {
                    "vanilla" => SwingStyle::Vanilla,
                    "place" => SwingStyle::InPlace,
                    "still" => SwingStyle::Still,
                    _ => self.swing,
                }
            }
            "handSwingSpeed" => {
                let read = value.parse::<u16>().ok();
                self.swing_speed = read.map_or(self.swing_speed, |v| v.clamp(25, 300));
            }
            "handSway" => self.sway = num(value, (0, 200), self.sway),
            "handNoSwitch" => self.no_switch = flag(value, self.no_switch),
            "handNoEat" => self.no_eat = flag(value, self.no_eat),
            _ => {
                return if let Some(key) = key.strip_prefix("offHand") {
                    self.off.set(key, value)
                } else if let Some(key) = key.strip_prefix("hand") {
                    self.main.set(key, value)
                } else {
                    false
                };
            }
        }
        true
    }
    fn write(&self, out: &mut String) {
        use std::fmt::Write as _;
        self.main.write(out, "hand");
        self.off.write(out, "offHand");
        let swing = match self.swing {
            SwingStyle::Vanilla => "vanilla",
            SwingStyle::InPlace => "place",
            SwingStyle::Still => "still",
        };
        let _ = write!(
            out,
            "handApart:{}\nhandHideOff:{}\nhandHideEmpty:{}\nhandSwing:{swing}\nhandSwingSpeed:{}\nhandSway:{}\nhandNoSwitch:{}\nhandNoEat:{}\n",
            self.apart,
            self.hide_off,
            self.hide_empty,
            self.swing_speed,
            self.sway,
            self.no_switch,
            self.no_eat,
        );
    }
}

/// What motion blur is made of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlurKind {
    /// Both of the others.
    Smooth,
    /// Along the way the camera went.
    Camera,
    /// The frames before.
    Trail,
}
impl BlurKind {
    const ALL: [(Self, &str); 3] = [
        (Self::Smooth, "smooth"),
        (Self::Camera, "camera"),
        (Self::Trail, "trail"),
    ];
}

/// The world's picture (`horizon_hooks::look::Picture`), in percent, and what vanilla lays over it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PictureOptions {
    /// How strong motion blur is, and what it is made of.
    pub blur: u8,
    pub blur_kind: BlurKind,
    pub blur_hand: bool,
    /// Samples at most.
    pub blur_samples: u8,
    pub sharpness: u8,
    pub saturation: u8,
    pub contrast: u8,
    /// -100 cold, 100 warm.
    pub warmth: i8,
    /// How far the view tilts when hurt, of what the accessibility option says.
    pub hurt_tilt: u8,
    /// No dark edges around the screen.
    pub no_vignette: bool,
}
impl Default for PictureOptions {
    fn default() -> Self {
        Self {
            blur: 0,
            blur_kind: BlurKind::Smooth,
            blur_hand: false,
            blur_samples: 24,
            sharpness: 0,
            saturation: 100,
            contrast: 100,
            warmth: 0,
            hurt_tilt: 100,
            no_vignette: false,
        }
    }
}

/// The items drawn at another size in the hand, in first person: each one's id and percent.
/// Written `minecraft:shield=50,minecraft:torch=70` in the file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ItemSizes(pub Vec<(String, u8)>);
/// The sizes an item can have, in percent.
pub const ITEM_SIZES: (u8, u8) = (10, 200);
impl ItemSizes {
    fn parse(value: &str) -> Self {
        let one = |part: &str| {
            let (id, size) = part.trim().split_once('=')?;
            let fits = |c: char| c.is_ascii_alphanumeric() || "_-./:".contains(c);
            let size = size.parse::<u8>().ok()?.clamp(ITEM_SIZES.0, ITEM_SIZES.1);
            (!id.is_empty() && id.chars().all(fits)).then(|| (id.to_owned(), size))
        };
        Self(value.split(',').filter_map(one).take(256).collect())
    }
    /// The scale of an item, 1 for one that isn't listed.
    pub fn scale(&self, id: &str) -> f32 {
        self.0
            .iter()
            .find(|(item, _)| item == id)
            .map_or(1.0, |(_, size)| f32::from(*size) / 100.0)
    }
}
impl std::fmt::Display for ItemSizes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        for (i, (id, size)) in self.0.iter().enumerate() {
            write!(f, "{}{id}={size}", if i == 0 { "" } else { "," })?;
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pvp {
    pub item_sizes: ItemSizes,
    pub hand: HandView,
    pub picture: PictureOptions,
    pub crosshair: Crosshair,
    pub outline: Outline,
    pub hit: Hit,
    pub hitboxes: Hitboxes,
    pub hud: Hud,
    pub tweaks: Tweaks,
    pub chat: ChatOptions,
    /// Where each HUD widget sits and its size.
    pub layout: pvp_hud::Layout,
    /// The key that opens the HUD editor from the game (unbound at first).
    pub editor_key: String,
    pub combat: Combat,
}
/// The HUD editor key's name for the controls (`Extras::set_key`).
pub const HUD_EDITOR_KEY: &str = "horizon.hud_editor";
impl Default for Pvp {
    fn default() -> Self {
        Self {
            item_sizes: ItemSizes::default(),
            hand: HandView::default(),
            picture: PictureOptions::default(),
            crosshair: Crosshair::default(),
            outline: Outline::default(),
            hit: Hit::default(),
            hitboxes: Hitboxes::default(),
            hud: Hud::default(),
            tweaks: Tweaks::default(),
            chat: ChatOptions::default(),
            layout: pvp_hud::Layout::default(),
            editor_key: "key.keyboard.unknown".into(),
            combat: Combat::default(),
        }
    }
}
/// A value as the file has it, `off` without one.
fn off_or(value: Option<impl std::fmt::Display>) -> String {
    value.map_or_else(|| "off".to_owned(), |v| v.to_string())
}
/// A number from `-most` to `most`.
fn signed<T: TryFrom<i32>>(value: &str, most: i32, d: T) -> T {
    let read = value.parse::<i32>().ok().map(|v| v.clamp(-most, most));
    read.and_then(|v| T::try_from(v).ok()).unwrap_or(d)
}
fn flag(value: &str, d: bool) -> bool {
    match value {
        "true" => true,
        "false" => false,
        _ => d,
    }
}
fn num(value: &str, (lo, hi): (u8, u8), d: u8) -> u8 {
    value.parse::<u8>().map_or(d, |v| v.clamp(lo, hi))
}
impl Pvp {
    /// One `key:value` line of `horizon-extras.txt`; false when the key isn't a PvP one.
    pub fn parse_line(&mut self, key: &str, value: &str) -> bool {
        let c = &mut self.crosshair;
        let (o, h, u) = (&mut self.outline, &mut self.hit, &mut self.hud);
        let (t, b) = (&mut self.tweaks, &mut self.hitboxes);
        match key {
            "crosshair" => c.custom = flag(value, c.custom),
            "outline" => o.custom = flag(value, o.custom),
            "hit" => h.custom = flag(value, h.custom),
            "crosshairShape" => c.shape = Shape::parse(value).unwrap_or(c.shape),
            "crosshairSize" => c.size = num(value, SIZES, c.size),
            "crosshairGap" => c.gap = num(value, GAPS, c.gap),
            "crosshairThickness" => c.thickness = num(value, THICKNESSES, c.thickness),
            "crosshairColour" => c.colour = Colour::parse(value).unwrap_or(c.colour),
            "crosshairOutline" => c.outline = flag(value, c.outline),
            "crosshairDot" => c.dot = flag(value, c.dot),
            "crosshairPack" => c.pack = flag(value, c.pack),
            "crosshairPackSize" => c.pack_size = num(value, (5, 63), c.pack_size),
            "crosshairInvert" => c.invert = flag(value, c.invert),
            "crosshairThirdPerson" => c.third_person = flag(value, c.third_person),
            "crosshairPassive" => {
                c.passive = match value {
                    "off" => None,
                    v => Colour::parse(v).or(c.passive),
                }
            }
            "crosshairHover" => {
                c.hover = match value {
                    "off" => None,
                    v => Colour::parse(v).or(c.hover),
                }
            }
            "outlineLines" => o.lines = flag(value, o.lines),
            "outlineColour" => o.colour = Colour::parse(value).unwrap_or(o.colour),
            "outlineOpacity" => o.opacity = num(value, OPACITIES, o.opacity),
            "outlineThickness" => o.thickness = num(value, OUTLINE_THICKNESSES, o.thickness),
            "outlineFill" => {
                o.fill = match value {
                    "off" => None,
                    v => Colour::parse(v).or(o.fill),
                }
            }
            "hitColour" => h.colour = Colour::parse(value).unwrap_or(h.colour),
            "hitArmour" => h.armour = flag(value, h.armour),
            "hitOpacity" => h.opacity = num(value, HIT_OPACITIES, h.opacity),
            "hitboxEyeLine" => b.eye_line = flag(value, b.eye_line),
            "hitboxLookLine" => b.look_line = flag(value, b.look_line),
            "hitboxThickness" => b.thickness = num(value, HITBOX_THICKNESSES, b.thickness),
            "hitboxColour" => {
                b.colour = Colour::parse(value)
                    .filter(|c| *c != Colour::Inverted)
                    .unwrap_or(b.colour)
            }
            "hudArmour" => u.armour = flag(value, u.armour),
            "hudArmourCorner" => u.armour_corner = Corner::parse(value, u.armour_corner),
            "hudArmourPercent" => u.armour_percent = flag(value, u.armour_percent),
            "hudArmourGap" => u.armour_gap = num(value, ARMOUR_GAPS, u.armour_gap),
            "hudEffects" => u.effects = flag(value, u.effects),
            "hudEffectsCorner" => u.effects_corner = Corner::parse(value, u.effects_corner),
            "hudHeld" => u.held = flag(value, u.held),
            "hudHeldCorner" => u.held_corner = Corner::parse(value, u.held_corner),
            "hudBackground" => u.background = flag(value, u.background),
            "hudOpacity" => u.opacity = num(value, HUD_OPACITIES, u.opacity),
            "hudTextColour" => {
                u.text = Colour::parse(value)
                    .filter(|c| *c != Colour::Inverted)
                    .unwrap_or(u.text)
            }
            "hudShadow" => u.shadow = flag(value, u.shadow),
            "hudPlace" => self.layout.parse(value),
            "hudEditorKey" if value.starts_with("key.") => self.editor_key = value.to_owned(),
            "hudPing" => u.ping = flag(value, u.ping),
            "hudPingCorner" => u.ping_corner = Corner::parse(value, u.ping_corner),
            "hudCoords" => u.coords = flag(value, u.coords),
            "hudCoordsCorner" => u.coords_corner = Corner::parse(value, u.coords_corner),
            "hudServer" => u.server = flag(value, u.server),
            "hudServerCorner" => u.server_corner = Corner::parse(value, u.server_corner),
            "hudCombo" => u.combo = flag(value, u.combo),
            "hudComboCorner" => u.combo_corner = Corner::parse(value, u.combo_corner),
            "hudFps" => u.fps = flag(value, u.fps),
            "hudFpsCorner" => u.fps_corner = Corner::parse(value, u.fps_corner),
            "hudCps" => u.cps = flag(value, u.cps),
            "hudCpsCorner" => u.cps_corner = Corner::parse(value, u.cps_corner),
            "hudKeys" => u.keys = flag(value, u.keys),
            "hudKeysCorner" => u.keys_corner = Corner::parse(value, u.keys_corner),
            "hudClock" => u.clock = flag(value, u.clock),
            "hudClockCorner" => u.clock_corner = Corner::parse(value, u.clock_corner),
            "hudReach" => u.reach = flag(value, u.reach),
            "hudReachCorner" => u.reach_corner = Corner::parse(value, u.reach_corner),
            "hudSpeed" => u.speed = flag(value, u.speed),
            "hudSpeedCorner" => u.speed_corner = Corner::parse(value, u.speed_corner),
            "numericEnchants" => t.numeric_enchants = flag(value, t.numeric_enchants),
            "lowFire" => t.fire_lower = num(value, FIRE_LOWER, t.fire_lower),
            "shieldSize" => t.shield_size = num(value, SHIELD_SIZES, t.shield_size),
            "totemSize" => t.totem_size = num(value, TOTEM_SIZES, t.totem_size),
            "glintColour" => {
                t.glint = match value {
                    "off" => None,
                    v => Colour::parse(v).or(t.glint),
                }
            }
            "clearWater" => t.clear_water = flag(value, t.clear_water),
            "clearLava" => t.clear_lava = flag(value, t.clear_lava),
            "waterSight" => t.water_sight = num(value, (0, u8::MAX), t.water_sight),
            "lavaSight" => t.lava_sight = num(value, (0, u8::MAX), t.lava_sight),
            "itemsLie" => t.items_lie = flag(value, t.items_lie),
            "sneakSnap" => t.sneak_snap = flag(value, t.sneak_snap),
            "hotbarScroll" => t.hotbar_scroll = flag(value, t.hotbar_scroll),
            "legacyCrouchPose" => t.legacy_crouch_pose = flag(value, t.legacy_crouch_pose),
            "chatTimestamps" => self.chat.timestamps = flag(value, self.chat.timestamps),
            "chatCompact" => self.chat.compact = flag(value, self.chat.compact),
            "chatCopy" => self.chat.copy = flag(value, self.chat.copy),
            "chatSearch" => self.chat.search = flag(value, self.chat.search),
            "chatHistory" => {
                self.chat.history = value
                    .parse::<u32>()
                    .map_or(self.chat.history, |v| v.clamp(100, 16_384));
            }
            "chatClearOnJoin" => {
                self.chat.clear_on_join = flag(value, self.chat.clear_on_join);
            }
            "combatFeel" => match value {
                "legacy" => self.combat.legacy = true,
                "modern" => self.combat.legacy = false,
                _ => {}
            },
            key if self.hand.set(key, value) => {}
            "motionBlur" => self.picture.blur = num(value, (0, 90), self.picture.blur),
            "motionBlurKind" => {
                let kind = BlurKind::ALL.iter().find(|(_, name)| *name == value);
                self.picture.blur_kind = kind.map_or(self.picture.blur_kind, |(kind, _)| *kind);
            }
            "motionBlurHand" => self.picture.blur_hand = flag(value, self.picture.blur_hand),
            "motionBlurSamples" => {
                self.picture.blur_samples = num(value, (8, 64), self.picture.blur_samples);
            }
            "sharpness" => self.picture.sharpness = num(value, (0, 100), self.picture.sharpness),
            "saturation" => self.picture.saturation = num(value, (0, 200), self.picture.saturation),
            "contrast" => self.picture.contrast = num(value, (80, 130), self.picture.contrast),
            "warmth" => self.picture.warmth = signed(value, 100, self.picture.warmth),
            "hurtTilt" => self.picture.hurt_tilt = num(value, (0, 100), self.picture.hurt_tilt),
            "noVignette" => self.picture.no_vignette = flag(value, self.picture.no_vignette),
            "combatBlock" => self.combat.block = flag(value, self.combat.block),
            "combatHold" => self.combat.hold = flag(value, self.combat.hold),
            "combatSwing" => {
                self.combat.paced = value == "slow";
                self.combat.swing = self.combat.paced || flag(value, self.combat.swing);
            }
            "combatParticles" => self.combat.particles = flag(value, self.combat.particles),
            "itemSizes" => self.item_sizes = ItemSizes::parse(value),
            "combatIndicator" => self.combat.indicator = flag(value, self.combat.indicator),
            "combatSounds" => self.combat.sounds = flag(value, self.combat.sounds),
            "combatRules" => self.combat.rules = flag(value, self.combat.rules),
            "viewTime" => {
                t.time = match value {
                    "off" => None,
                    v => ViewTime::parse(v).or(t.time),
                }
            }
            "viewWeather" => {
                t.weather = match value {
                    "off" => None,
                    v => ViewWeather::parse(v).or(t.weather),
                }
            }
            _ => return false,
        }
        true
    }
    /// The crosshair, the outline and the hit colour each had a switch. Where the file (`text`)
    /// has it off, what was set under it did nothing, so it stays vanilla's.
    pub fn switched_off(&mut self, text: &str) {
        let off = |key: &str| {
            let lines = text.lines().filter_map(|l| l.split_once(':'));
            // The last value counts, as for every other line.
            !lines
                .filter(|(k, _)| k.trim() == key)
                .fold(true, |on, (_, v)| flag(v.trim(), on))
        };
        if off("crosshair") {
            self.crosshair.custom = false;
        }
        if off("outline") {
            self.outline.custom = false;
        }
        if off("hit") {
            self.hit.custom = false;
        }
    }
    /// The PvP lines of `horizon-extras.txt`.
    pub fn serialize(&self, out: &mut String) {
        use std::fmt::Write;
        let c = &self.crosshair;
        let _ = write!(
            out,
            "crosshair:{}\ncrosshairShape:{}\ncrosshairSize:{}\ncrosshairGap:{}\ncrosshairThickness:{}\ncrosshairColour:{}\ncrosshairOutline:{}\ncrosshairDot:{}\ncrosshairHover:{}\ncrosshairPassive:{}\ncrosshairPack:{}\ncrosshairPackSize:{}\ncrosshairInvert:{}\ncrosshairThirdPerson:{}\n",
            c.custom,
            c.shape.name(),
            c.size,
            c.gap,
            c.thickness,
            c.colour,
            c.outline,
            c.dot,
            off_or(c.hover),
            off_or(c.passive),
            c.pack,
            c.pack_size,
            c.invert,
            c.third_person,
        );
        let (o, h) = (&self.outline, &self.hit);
        let _ = write!(
            out,
            "outline:{}\noutlineLines:{}\noutlineColour:{}\noutlineOpacity:{}\noutlineThickness:{}\noutlineFill:{}\nhit:{}\nhitColour:{}\nhitOpacity:{}\nhitArmour:{}\n",
            o.custom,
            o.lines,
            o.colour,
            o.opacity,
            o.thickness,
            off_or(o.fill),
            h.custom,
            h.colour,
            h.opacity,
            h.armour,
        );
        let b = &self.hitboxes;
        let _ = write!(
            out,
            "hitboxEyeLine:{}\nhitboxLookLine:{}\nhitboxThickness:{}\nhitboxColour:{}\n",
            b.eye_line,
            b.look_line,
            b.thickness,
            b.colour.name(),
        );
        let u = &self.hud;
        let _ = write!(
            out,
            "hudArmour:{}\nhudArmourCorner:{}\nhudArmourPercent:{}\nhudArmourGap:{}\nhudEffects:{}\nhudEffectsCorner:{}\nhudHeld:{}\nhudHeldCorner:{}\nhudBackground:{}\n",
            u.armour,
            u.armour_corner.name(),
            u.armour_percent,
            u.armour_gap,
            u.effects,
            u.effects_corner.name(),
            u.held,
            u.held_corner.name(),
            u.background,
        );
        let _ = write!(
            out,
            "hudPing:{}\nhudPingCorner:{}\nhudCoords:{}\nhudCoordsCorner:{}\nhudServer:{}\nhudServerCorner:{}\nhudCombo:{}\nhudComboCorner:{}\n",
            u.ping,
            u.ping_corner.name(),
            u.coords,
            u.coords_corner.name(),
            u.server,
            u.server_corner.name(),
            u.combo,
            u.combo_corner.name(),
        );
        let _ = write!(
            out,
            "hudFps:{}\nhudFpsCorner:{}\nhudCps:{}\nhudCpsCorner:{}\nhudKeys:{}\nhudKeysCorner:{}\n",
            u.fps,
            u.fps_corner.name(),
            u.cps,
            u.cps_corner.name(),
            u.keys,
            u.keys_corner.name(),
        );
        let _ = write!(
            out,
            "hudClock:{}\nhudClockCorner:{}\nhudReach:{}\nhudReachCorner:{}\nhudSpeed:{}\nhudSpeedCorner:{}\n",
            u.clock,
            u.clock_corner.name(),
            u.reach,
            u.reach_corner.name(),
            u.speed,
            u.speed_corner.name(),
        );
        let _ = write!(
            out,
            "hudOpacity:{}\nhudTextColour:{}\nhudShadow:{}\n",
            u.opacity, u.text, u.shadow,
        );
        self.layout.serialize(out);
        let _ = writeln!(out, "hudEditorKey:{}", self.editor_key);
        let t = &self.tweaks;
        let _ = write!(
            out,
            "numericEnchants:{}\nlowFire:{}\nshieldSize:{}\ntotemSize:{}\nglintColour:{}\nclearWater:{}\nclearLava:{}\nwaterSight:{}\nlavaSight:{}\nitemsLie:{}\nsneakSnap:{}\nhotbarScroll:{}\nlegacyCrouchPose:{}\n",
            t.numeric_enchants,
            t.fire_lower,
            t.shield_size,
            t.totem_size,
            t.glint.map_or(Cow::Borrowed("off"), Colour::name),
            t.clear_water,
            t.clear_lava,
            t.water_sight,
            t.lava_sight,
            t.items_lie,
            t.sneak_snap,
            t.hotbar_scroll,
            t.legacy_crouch_pose,
        );
        let _ = write!(
            out,
            "viewTime:{}\nviewWeather:{}\n",
            off_or(t.time),
            t.weather.map_or("off", ViewWeather::name),
        );
        let c = &self.chat;
        let _ = write!(
            out,
            "chatTimestamps:{}\nchatCompact:{}\nchatCopy:{}\nchatSearch:{}\nchatHistory:{}\nchatClearOnJoin:{}\n",
            c.timestamps, c.compact, c.copy, c.search, c.history, c.clear_on_join,
        );
        self.hand.write(out);
        let p = &self.picture;
        let kind = BlurKind::ALL.iter().find(|(kind, _)| *kind == p.blur_kind);
        let _ = write!(
            out,
            "motionBlurKind:{}\nmotionBlurHand:{}\nmotionBlurSamples:{}\n",
            kind.map_or("smooth", |(_, name)| name),
            p.blur_hand,
            p.blur_samples,
        );
        let _ = write!(
            out,
            "motionBlur:{}\nsharpness:{}\nsaturation:{}\ncontrast:{}\nwarmth:{}\nhurtTilt:{}\nnoVignette:{}\n",
            p.blur, p.sharpness, p.saturation, p.contrast, p.warmth, p.hurt_tilt, p.no_vignette,
        );
        let c = &self.combat;
        let feel = if c.legacy { "legacy" } else { "modern" };
        let _ = write!(
            out,
            "combatFeel:{feel}\ncombatBlock:{}\ncombatHold:{}\ncombatSwing:{}\ncombatParticles:{}\nitemSizes:{}\ncombatIndicator:{}\ncombatSounds:{}\ncombatRules:{}\n",
            c.block,
            c.hold,
            if c.paced {
                "slow"
            } else if c.swing {
                "true"
            } else {
                "false"
            },
            c.particles,
            self.item_sizes,
            c.indicator,
            c.sounds,
            c.rules
        );
    }
}

/// The official mods the PvP preset turns on when they are installed: the FPS counter and the
/// keystrokes with clicks per second.
pub const PRESET_MODS: [&str; 2] = ["fps_overlay", "keystrokes"];
/// Fire overlay's place under the PvP preset (percent of its height down).
const PRESET_FIRE_LOWER: u8 = 40;
/// The PvP preset: the armour and effects widgets, vanilla's toggle sprint, lower fire, and the
/// FPS and keystrokes mods when installed. It only turns things on; each keeps its own settings,
/// so it can be undone option by option.
pub fn apply_preset(s: &mut crate::settings::Settings) {
    let p = &mut s.extras.pvp;
    p.crosshair.custom = true;
    p.hud.armour = true;
    p.hud.effects = true;
    if p.tweaks.fire_lower == 0 {
        p.tweaks.fire_lower = PRESET_FIRE_LOWER;
    }
    s.toggle_sprint = true;
    for id in PRESET_MODS {
        s.mods.turn_on(id);
    }
}

/// The options of the PvP & HUD page: each one's id (its language keys are `horizon.pvp.<id>`
/// and `horizon.pvp.<id>.tooltip`), English caption and description (en_us.json has the same
/// text; a test keeps them equal).
macro_rules! opts {
    ($($name:ident, $id:literal, $caption:literal, $description:literal;)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Opt { $($name),* }
        impl Opt {
            pub const ALL: &'static [Opt] = &[$(Opt::$name),*];
            pub fn caption_key(self) -> &'static str {
                match self { $(Opt::$name => concat!("horizon.pvp", ".", $id)),* }
            }
            pub fn description_key(self) -> &'static str {
                match self { $(Opt::$name => concat!("horizon.pvp", ".", $id, ".tooltip")),* }
            }
            pub fn caption(self) -> &'static str {
                match self { $(Opt::$name => $caption),* }
            }
            pub fn description(self) -> &'static str {
                match self { $(Opt::$name => $description),* }
            }
        }
    };
}
opts! {
    Crosshair, "crosshair", "Custom crosshair",
        "Draws your own crosshair instead of vanilla's. Its first settings look like vanilla's.";
    CrosshairShape, "crosshair_shape", "Shape", "A cross, a T, an X, a circle, a square or only a dot.";
    CrosshairSize, "crosshair_size", "Size", "The length of each arm, in GUI pixels.";
    CrosshairGap, "crosshair_gap", "Gap", "The empty space in the middle.";
    CrosshairThickness, "crosshair_thickness", "Thickness", "How wide each line is.";
    CrosshairColour, "crosshair_colour", "Colour",
        "Inverted shows the colour under it inverted, as vanilla's crosshair does.";
    CrosshairOutline, "crosshair_outline", "Outline", "A thin black edge, so it shows on any background.";
    CrosshairDot, "crosshair_dot", "Centre dot", "A dot in the middle of the crosshair.";
    CrosshairHover, "crosshair_hover", "Colour on entities",
        "Another colour while the crosshair is over a mob or a player you could hit, as vanilla's attack indicator knows it.";
    Outline, "outline", "Custom block outline",
        "Changes the outline around the block you look at.";
    OutlineColour, "outline_colour", "Colour", "The outline's colour. Black at 40% is vanilla's.";
    OutlineOpacity, "outline_opacity", "Opacity", "How solid the outline is.";
    OutlineThickness, "outline_thickness", "Thickness", "The outline's width, in times vanilla's.";
    OutlineFill, "outline_fill", "Fill", "Tints the faces of the block you look at, lightly.";
    Hit, "hit", "Custom hit colour",
        "Changes the colour mobs and players flash when they are hurt. Red at 30% is vanilla's.";
    HitColour, "hit_colour", "Colour", "The colour hurt mobs and players flash. Red at 30% is vanilla's.";
    HitOpacity, "hit_opacity", "Opacity", "How much of the colour covers them.";
    HitboxEyeLine, "hitbox_eye_line", "Eye height line",
        "The red line at the eye height of mobs and players, in the hitboxes F3+B shows.";
    HitboxLookLine, "hitbox_look_line", "Look direction line",
        "The blue line along where an entity looks, in the hitboxes F3+B shows.";
    HitboxThickness, "hitbox_thickness", "Line thickness",
        "The width of the hitboxes' lines, in pixels. 2.5 is vanilla's and the widest, so a box never looks bigger than vanilla's.";
    HitboxColour, "hitbox_colour", "Hitbox colour",
        "The box's colour. White is vanilla's. The other lines keep theirs.";
    HudArmour, "hud_armour", "Armour",
        "The armour you wear, head first, with how many uses each piece has left.";
    HudArmourCorner, "hud_armour_corner", "Armour corner", "Where the armour shows.";
    HudArmourPercent, "hud_armour_percent", "Durability in %",
        "Uses left as a percent of the piece's maximum instead of a number.";
    HudArmourGap, "hud_armour_gap", "Gap between pieces",
        "The space between one armour piece and the next, in GUI pixels.";
    HudEffects, "hud_effects", "Effects",
        "Your effects with their names, levels and time left, in place of the icons at the top right.";
    HudEffectsCorner, "hud_effects_corner", "Effects corner", "Where the effects show.";
    HudHeld, "hud_held", "Held item count",
        "How many of the item in your hand your inventory holds; arrows with a bow or crossbow.";
    HudHeldCorner, "hud_held_corner", "Held count corner", "Where the count shows.";
    HudPing, "hud_ping", "Ping", "The latency the server reports for you, in milliseconds. Multiplayer only.";
    HudPingCorner, "hud_ping_corner", "Ping corner", "Where the ping shows.";
    HudCoords, "hud_coords", "Coordinates",
        "Your block position and the direction you face, as F3 shows them. Hidden when the world or server reduces F3.";
    HudCoordsCorner, "hud_coords_corner", "Coordinates corner", "Where the coordinates show.";
    HudServer, "hud_server", "Server address", "The address of the server you play on. Multiplayer only.";
    HudServerCorner, "hud_server_corner", "Server corner", "Where the address shows.";
    HudCombo, "hud_combo", "Combo counter",
        "Hits in a row the server confirmed, until you are hurt or 3 seconds pass without one.";
    HudComboCorner, "hud_combo_corner", "Combo corner", "Where the combo shows.";
    HudFps, "hud_fps", "FPS", "Frames drawn in the last second.";
    HudFpsCorner, "hud_fps_corner", "FPS corner", "Where the FPS shows.";
    HudCps, "hud_cps", "Clicks per second", "Your left and right clicks in the last second.";
    HudCpsCorner, "hud_cps_corner", "CPS corner", "Where the clicks per second show.";
    HudKeys, "hud_keys", "Keystrokes",
        "Your movement keys, mouse buttons and jump, lit while you hold them, with clicks per second.";
    HudKeysCorner, "hud_keys_corner", "Keystrokes corner", "Where the keystrokes show.";
    HudClock, "hud_clock", "Clock", "Your computer's time.";
    HudClockCorner, "hud_clock_corner", "Clock corner", "Where the clock shows.";
    HudReach, "hud_reach", "Reach",
        "How far from your eyes your last hit landed, for 3 seconds. It only measures: your reach stays vanilla's.";
    HudReachCorner, "hud_reach_corner", "Reach corner", "Where the reach shows.";
    HudSpeed, "hud_speed", "Speed", "How fast you move across the ground, in blocks per second.";
    HudSpeedCorner, "hud_speed_corner", "Speed corner", "Where the speed shows.";
    HudBackground, "hud_background", "Widget backgrounds", "A dark box behind each widget.";
    HudOpacity, "hud_opacity", "Background opacity", "How dark the boxes behind the widgets are.";
    HudTextColour, "hud_text_colour", "Text colour",
        "The widgets' text colour. Durability keeps its green to red.";
    HudShadow, "hud_shadow", "Text shadow", "A shadow under the widgets' text, as vanilla's HUD text has.";
    HudEditorKey, "hud_editor_key", "HUD editor key",
        "Opens the HUD editor from the game. Click, then press a key; Escape unbinds it.";
    NumericEnchants, "numeric_enchants", "Enchantment levels as numbers",
        "Tooltips and the enchanting table show Sharpness 5 instead of Sharpness V.";
    FireLower, "fire_lower", "Lower fire",
        "Moves the flames you see while burning down, so they cover less of the screen.";
    ShieldSize, "shield_size", "Shield size", "The size of the shield in your hand, in first person.";
    TotemSize, "totem_size", "Totem animation size",
        "The size of the totem that fills the screen when it saves you.";
    GlintColour, "glint_colour", "Enchantment glint colour",
        "The colour of the shimmer on enchanted items and armour. Off is vanilla's purple.";
    ClearWater, "clear_water", "Clear water",
        "Under water, see as far as vanilla lets you after 30 seconds there, from the start.";
    ClearLava, "clear_lava", "Clear lava",
        "In lava, see as far as vanilla's Fire Resistance lets you, without the effect.";
    SneakSnap, "sneak_snap", "Snap camera on sneak",
        "Sneaking moves your view down at once instead of easing, as in 1.8.9.";
    LegacyCrouchPose, "legacy_crouch_pose", "1.8 crouch pose",
        "In third person, a crouching model bends as in 1.8.9: the legs rise and the head drops only a little, instead of the body sinking.";
    ViewTime, "view_time", "Time of day",
        "The time of day you see: the sky and its light only. The world's time goes on and nothing is sent to the server.";
    ViewWeather, "view_weather", "Weather",
        "The weather you see: rain, its light and fog only. The world's weather goes on and nothing is sent to the server.";
    ChatTimestamps, "chat_timestamps", "Timestamps", "The time each message came in, before it.";
    ChatCompact, "chat_compact", "Compact chat",
        "A message repeated in a row shows once, with how many times it came: (x3).";
    ChatCopy, "chat_copy", "Copy on click",
        "Clicking a message in the open chat copies its text, unless the click does something else.";
    ChatSearch, "chat_search", "Chat search",
        "Ctrl+F in the open chat: what you type shows only the messages holding it. Enter or Ctrl+F again stops.";
    CombatFeel, "combat_feel", "Combat feel",
        "Legacy draws fights as 1.8.9 did: the item in your hand, its swing, eating, the bow and a sword held up while you hold use, without the dip after each hit or the attack indicator. Only the look: what you send a server stays the same.";
    CombatIndicator, "combat_indicator", "Attack indicator in Legacy",
        "Keeps the attack indicator under Legacy, which 1.8.9 didn't have.";
    CombatSounds, "combat_sounds", "1.8 hit sounds",
        "Under Legacy, leaves out the attack sounds 1.9 added (strong, weak, sweep, critical...). Hurt sounds stay.";
    CombatRules, "combat_rules", "1.8 combat in worlds you host",
        "Single player and the worlds you open to LAN fight by 1.8.9's rules: no attack cooldown or sweep, 1.8 weapon damage, Strength, Sharpness and critical hits. Servers you join keep their own rules.";
}
/// A page of PvP & HUD's page list: its name, and its groups' names (language keys) and options.
pub struct OptPage {
    pub name: &'static str,
    pub groups: Vec<(&'static str, Vec<Opt>)>,
}
/// PvP & HUD's pages. An option comes right after its switch ([`Opt::parent`]) and its siblings.
pub fn pages() -> Vec<OptPage> {
    use Opt::*;
    let page = |name, groups| OptPage { name, groups };
    vec![
        page(
            "horizon.pvp.header.hud",
            vec![
                (
                    "horizon.pvp.hud_armour",
                    vec![HudArmour, HudArmourPercent, HudArmourGap, HudArmourCorner],
                ),
                (
                    "horizon.pvp.group.effects",
                    vec![HudEffects, HudEffectsCorner, HudHeld, HudHeldCorner],
                ),
                (
                    "horizon.pvp.group.fight",
                    vec![
                        HudKeys,
                        HudKeysCorner,
                        HudCps,
                        HudCpsCorner,
                        HudCombo,
                        HudComboCorner,
                        HudReach,
                        HudReachCorner,
                    ],
                ),
                (
                    "horizon.pvp.group.info",
                    vec![
                        HudFps,
                        HudFpsCorner,
                        HudPing,
                        HudPingCorner,
                        HudCoords,
                        HudCoordsCorner,
                        HudSpeed,
                        HudSpeedCorner,
                        HudClock,
                        HudClockCorner,
                        HudServer,
                        HudServerCorner,
                    ],
                ),
                (
                    "horizon.pvp.group.style",
                    vec![HudTextColour, HudShadow, HudBackground, HudOpacity],
                ),
                ("horizon.pvp.editor", vec![HudEditorKey]),
            ],
        ),
        page(
            "horizon.pvp.header.crosshair",
            vec![(
                "horizon.pvp.header.crosshair",
                vec![
                    Crosshair,
                    CrosshairShape,
                    CrosshairSize,
                    CrosshairGap,
                    CrosshairThickness,
                    CrosshairColour,
                    CrosshairHover,
                    CrosshairOutline,
                    CrosshairDot,
                ],
            )],
        ),
        page(
            "horizon.pvp.page.targets",
            vec![
                (
                    "horizon.pvp.header.outline",
                    vec![
                        Outline,
                        OutlineColour,
                        OutlineOpacity,
                        OutlineThickness,
                        OutlineFill,
                    ],
                ),
                ("horizon.pvp.header.hit", vec![Hit, HitColour, HitOpacity]),
                (
                    "horizon.pvp.header.hitboxes",
                    vec![HitboxColour, HitboxThickness, HitboxEyeLine, HitboxLookLine],
                ),
            ],
        ),
        page(
            "horizon.pvp.header.visual",
            vec![
                (
                    "horizon.pvp.header.visual",
                    vec![
                        FireLower,
                        ShieldSize,
                        TotemSize,
                        SneakSnap,
                        LegacyCrouchPose,
                    ],
                ),
                (
                    "horizon.pvp.header.items",
                    vec![GlintColour, NumericEnchants],
                ),
                (
                    "horizon.pvp.header.view",
                    vec![ViewTime, ViewWeather, ClearWater, ClearLava],
                ),
            ],
        ),
        page(
            "horizon.pvp.header.chat",
            vec![(
                "horizon.pvp.header.chat",
                vec![ChatTimestamps, ChatCompact, ChatCopy, ChatSearch],
            )],
        ),
        page(
            "horizon.pvp.header.combat",
            vec![(
                "horizon.pvp.header.combat",
                vec![CombatFeel, CombatIndicator, CombatSounds, CombatRules],
            )],
        ),
    ]
}
/// A number option's slider: its lowest and highest value, what one of its stops adds, and what
/// a click on it adds where it is a button ([`Opt::cycle`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Range {
    pub ends: (u8, u8),
    pub stop: u8,
    click: u8,
}
impl Range {
    /// How many stops the slider has past its first.
    pub fn stops(self) -> u32 {
        u32::from((self.ends.1 - self.ends.0) / self.stop)
    }
    /// Where `v` is on the slider, 0 to 1.
    pub fn position(self, v: u8) -> f32 {
        let (lo, hi) = self.ends;
        f32::from(v.clamp(lo, hi) - lo) / f32::from(hi - lo)
    }
    /// The value of the stop nearest to `position`.
    pub fn at(self, position: f32) -> u8 {
        let stop = (position.clamp(0.0, 1.0) * self.stops() as f32).round() as u8;
        self.ends.0 + stop * self.stop
    }
}
/// What a colour option can be besides a solid colour.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ColourKind {
    /// Off (`None`): vanilla's look, or none.
    pub off: bool,
    /// [`Colour::Inverted`].
    pub inverted: bool,
}
impl Opt {
    /// The switch this option belongs to.
    pub fn parent(self) -> Option<Opt> {
        use Opt::*;
        Some(match self {
            CrosshairShape | CrosshairSize | CrosshairGap | CrosshairThickness
            | CrosshairColour | CrosshairHover | CrosshairOutline | CrosshairDot => Crosshair,
            OutlineColour | OutlineOpacity | OutlineThickness | OutlineFill => Outline,
            HitColour | HitOpacity => Hit,
            HudArmourCorner | HudArmourPercent | HudArmourGap => HudArmour,
            HudEffectsCorner => HudEffects,
            HudHeldCorner => HudHeld,
            HudPingCorner => HudPing,
            HudCoordsCorner => HudCoords,
            HudServerCorner => HudServer,
            HudComboCorner => HudCombo,
            HudFpsCorner => HudFps,
            HudCpsCorner => HudCps,
            HudKeysCorner => HudKeys,
            HudClockCorner => HudClock,
            HudReachCorner => HudReach,
            HudSpeedCorner => HudSpeed,
            HudOpacity => HudBackground,
            _ => return None,
        })
    }
    pub fn switch(self, p: &Pvp) -> Option<bool> {
        let c = &p.crosshair;
        Some(match self {
            Opt::Crosshair => c.custom,
            Opt::Outline => p.outline.custom,
            Opt::Hit => p.hit.custom,
            Opt::CrosshairOutline => c.outline,
            Opt::CrosshairDot => c.dot,
            Opt::HitboxEyeLine => p.hitboxes.eye_line,
            Opt::HitboxLookLine => p.hitboxes.look_line,
            Opt::HudArmour => p.hud.armour,
            Opt::HudArmourPercent => p.hud.armour_percent,
            Opt::HudEffects => p.hud.effects,
            Opt::HudHeld => p.hud.held,
            Opt::HudBackground => p.hud.background,
            Opt::HudShadow => p.hud.shadow,
            Opt::HudPing => p.hud.ping,
            Opt::HudCoords => p.hud.coords,
            Opt::HudServer => p.hud.server,
            Opt::HudCombo => p.hud.combo,
            Opt::HudFps => p.hud.fps,
            Opt::HudCps => p.hud.cps,
            Opt::HudKeys => p.hud.keys,
            Opt::HudClock => p.hud.clock,
            Opt::HudReach => p.hud.reach,
            Opt::HudSpeed => p.hud.speed,
            Opt::NumericEnchants => p.tweaks.numeric_enchants,
            Opt::ClearWater => p.tweaks.clear_water,
            Opt::ClearLava => p.tweaks.clear_lava,
            Opt::SneakSnap => p.tweaks.sneak_snap,
            Opt::LegacyCrouchPose => p.tweaks.legacy_crouch_pose,
            Opt::ChatTimestamps => p.chat.timestamps,
            Opt::ChatCompact => p.chat.compact,
            Opt::ChatCopy => p.chat.copy,
            Opt::ChatSearch => p.chat.search,
            Opt::CombatIndicator => p.combat.indicator,
            Opt::CombatSounds => p.combat.sounds,
            Opt::CombatRules => p.combat.rules,
            _ => return None,
        })
    }
    /// The value its button shows, for the options that aren't switches.
    pub fn value(self, p: &Pvp) -> Option<String> {
        let c = &p.crosshair;
        Some(match self {
            Opt::CrosshairShape => c.shape.label(),
            Opt::CrosshairSize => c.size.to_string(),
            Opt::CrosshairGap => c.gap.to_string(),
            Opt::CrosshairThickness => c.thickness.to_string(),
            Opt::CrosshairColour => c.colour.code(),
            Opt::CrosshairHover => match c.hover {
                Some(colour) => colour.code(),
                None => crate::lang::get_or("Off", "Off"),
            },
            Opt::OutlineColour => p.outline.colour.code(),
            Opt::OutlineOpacity => format!("{}%", p.outline.opacity),
            Opt::OutlineThickness => format!("{}x", p.outline.thickness),
            Opt::OutlineFill => match p.outline.fill {
                Some(colour) => colour.code(),
                None => crate::lang::get_or("Off", "Off"),
            },
            Opt::HitColour => p.hit.colour.code(),
            Opt::HitOpacity => format!("{}%", p.hit.opacity),
            Opt::HitboxThickness => format!("{:.1}", p.hitboxes.width()),
            Opt::HitboxColour => p.hitboxes.colour.code(),
            Opt::HudArmourCorner => corner_label(p.hud.armour_corner),
            Opt::HudArmourGap => p.hud.armour_gap.to_string(),
            Opt::HudEffectsCorner => corner_label(p.hud.effects_corner),
            Opt::HudHeldCorner => corner_label(p.hud.held_corner),
            Opt::HudPingCorner => corner_label(p.hud.ping_corner),
            Opt::HudCoordsCorner => corner_label(p.hud.coords_corner),
            Opt::HudServerCorner => corner_label(p.hud.server_corner),
            Opt::HudComboCorner => corner_label(p.hud.combo_corner),
            Opt::HudFpsCorner => corner_label(p.hud.fps_corner),
            Opt::HudCpsCorner => corner_label(p.hud.cps_corner),
            Opt::HudKeysCorner => corner_label(p.hud.keys_corner),
            Opt::HudClockCorner => corner_label(p.hud.clock_corner),
            Opt::HudReachCorner => corner_label(p.hud.reach_corner),
            Opt::HudSpeedCorner => corner_label(p.hud.speed_corner),
            Opt::HudOpacity => format!("{}%", p.hud.opacity),
            Opt::HudTextColour => p.hud.text.code(),
            Opt::HudEditorKey => crate::keybinds::display_name(&p.editor_key).plain(),
            Opt::FireLower => match p.tweaks.fire_lower {
                0 => crate::lang::get_or("Off", "Off"),
                v => format!("{v}%"),
            },
            Opt::ShieldSize => format!("{}%", p.tweaks.shield_size),
            Opt::TotemSize => format!("{}%", p.tweaks.totem_size),
            Opt::GlintColour => match p.tweaks.glint {
                Some(colour) => colour.code(),
                None => crate::lang::get_or("Off", "Off"),
            },
            Opt::CombatFeel => match p.combat.legacy {
                true => crate::lang::get_or("horizon.pvp.combat_feel.legacy", "Legacy (1.8.9)"),
                false => crate::lang::get_or("horizon.pvp.combat_feel.modern", "Modern"),
            },
            Opt::ViewTime => p.tweaks.time.map_or_else(world_label, ViewTime::label),
            Opt::ViewWeather => p
                .tweaks
                .weather
                .map_or_else(world_label, ViewWeather::label),
            _ => return None,
        })
    }
    /// Its slider, for a number.
    pub fn range(self) -> Option<Range> {
        let range = |ends, stop, click| Some(Range { ends, stop, click });
        match self {
            Opt::CrosshairSize => range(SIZES, 1, 1),
            Opt::CrosshairGap => range(GAPS, 1, 1),
            Opt::CrosshairThickness => range(THICKNESSES, 1, 1),
            Opt::OutlineOpacity => range(OPACITIES, 1, 10),
            Opt::OutlineThickness => range(OUTLINE_THICKNESSES, 1, 1),
            Opt::HitOpacity => range(HIT_OPACITIES, 1, 10),
            Opt::HitboxThickness => range(HITBOX_THICKNESSES, 1, 5),
            Opt::HudArmourGap => range(ARMOUR_GAPS, 1, 1),
            Opt::HudOpacity => range(HUD_OPACITIES, 1, 10),
            Opt::FireLower => range(FIRE_LOWER, 5, 10),
            Opt::ShieldSize => range(SHIELD_SIZES, 5, 10),
            Opt::TotemSize => range(TOTEM_SIZES, 5, 25),
            _ => None,
        }
    }
    /// The number itself, for the options with a [`Opt::range`].
    pub fn number(self, p: &mut Pvp) -> Option<&mut u8> {
        Some(match self {
            Opt::CrosshairSize => &mut p.crosshair.size,
            Opt::CrosshairGap => &mut p.crosshair.gap,
            Opt::CrosshairThickness => &mut p.crosshair.thickness,
            Opt::OutlineOpacity => &mut p.outline.opacity,
            Opt::OutlineThickness => &mut p.outline.thickness,
            Opt::HitOpacity => &mut p.hit.opacity,
            Opt::HitboxThickness => &mut p.hitboxes.thickness,
            Opt::HudArmourGap => &mut p.hud.armour_gap,
            Opt::HudOpacity => &mut p.hud.opacity,
            Opt::FireLower => &mut p.tweaks.fire_lower,
            Opt::ShieldSize => &mut p.tweaks.shield_size,
            Opt::TotemSize => &mut p.tweaks.totem_size,
            _ => return None,
        })
    }
    /// What it can be, for a colour.
    pub fn colour_kind(self) -> Option<ColourKind> {
        let kind = |off, inverted| Some(ColourKind { off, inverted });
        match self {
            Opt::CrosshairColour => kind(false, true),
            Opt::CrosshairHover => kind(true, true),
            Opt::OutlineFill | Opt::GlintColour => kind(true, false),
            Opt::OutlineColour | Opt::HitColour | Opt::HitboxColour | Opt::HudTextColour => {
                kind(false, false)
            }
            _ => None,
        }
    }
    /// The colour chosen: `None` while it is off, and for an option that is no colour.
    pub fn colour(self, p: &Pvp) -> Option<Colour> {
        match self {
            Opt::CrosshairColour => Some(p.crosshair.colour),
            Opt::CrosshairHover => p.crosshair.hover,
            Opt::OutlineColour => Some(p.outline.colour),
            Opt::OutlineFill => p.outline.fill,
            Opt::HitColour => Some(p.hit.colour),
            Opt::HitboxColour => Some(p.hitboxes.colour),
            Opt::HudTextColour => Some(p.hud.text),
            Opt::GlintColour => p.tweaks.glint,
            _ => None,
        }
    }
    /// Sets a colour; what the option can't be ([`Opt::colour_kind`]) changes nothing.
    pub fn set_colour(self, p: &mut Pvp, colour: Option<Colour>) {
        let Some(kind) = self.colour_kind() else {
            return;
        };
        if colour == Some(Colour::Inverted) && !kind.inverted {
            return;
        }
        match (self, colour) {
            (Opt::CrosshairHover, _) => p.crosshair.hover = colour,
            (Opt::OutlineFill, _) => p.outline.fill = colour,
            (Opt::GlintColour, _) => p.tweaks.glint = colour,
            (Opt::CrosshairColour, Some(c)) => p.crosshair.colour = c,
            (Opt::OutlineColour, Some(c)) => p.outline.colour = c,
            (Opt::HitColour, Some(c)) => p.hit.colour = c,
            (Opt::HitboxColour, Some(c)) => p.hitboxes.colour = c,
            (Opt::HudTextColour, Some(c)) => p.hud.text = c,
            _ => {}
        }
    }
    /// The palette its picker offers, `None` for off.
    pub fn palette(self) -> Vec<Option<Colour>> {
        let Some(kind) = self.colour_kind() else {
            return Vec::new();
        };
        let off = kind.off.then_some(None);
        let first = usize::from(!kind.inverted);
        let colours = Colour::ALL[first..].iter().copied().map(Some);
        off.into_iter().chain(colours).collect()
    }
    /// A click where it is a button (the HUD editor's); `back` goes the other way. A number goes
    /// round its range and a colour round its palette.
    pub fn cycle(self, p: &mut Pvp, back: bool) {
        if let (Some(range), Some(v)) = (self.range(), self.number(p)) {
            *v = step_by(*v, range.ends, range.click, back);
            return;
        }
        if self.colour_kind().is_some() {
            let next = step(&self.palette(), self.colour(p), back);
            self.set_colour(p, next);
            return;
        }
        let c = &mut p.crosshair;
        let u = &mut p.hud;
        let (t, b) = (&mut p.tweaks, &mut p.hitboxes);
        let corner = |c: Corner| step(&Corner::ALL, c, back);
        let (o, h) = (&mut p.outline, &mut p.hit);
        match self {
            Opt::Crosshair => c.custom = !c.custom,
            Opt::Outline => o.custom = !o.custom,
            Opt::Hit => h.custom = !h.custom,
            Opt::CrosshairShape => c.shape = step(&Shape::ALL, c.shape, back),
            Opt::CrosshairOutline => c.outline = !c.outline,
            Opt::CrosshairDot => c.dot = !c.dot,
            Opt::HitboxEyeLine => b.eye_line = !b.eye_line,
            Opt::HitboxLookLine => b.look_line = !b.look_line,
            Opt::HudArmour => u.armour = !u.armour,
            Opt::HudArmourCorner => u.armour_corner = corner(u.armour_corner),
            Opt::HudArmourPercent => u.armour_percent = !u.armour_percent,
            Opt::HudEffects => u.effects = !u.effects,
            Opt::HudEffectsCorner => u.effects_corner = corner(u.effects_corner),
            Opt::HudHeld => u.held = !u.held,
            Opt::HudHeldCorner => u.held_corner = corner(u.held_corner),
            Opt::HudBackground => u.background = !u.background,
            Opt::HudShadow => u.shadow = !u.shadow,
            // Bound through the controls' key capture (`Item::key_name`).
            Opt::HudEditorKey => {}
            Opt::HudPing => u.ping = !u.ping,
            Opt::HudPingCorner => u.ping_corner = corner(u.ping_corner),
            Opt::HudCoords => u.coords = !u.coords,
            Opt::HudCoordsCorner => u.coords_corner = corner(u.coords_corner),
            Opt::HudServer => u.server = !u.server,
            Opt::HudServerCorner => u.server_corner = corner(u.server_corner),
            Opt::HudCombo => u.combo = !u.combo,
            Opt::HudComboCorner => u.combo_corner = corner(u.combo_corner),
            Opt::HudFps => u.fps = !u.fps,
            Opt::HudFpsCorner => u.fps_corner = corner(u.fps_corner),
            Opt::HudCps => u.cps = !u.cps,
            Opt::HudCpsCorner => u.cps_corner = corner(u.cps_corner),
            Opt::HudKeys => u.keys = !u.keys,
            Opt::HudKeysCorner => u.keys_corner = corner(u.keys_corner),
            Opt::HudClock => u.clock = !u.clock,
            Opt::HudClockCorner => u.clock_corner = corner(u.clock_corner),
            Opt::HudReach => u.reach = !u.reach,
            Opt::HudReachCorner => u.reach_corner = corner(u.reach_corner),
            Opt::HudSpeed => u.speed = !u.speed,
            Opt::HudSpeedCorner => u.speed_corner = corner(u.speed_corner),
            Opt::NumericEnchants => p.tweaks.numeric_enchants = !p.tweaks.numeric_enchants,
            Opt::ClearWater => t.clear_water = !t.clear_water,
            Opt::ClearLava => t.clear_lava = !t.clear_lava,
            Opt::SneakSnap => t.sneak_snap = !t.sneak_snap,
            Opt::LegacyCrouchPose => t.legacy_crouch_pose = !t.legacy_crouch_pose,
            Opt::ViewTime => {
                let all: Vec<_> = std::iter::once(None)
                    .chain(ViewTime::ALL.map(Some))
                    .collect();
                t.time = step(&all, t.time, back);
            }
            Opt::ChatTimestamps => p.chat.timestamps = !p.chat.timestamps,
            Opt::ChatCompact => p.chat.compact = !p.chat.compact,
            Opt::ChatCopy => p.chat.copy = !p.chat.copy,
            Opt::ChatSearch => p.chat.search = !p.chat.search,
            Opt::CombatFeel => p.combat.legacy = !p.combat.legacy,
            Opt::CombatIndicator => p.combat.indicator = !p.combat.indicator,
            Opt::CombatSounds => p.combat.sounds = !p.combat.sounds,
            Opt::CombatRules => p.combat.rules = !p.combat.rules,
            Opt::ViewWeather => {
                let all: Vec<_> = std::iter::once(None)
                    .chain(ViewWeather::ALL.map(Some))
                    .collect();
                t.weather = step(&all, t.weather, back);
            }
            // Numbers and colours, stepped above.
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests;
