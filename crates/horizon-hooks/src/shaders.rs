//! Shaders an executable brings, and what it needs to drive them. The engine runs them at named
//! points of the frame and holds no look, rule or effect of its own: with nothing set it draws
//! vanilla's picture.
//!
//! A [`Pass`] is WGSL with entry points `vs` and `fs`, put after `brought.wgsl` of the renderer:
//! `scene` (camera, sun, time and the pass's numbers) and `frame_stored` for its output. A
//! [`Pane`] is a rectangle of the HUD or a menu drawn with [`set_pane_shader`]'s `fs_pane`, put
//! after `pane.wgsl`, which can read the frame behind it, blurred. Whatever the device refuses
//! draws nothing.
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

/// Passes there can be, drawn in order.
pub const SLOTS: usize = 8;
/// `vec4`s a pass can hold.
pub const NUMBERS: usize = 256;
/// Vertices of all instances of a pass together.
pub const MOST: u32 = 200_000;
/// `vec4`s the pane shader is given.
pub const PANE_NUMBERS: usize = 4;
const EVENTS: usize = 64;

/// Where in the frame a pass draws.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Point {
    /// In place of the Overworld's sky, behind everything. Opaque.
    Sky,
    /// After the world and before the hand, hidden by what is nearer. Colour comes multiplied by
    /// its alpha, so alpha 0 adds light.
    World,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pass {
    pub point: Point,
    pub wgsl: Arc<str>,
    pub vertices: u32,
    pub instances: u32,
    pub numbers: Vec<[f32; 4]>,
    /// The game's sun, moon and stars don't draw while this pass does.
    pub hides_bodies: bool,
}

/// The fog of the Overworld's open air.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fog {
    /// In place of the biome's; `None` keeps it.
    pub colour: Option<[f32; 3]>,
    /// How far it lies, of the game's own distance: 0.05 to 1, never further.
    pub reach: f32,
}
impl Default for Fog {
    fn default() -> Self {
        Self {
            colour: None,
            reach: 1.0,
        }
    }
}

/// How things stand for this player.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Facts {
    pub position: [f64; 3],
    pub velocity: [f64; 3],
    pub on_ground: bool,
    /// How much day there is, 0 to 1.
    pub day: f32,
    pub camera: Camera,
    /// The server or the player hides coordinates (`reducedDebugInfo`).
    pub hides_position: bool,
}

/// What this frame is seen from.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Camera {
    pub position: [f64; 3],
    /// Degrees, as the game counts them.
    pub yaw: f32,
    pub pitch: f32,
    /// From top to bottom, in degrees.
    pub fov: f32,
    /// Turns a direction in the world into the camera's, which looks along -z, with bobbing,
    /// spin and roll. Column by column.
    pub turn: [[f32; 4]; 4],
}

/// Which world the player is in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    /// The folder of an own world, or the address of a server.
    pub world: String,
    /// It is an own world.
    pub own: bool,
    /// Such as `minecraft:the_nether`.
    pub dimension: String,
}

/// Something that happened.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Event {
    /// This player attacked something, there.
    Attack { critical: bool },
    /// A totem saved somebody, there.
    Totem,
}

/// A rectangle over what is already drawn, in GUI pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pane {
    /// x, y, width and height.
    pub area: [f32; 4],
    /// Left, top, right and bottom of what is shown of it.
    pub cut: [f32; 4],
    /// `0xAARRGGBB` and 32 bits more, both only for the shader.
    pub colour: u32,
    pub data: u32,
    /// How far the frame behind is blurred, 0 to 1. The last pane of a frame decides for all.
    pub blur: f32,
    /// It shows everything drawn up to here, not only what the panes before it show.
    pub fresh: bool,
}

/// The shader of panes.
#[derive(Clone, Debug, PartialEq)]
pub struct PaneShader {
    pub wgsl: Arc<str>,
    pub numbers: [[f32; 4]; PANE_NUMBERS],
}

#[derive(Default)]
struct Seat {
    slots: [Option<Arc<Pass>>; SLOTS],
    fog: Fog,
    facts: Option<Facts>,
    place: Option<Arc<Place>>,
    events: Vec<(Event, [f64; 3])>,
}

static SEATS: Mutex<Vec<Seat>> = Mutex::new(Vec::new());
static PANES: Mutex<Option<PaneShader>> = Mutex::new(None);

fn with<R>(body: impl FnOnce(&mut Seat) -> R) -> R {
    let seat = crate::seat();
    let mut seats = SEATS.lock().unwrap_or_else(|e| e.into_inner());
    if seats.len() <= seat {
        seats.resize_with(seat + 1, Seat::default);
    }
    body(&mut seats[seat])
}

/// Fill or empty a slot. One that doesn't exist is ignored.
pub fn set(slot: usize, pass: Option<Pass>) {
    with(|seat| {
        if let Some(place) = seat.slots.get_mut(slot)
            && place.as_deref() != pass.as_ref()
        {
            *place = pass.map(|mut pass| {
                pass.numbers.truncate(NUMBERS);
                pass.vertices = pass.vertices.min(MOST);
                pass.instances = pass.instances.min(MOST / pass.vertices.max(1));
                Arc::new(pass)
            });
        }
    });
}

