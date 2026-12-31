//! The game's extra options (`horizon-extras.txt`) for a crate above the engine that shows them
//! its own way: it asks for a value and reads what is in effect, per seat, as the file's
//! `key:value` text. The engine checks every value as it checks the file's, applies the changes
//! at the next frame and saves them with the player's settings once they rest, or at the next
//! frame after [`save`]. With no [`attach`] nothing here runs.
use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

static ATTACHED: AtomicBool = AtomicBool::new(false);

#[derive(Default)]
struct Seat {
    asked: Vec<(String, String)>,
    save: bool,
    values: HashMap<String, String>,
    text: String,
    items: Vec<(String, String)>,
}

static LANGUAGE: Mutex<Option<String>> = Mutex::new(None);
static SEATS: Mutex<Vec<Seat>> = Mutex::new(Vec::new());

fn with<R>(body: impl FnOnce(&mut Seat) -> R) -> R {
    let seat = crate::seat();
    let mut seats = SEATS.lock().unwrap_or_else(|e| e.into_inner());
    if seats.len() <= seat {
        seats.resize_with(seat + 1, Seat::default);
    }
    body(&mut seats[seat])
}

/// Say that this executable shows the options itself. The engine then keeps [`get`] current,
/// takes [`set`]'s changes, offers its built-in zoom (`zoom`, `zoomKey`, `zoomLevel`) and holds
/// off, on someone else's server, the options that see further than vanilla.
pub fn attach() {
    ATTACHED.store(true, Ordering::Relaxed);
}

/// The language of a player whose `options.txt` names none, such as `pl_pl`, instead of `en_us`.
/// Call it before the game starts.
pub fn default_language(code: &str) {
    *LANGUAGE.lock().unwrap_or_else(|e| e.into_inner()) = Some(code.to_owned());
}

/// Ask for an option's value. An unknown key, or a value the option can't take, changes nothing.
pub fn set(key: &str, value: &str) {
    if key.contains([':', '\n', '\r']) || value.contains(['\n', '\r']) {
        return;
    }
    with(|seat| seat.asked.push((key.to_owned(), value.to_owned())));
}

/// Have the settings files written at the next frame, those of the settings stores included.
pub fn save() {
    with(|seat| seat.save = true);
}

/// An option's value as last applied; `None` before the first frame or for an unknown key.
pub fn get(key: &str) -> Option<String> {
    with(|seat| seat.values.get(key).cloned())
}

/// Every item of the game, as its id and its name in the player's language; empty before the first
/// frame.
pub fn items() -> Vec<(String, String)> {
    with(|seat| seat.items.clone())
}

/// The engine's side. Only the engine calls it.
pub mod engine {
    use super::*;

    /// Whether an executable shows the options itself.
    pub fn attached() -> bool {
        ATTACHED.load(Ordering::Relaxed)
    }

    /// What [`super::default_language`] was given.
    pub fn default_language() -> Option<String> {
        LANGUAGE.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// The changes asked for since the last call, in order.
    pub fn take() -> Vec<(String, String)> {
        with(|seat| std::mem::take(&mut seat.asked))
    }

    /// Whether [`super::save`] was called since the last call.
    pub fn take_save() -> bool {
        with(|seat| std::mem::take(&mut seat.save))
    }

    /// Whether [`super::items`] ends with `last`, so the engine lists them again only on a change.
    pub fn lists_items(last: &(String, String)) -> bool {
        with(|seat| seat.items.last() == Some(last))
    }

    /// What [`super::items`] answers.
    pub fn publish_items(items: Vec<(String, String)>) {
        with(|seat| seat.items = items);
    }

    /// The options in effect, as the file's text.
    pub fn publish(text: String) {
        with(|seat| {
            if seat.text != text {
                seat.values = text
                    .lines()
                    .filter_map(|line| line.split_once(':'))
                    .map(|(key, value)| (key.to_owned(), value.to_owned()))
                    .collect();
                seat.text = text;
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asked_changes_reach_the_engine_once_and_values_come_back() {
        // A seat no other test plays.
        crate::engine::set_seat(8);
        assert_eq!(get("hudFps"), None);
        set("hudFps", "true");
        set("bad:key", "x");
        set("hudFps", "a\nb");
        assert_eq!(engine::take(), [("hudFps".to_owned(), "true".to_owned())]);
        assert!(engine::take().is_empty());
        assert!(
            !engine::take_save(),
            "a change alone does not ask for a save"
        );
        save();
        assert!(engine::take_save());
        assert!(!engine::take_save());
        engine::publish("hudFps:true\nzoomKey:key.keyboard.c\n".to_owned());
        assert_eq!(get("hudFps").as_deref(), Some("true"));
        assert_eq!(get("zoomKey").as_deref(), Some("key.keyboard.c"));
        crate::engine::set_seat(9);
        assert_eq!(get("hudFps"), None, "each seat has its own");
        crate::engine::set_seat(0);
    }
}
