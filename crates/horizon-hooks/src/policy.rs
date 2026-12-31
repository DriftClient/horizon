//! Server-supplied policy channel and per-seat holds for engine-owned features.
//!
//! A product registers its plugin channel, handshake bytes, and callbacks once before startup.
//! The engine sends the handshake on entering play, forwards matching server payloads to the
//! product, clears holds and notifies the product on disconnect, and checks [`held`] at runtime.
use std::collections::BTreeSet;
use std::sync::{Mutex, OnceLock};

/// Maximum splitscreen seats tracked independently.
pub const MAX_SEATS: usize = 16;

type PacketHandler = fn(usize, &str, &[u8]);
type ResetHandler = fn(usize);

struct Channel {
    name: &'static str,
    hello: &'static [u8],
    on_packet: PacketHandler,
    on_reset: ResetHandler,
}

static CHANNEL: OnceLock<Channel> = OnceLock::new();
static HELD: [Mutex<BTreeSet<String>>; MAX_SEATS] =
    [const { Mutex::new(BTreeSet::new()) }; MAX_SEATS];

/// Register the plugin channel and handlers used for server policy. Call once before startup.
pub fn register(
    channel: &'static str,
    hello: &'static [u8],
    on_packet: PacketHandler,
    on_reset: ResetHandler,
) -> Result<(), &'static str> {
    if channel.is_empty() {
        return Err("policy channel must not be empty");
    }
    CHANNEL
        .set(Channel {
            name: channel,
            hello,
            on_packet,
            on_reset,
        })
        .map_err(|_| "policy channel already registered")
}

/// Replace the engine-held feature IDs for `seat`. An empty slice clears all holds.
pub fn set_held(seat: usize, ids: &[&str]) {
    let Some(slot) = HELD.get(seat) else {
        return;
    };
    let mut held = slot.lock().unwrap_or_else(|e| e.into_inner());
    held.clear();
    for id in ids {
        held.insert((*id).to_owned());
    }
}

/// Whether `seat` currently has `id` held off by server policy.
pub fn held(seat: usize, id: &str) -> bool {
    HELD.get(seat)
        .is_some_and(|slot| slot.lock().unwrap_or_else(|e| e.into_inner()).contains(id))
}

/// Engine-side dispatch. Only the engine calls these.
pub mod engine {
    use super::{CHANNEL, set_held};

    /// Registered plugin channel and handshake payload, if any.
    pub fn hello() -> Option<(&'static str, &'static [u8])> {
        CHANNEL.get().map(|c| (c.name, c.hello))
    }

    /// Forward an incoming custom payload if it matches the registered channel.
    pub fn packet(seat: usize, channel: &str, data: &[u8]) -> bool {
        let Some(registered) = CHANNEL.get().filter(|c| c.name == channel) else {
            return false;
        };
        (registered.on_packet)(seat, channel, data);
        true
    }

    /// Clear holds for `seat` and notify the product that the connection ended.
    pub fn reset(seat: usize) {
        set_held(seat, &[]);
        if let Some(registered) = CHANNEL.get() {
            (registered.on_reset)(seat);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn holds_are_isolated_per_seat_and_reset_clears_them() {
        set_held(0, &["perspective", "zoom"]);
        set_held(1, &["fullbright"]);
        assert!(held(0, "perspective"));
        assert!(held(0, "zoom"));
        assert!(!held(0, "fullbright"));
        assert!(held(1, "fullbright"));
        assert!(!held(1, "zoom"));

        engine::reset(0);
        assert!(!held(0, "perspective"));
        assert!(!held(0, "zoom"));
        assert!(held(1, "fullbright"));

        set_held(1, &[]);
        assert!(!held(1, "fullbright"));
    }
}