/// Set the fog. Values out of range or not finite are brought into it.
pub fn set_fog(fog: Fog) {
    let part = |v: f32, or: f32| if v.is_finite() { v.clamp(0.0, 1.0) } else { or };
    let fog = Fog {
        colour: fog.colour.map(|c| c.map(|v| part(v, 0.0))),
        reach: part(fog.reach, 1.0).max(0.05),
    };
    with(|seat| seat.fog = fog);
}

/// Set what panes are drawn with. Without one they draw nothing.
pub fn set_pane_shader(shader: Option<PaneShader>) {
    *PANES.lock().unwrap_or_else(|e| e.into_inner()) = shader;
}

/// How things stand, or `None` outside a world.
pub fn facts() -> Option<Facts> {
    with(|seat| seat.facts)
}

/// Which world the player is in, or `None` outside one that has a name.
pub fn place() -> Option<Arc<Place>> {
    with(|seat| seat.place.clone())
}

/// What happened since this was asked last, the oldest first, and where.
pub fn events() -> Vec<(Event, [f64; 3])> {
    with(|seat| std::mem::take(&mut seat.events))
}

/// Seconds as `scene.eye.w` tells them.
pub fn clock() -> f32 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f32()
}

/// The engine's side. Only the engine calls it.
pub mod engine {
    use super::*;

    pub fn slots() -> [Option<Arc<Pass>>; SLOTS] {
        with(|seat| seat.slots.clone())
    }
    pub fn hides_bodies() -> bool {
        with(|seat| seat.slots.iter().flatten().any(|pass| pass.hides_bodies))
    }
    pub fn fog() -> Fog {
        with(|seat| seat.fog)
    }
    pub fn pane_shader() -> Option<PaneShader> {
        PANES.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
    pub fn set_facts(facts: Option<Facts>) {
        with(|seat| {
            if facts.is_none() {
                seat.events.clear();
            }
            seat.facts = facts;
        });
    }
    /// Which world it is: own or not, its folder or address, and its dimension.
    pub fn set_place(place: Option<(bool, &str, &str)>) {
        with(|seat| {
            let same = match (&seat.place, place) {
                (Some(old), Some((own, world, dimension))) => {
                    old.own == own && old.world == world && old.dimension == dimension
                }
                (old, new) => old.is_none() && new.is_none(),
            };
            if !same {
                seat.place = place.map(|(own, world, dimension)| {
                    Arc::new(Place {
                        world: world.to_owned(),
                        own,
                        dimension: dimension.to_owned(),
                    })
                });
            }
        });
    }
    /// Keep an event until it is asked for; the oldest go when nobody asks.
    pub fn happened(event: Event, at: [f64; 3]) {
        with(|seat| {
            if seat.events.len() >= EVENTS {
                seat.events.remove(0);
            }
            seat.events.push((event, at));
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pass() -> Pass {
        Pass {
            point: Point::World,
            wgsl: "".into(),
            vertices: 6,
            instances: u32::MAX,
            numbers: vec![[0.0; 4]; 999],
            hides_bodies: true,
        }
    }

    #[test]
    fn passes_and_events_are_a_seats_own_and_bounded() {
        crate::engine::set_seat(9);
        set(SLOTS, Some(pass()));
        assert!(!engine::hides_bodies());
        set(1, Some(pass()));
        let kept = engine::slots()[1].clone().unwrap();
        assert!(kept.numbers.len() == NUMBERS && kept.instances * kept.vertices <= MOST);
        assert!(engine::hides_bodies());
        for _ in 0..200 {
            engine::happened(Event::Totem, [1.0; 3]);
        }
        crate::engine::set_seat(8);
        assert!(engine::slots().iter().all(Option::is_none) && events().is_empty());
        crate::engine::set_seat(9);
        assert_eq!(events().len(), EVENTS);
        assert!(events().is_empty());
        crate::engine::set_seat(0);
    }

    #[test]
    fn a_place_is_a_seats_own_and_kept_while_it_stays_the_same() {
        crate::engine::set_seat(11);
        assert_eq!(place(), None);
        engine::set_place(Some((true, "world", "minecraft:overworld")));
        let first = place().unwrap();
        engine::set_place(Some((true, "world", "minecraft:overworld")));
        assert!(Arc::ptr_eq(&first, &place().unwrap()));
        engine::set_place(Some((false, "world", "minecraft:overworld")));
        assert!(!place().unwrap().own);
        crate::engine::set_seat(12);
        assert_eq!(place(), None);
        crate::engine::set_seat(11);
        engine::set_place(None);
        assert_eq!(place(), None);
        crate::engine::set_seat(0);
    }

    #[test]
    fn fog_never_lies_further_than_the_games() {
        crate::engine::set_seat(10);
        set_fog(Fog {
            colour: Some([2.0, f32::NAN, 0.5]),
            reach: 9.0,
        });
        let kept = Fog {
            colour: Some([1.0, 0.0, 0.5]),
            reach: 1.0,
        };
        assert_eq!(engine::fog(), kept);
        crate::engine::set_seat(0);
    }
}
