//! Resources an executable brings with it (docs/layers.md, "Platform registries"): files laid
//! over the game's own and under every resource pack the player picks, so a pack still has the
//! last word. Names are as in a pack (`assets/minecraft/textures/...`).
use crate::TooLate;
use crate::registry::Registry;

/// Names and contents.
pub type Files = [(&'static str, &'static [u8])];

static FILES: Registry<Files> = Registry::new();

/// Adds `files` over those registered before. Before the game starts, as [`crate::register`].
pub fn register(files: &'static Files) -> Result<(), TooLate> {
    FILES.register(files)
}

/// The engine's side. Only the engine calls it.
pub mod engine {
    use super::*;

    /// Every registered set, lowest first, sealing the list on the first call.
    pub fn all() -> &'static [&'static Files] {
        FILES.all()
    }
}
