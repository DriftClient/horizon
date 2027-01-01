//! Short questions to a web service of a crate above the engine. [`ask`] only notes one; the
//! engine sends it away from the frame, and [`answer`] has the reply once it is there.
use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// Questions that wait or are under way at once.
const MOST: usize = 8;
/// Bytes of a question's body and of an answer that are accepted.
pub const LARGEST: usize = 256 << 10;

/// What came back.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Answer {
    /// The HTTP status, or 0 when nobody could be reached.
    pub status: u16,
    pub body: String,
}

/// A question to send.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Question {
    pub id: u64,
    pub url: String,
    /// JSON to post; without it the address is only read.
    pub body: Option<String>,
}

#[derive(Default)]
struct State {
    last: u64,
    waiting: Vec<Question>,
    /// Those under way have no answer yet.
    sent: HashMap<u64, Option<Answer>>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn with<T>(f: impl FnOnce(&mut State) -> T) -> T {
    let mut guard: MutexGuard<'_, Option<State>> =
        STATE.lock().unwrap_or_else(PoisonError::into_inner);
    f(guard.get_or_insert_default())
}

/// Ask an `https` address, or a server on this computer. `None` when too much is asked already
/// or it can not be asked at all.
pub fn ask(url: &str, body: Option<&str>) -> Option<u64> {
    let own = ["http://127.0.0.1:", "http://localhost:"];
    let fine = url.starts_with("https://") || own.iter().any(|start| url.starts_with(start));
    if !fine || body.is_some_and(|body| body.len() > LARGEST) {
        return None;
    }
    with(|state| {
        if state.waiting.len() + state.sent.len() >= MOST {
            return None;
        }
        state.last += 1;
        let (url, body) = (url.to_owned(), body.map(str::to_owned));
        state.waiting.push(Question {
            id: state.last,
            url,
            body,
        });
        Some(state.last)
    })
}

/// The answer to a question, once.
pub fn answer(id: u64) -> Option<Answer> {
    with(|state| {
        state.sent.get(&id)?.as_ref()?;
        state.sent.remove(&id).flatten()
    })
}

/// Nobody waits for this answer any more.
pub fn forget(id: u64) {
    with(|state| {
        state.waiting.retain(|question| question.id != id);
        state.sent.remove(&id);
    });
}

/// The engine's side.
pub mod engine {
    use super::*;

    /// The next question to send.
    pub fn take() -> Option<Question> {
        with(|state| {
            let question = (!state.waiting.is_empty()).then(|| state.waiting.remove(0))?;
            state.sent.insert(question.id, None);
            Some(question)
        })
    }

    pub fn answered(id: u64, status: u16, body: String) {
        with(|state| {
            if let Some(slot) = state.sent.get_mut(&id) {
                *slot = Some(Answer { status, body });
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_question_has_one_answer_and_there_are_not_too_many() {
        for wrong in ["http://example.com/", "file:///etc/passwd", "ftp://x"] {
            assert_eq!(ask(wrong, None), None, "{wrong}");
        }
        let id = ask("https://example.com/a", Some("{}")).unwrap();
        assert_eq!(answer(id), None);
        assert_eq!(engine::take().map(|q| q.id), Some(id));
        assert_eq!(answer(id), None, "under way");
        engine::answered(id, 200, "yes".to_owned());
        assert_eq!(answer(id).map(|a| a.status), Some(200));
        assert_eq!(answer(id), None, "once");

        let many: Vec<_> = (0..10).filter_map(|_| ask("https://a.b/", None)).collect();
        assert_eq!(many.len(), MOST);
        engine::take().unwrap();
        many.iter().for_each(|id| forget(*id));
        engine::answered(many[0], 200, String::new());
        assert_eq!(answer(many[0]), None, "nobody waits for it");
        assert!(engine::take().is_none());
    }
}
