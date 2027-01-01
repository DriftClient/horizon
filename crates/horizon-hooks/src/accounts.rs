//! Playing as another account without restarting. A crate above the engine gets the session from
//! wherever it keeps them and hands it over with [`switch`]; the engine takes it on its next
//! frame, leaves the server it is on and joins it again as the new player.
use std::sync::{Mutex, MutexGuard, PoisonError};

/// Who to play as. The caller vouches for it; servers in online mode check it again.
#[derive(Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Account {
    pub name: String,
    pub uuid: u128,
    /// The Minecraft services token; None plays offline, by name alone.
    pub token: Option<String>,
}

impl Account {
    /// A signed-in account. None unless the name has 1 to 16 characters and the token some.
    pub fn signed_in(name: &str, uuid: u128, token: &str) -> Option<Self> {
        (named(name) && !token.is_empty()).then(|| Self {
            name: name.to_owned(),
            uuid,
            token: Some(token.to_owned()),
        })
    }
    /// A name without an account.
    pub fn offline(name: &str, uuid: u128) -> Option<Self> {
        named(name).then(|| Self {
            name: name.to_owned(),
            uuid,
            token: None,
        })
    }
}

fn named(name: &str) -> bool {
    (1..=16).contains(&name.chars().count())
}

impl std::fmt::Debug for Account {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Account(<hidden>)")
    }
}

/// What became of the last [`switch`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Outcome {
    /// None was asked for.
    #[default]
    None,
    Waiting,
    Done,
    /// The player is in a world of their own, which belongs to the account that opened it.
    InOwnWorld,
}

struct State {
    wanted: Option<Account>,
    outcome: Outcome,
    own_world: bool,
}

static STATE: Mutex<State> = Mutex::new(State {
    wanted: None,
    outcome: Outcome::None,
    own_world: false,
});

fn lock() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Play as `account` from the next frame on. The last call wins. Any thread.
pub fn switch(account: Account) {
    let mut state = lock();
    state.wanted = Some(account);
    state.outcome = Outcome::Waiting;
}

/// What became of the last [`switch`].
pub fn outcome() -> Outcome {
    lock().outcome
}

/// The player is in a world of their own, where a [`switch`] is refused.
pub fn in_own_world() -> bool {
    lock().own_world
}

/// The engine's side.
pub mod engine {
    use super::*;

    /// The account asked for, once. Called every frame with whether this is an own world, which
    /// refuses it.
    pub fn take(own_world: bool) -> Option<Account> {
        let mut state = lock();
        state.own_world = own_world;
        let account = state.wanted.take()?;
        if own_world {
            state.outcome = Outcome::InOwnWorld;
            return None;
        }
        Some(account)
    }

    /// The account [`take`] gave is playing, unless another was asked for meanwhile.
    pub fn done() {
        let mut state = lock();
        if state.wanted.is_none() {
            state.outcome = Outcome::Done;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_switch_is_taken_once_and_never_in_an_own_world() {
        assert_eq!(outcome(), Outcome::None);
        assert_eq!(Account::signed_in("Notch", 1, ""), None);
        assert_eq!(Account::offline("seventeen_letters", 1), None);
        let notch = Account::signed_in("Notch", 1, "secret").unwrap();
        assert!(!format!("{notch:?}").contains("secret"));
        switch(notch.clone());
        assert_eq!(engine::take(true), None);
        assert_eq!((outcome(), in_own_world()), (Outcome::InOwnWorld, true));
        assert_eq!(engine::take(false), None, "a refused one is forgotten");
        switch(notch.clone());
        assert_eq!(outcome(), Outcome::Waiting);
        assert_eq!(engine::take(false), Some(notch.clone()));
        switch(notch);
        engine::done();
        assert_eq!(
            outcome(),
            Outcome::Waiting,
            "the newer one is still to come"
        );
        assert!(engine::take(false).is_some());
        engine::done();
        assert_eq!((outcome(), in_own_world()), (Outcome::Done, false));
    }
}
