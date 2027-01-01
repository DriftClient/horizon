//! Messages of a crate above the engine over the presence connection ([`crate::badges`]), which
//! has proved the player's online account. The engine carries them as they are, inside
//! `{"type":"app","data":…}`, and knows nothing of what they say.
use std::collections::VecDeque;
use std::sync::{Mutex, PoisonError};

/// Messages that wait for the connection, and for the crate above.
const MOST_OUT: usize = 64;
const MOST_IN: usize = 512;
/// Bytes of a message that is sent, and of one that is accepted.
pub const LARGEST_OUT: usize = 15 << 10;
pub const LARGEST_IN: usize = 1 << 20;

/// How the connection is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Link {
    /// Nobody wants it, or no online account plays.
    #[default]
    Off,
    Connecting,
    /// Open, for the account with this UUID.
    Open(u128),
}

#[derive(Default)]
struct State {
    wanted: bool,
    link: Link,
    out: VecDeque<String>,
    come: VecDeque<String>,
}

static STATE: Mutex<State> = Mutex::new(State {
    wanted: false,
    link: Link::Off,
    out: VecDeque::new(),
    come: VecDeque::new(),
});

fn with<T>(f: impl FnOnce(&mut State) -> T) -> T {
    f(&mut STATE.lock().unwrap_or_else(PoisonError::into_inner))
}

/// Keep the connection open wherever the player is, the title screen included.
pub fn want(on: bool) {
    with(|state| {
        state.wanted = on;
        if !on {
            state.out.clear();
            state.come.clear();
        }
    });
}

pub fn state() -> Link {
    with(|state| state.link)
}

/// Send a JSON value. False when the connection is not open or too much waits.
pub fn send(json: &str) -> bool {
    with(|state| {
        let open = matches!(state.link, Link::Open(_)) && state.wanted;
        let fits = json.len() <= LARGEST_OUT && state.out.len() < MOST_OUT;
        if open && fits {
            state.out.push_back(json.to_owned());
        }
        open && fits
    })
}

/// What came since the last call, oldest first.
pub fn take() -> Vec<String> {
    with(|state| state.come.drain(..).collect())
}

/// The engine's side.
pub mod engine {
    use super::*;

    pub fn wanted() -> bool {
        with(|state| state.wanted)
    }

    /// A connection that opens or ends takes what waited for the last one with it.
    pub fn set(link: Link) {
        with(|state| {
            if state.link != link {
                state.link = link;
                state.out.clear();
                state.come.clear();
            }
        });
    }

    pub fn next() -> Option<String> {
        with(|state| state.out.pop_front())
    }

    pub fn received(json: String) {
        with(|state| {
            if state.wanted && json.len() <= LARGEST_IN {
                if state.come.len() == MOST_IN {
                    state.come.pop_front();
                }
                state.come.push_back(json);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_go_only_over_an_open_connection_that_is_wanted() {
        assert!(!send("{}"));
        engine::set(Link::Open(7));
        assert!(!send("{}"), "not wanted");
        engine::received("1".to_owned());
        want(true);
        assert!(send("{}") && take().is_empty());
        engine::received("2".to_owned());
        assert_eq!(take(), ["2"]);
        assert_eq!(engine::next().as_deref(), Some("{}"));
        assert!(!send(&"x".repeat(LARGEST_OUT + 1)));
        assert!(send("{}"));
        // Nothing meant for one account goes out as another.
        engine::set(Link::Open(8));
        assert_eq!(engine::next(), None);
        want(false);
        engine::set(Link::Off);
        assert_eq!(state(), Link::Off);
    }
}
